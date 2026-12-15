#!/usr/bin/env python3
"""MEDULLA-IDENTITY-R764: the identity -> Lean model generator.

Statically parses (tree-sitter-rust; no cargo, no execution of Rust):

* the capability ledger ``ROWS`` declarations under
  ``crates/medulla-capabilities/src/domains/`` -- the method universe
  (name, ``mutates``, canonical authz action, durability domain);
* the dispatch structure of the router crates -- the chain links with their
  definition and call-site counts, the callers of the inner dispatch, the
  plane registrations of the one registry, and any registration found outside
  it; every ``allows_method`` call site anywhere in the tree must sit inside
  the chokepoint -- the one decision is the factored typed gate
  ``gate_served_method`` -- and the generator refuses any site outside it;
  there is no allowlist;
* the tenancy interface constants (``TENANT_GRAPH_PREFIX``, ``COMMONS_GRAPH``)
  in ``crates/medulla-identity-core-types-relations/src/tenancy.rs``.

It mirrors the policy evaluator (``VerifiedRequestContext::allows_method`` /
``allows_action`` / ``coarse_kg_admin_only``) and the tenant-isolation
functions (``accessible_graphs`` / ``secured_read``) in Python, generates the
committed differential cells, and emits ``formal/models/identity_cases.lean``
plus ``formal/identity-manifest.json``.

Every emitted byte is reproducible: ``--check`` is the drift gate. A source
that violates an invariant -- a chain link with more than one definition or
call site, a second caller of the inner dispatch, a method-gate call site
outside the chokepoint, a registration outside the one registry, an empty
ledger, a drifted tenancy constant -- is refused with ``FORMAL_CHECK_FAILED``
and nothing is written.

Usage:
    export_identity_models.py            regenerate the formal/ outputs
    export_identity_models.py --check    drift gate (compare, never write)
    export_identity_models.py --discover print the discovered universe
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import tree_sitter_rust
from tree_sitter import Language, Node, Parser

ROW_ID = "MEDULLA-IDENTITY-R764"
REFUSAL = "FORMAL_CHECK_FAILED"

# The row's formal check IDs map to the Lean theorem names (theorem names
# cannot contain '/', the check IDs can).
FORMAL_CHECKS: dict[str, str] = {
    "eid/tenant_non_interference": "Formal.Isolation.eid_tenant_non_interference",
    "eid/policy_evaluation_is_total": "Formal.Policy.eid_policy_evaluation_is_total",
    "eid/single_dispatch_chokepoint": "Formal.Dispatch.eid_single_dispatch_chokepoint",
}

_LANGUAGE = Language(tree_sitter_rust.language())

ROOT = Path(__file__).resolve().parents[1]

LEDGER_GLOB = "crates/medulla-capabilities/src/domains/*.rs"
TENANCY_PATH = "crates/medulla-identity-core-types-relations/src/tenancy.rs"
ALL_CRATE_GLOB = "crates/*/src/**/*.rs"

# The facts universe: the protocol dispatch path. The facts (chain links, the
# one registry, the entry) are extracted from these crates. The method-gate
# audit spans every production crate: every ``allows_method`` call site
# anywhere in the tree must sit inside the chokepoint, and the generator
# refuses any site outside it. There is no allowlist.
ROUTER_PREFIXES = (
    "crates/medulla-server-router/",
    "crates/medulla-server-router-arms/",
    "crates/medulla-server-router-arms-request-boundary/",
)

# The dispatch chain, as the generator extracts it.
ENTRY_FN = "dispatch_with_context"
INNER_FN = "dispatch_inner"
GATE_CHAIN = [
    INNER_FN,
    "dispatch_preamble_checks",
    "check_scope_and_admin_authority",
    "ledger_allows",
]
SERVE_CHAIN = [
    "dispatch_admitted_request",
    "dispatch_request_method",
    "dispatch_request_method_inner",
    "method_handler_registry",
]
METHOD_GATE = "allows_method"
# The one method-gate decision (MEDULLA-IDENTITY-R764.3): the chokepoint's
# typed gate in the crate that owns the verified context. Every serving
# surface whose path does not reach the dispatch decides through it, and the
# audit classifies the gate's own call site as inside the chokepoint.
DECISION_FN = "gate_served_method"
# The one served-method admission chain (MEDULLA-IDENTITY-R764.3): defined
# once in the server-auth access module, run by the protocol path's preamble
# and by every serving surface through ``admit_served_method``. The audit
# requires the typed gate's every production call site to sit inside the
# chain, and the chain to be the one minter of the admission token.
SERVED_ADMISSION_FN = "admit_served_method"
ADMISSION_TOKEN = "ServedMethodAdmission"
REGISTRY_FN = "method_handler_registry"
REGISTRY_CONSTRUCTOR = "HandlerRegistry::new()"
PLANE_CONSTRUCTOR = "PlaneHandler::new("

# The tenancy interface as data: the model hard-codes these and the generator
# refuses when the source drifts from them.
TENANT_GRAPH_PREFIX = "tenant__"
COMMONS_GRAPH = "__commons__"

# The typed decision vocabulary (matches the Lean inductive constructors).
ALLOW_REASONS = frozenset(
    {
        "globalScope",
        "exactScope",
        "wildcardDomain",
        "adminAggregate",
        "writeAggregate",
        "readAggregate",
    }
)
DENY_REASONS = frozenset({"adminOnlyAction", "writeNotHeld", "readNotHeld"})


class ExportError(Exception):
    """A generator-level failure: nothing is written when one is raised."""


class RefusalError(Exception):
    """A source or cell is refused; carries the refusal code."""

    def __init__(self, code: str, subject: str, detail: str) -> None:
        super().__init__(f"{code} ({subject}): {detail}")
        self.code = code
        self.subject = subject
        self.detail = detail


# ---------------------------------------------------------------------------
# Tree-sitter helpers.
# ---------------------------------------------------------------------------


def rel(path: Path, root: Path) -> str:
    return path.relative_to(root).as_posix()


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    return sha256_bytes(path.read_bytes())


def toolchain(root: Path) -> str:
    return (root / "formal" / "lean-toolchain").read_text().strip()


def _parse(path: Path) -> Node:
    return Parser(_LANGUAGE).parse(path.read_bytes()).root_node


def _walk(node: Node):
    yield node
    for child in node.children:
        yield from _walk(child)


def _is_test_path(path: Path, root: Path) -> bool:
    return any("test" in part.lower() for part in path.relative_to(root).parts)


def _text(node: Node) -> str:
    """The text of a node; tree-sitter types it `bytes | None`."""
    data = node.text
    return data.decode() if data is not None else ""


def _literal_text(node: Node) -> str:
    """The text of a string literal, quotes stripped."""
    for child in node.children:
        if child.type == "string_content":
            return _text(child)
    text = _text(node)
    if text.startswith('"') and text.endswith('"') and len(text) >= 2:
        return text[1:-1]
    return text


def _call_name(node: Node) -> str | None:
    """The callee name of a call_expression, however it is written."""
    function = node.child_by_field_name("function")
    if function is None:
        return None
    if function.type == "identifier":
        return _text(function)
    if function.type == "scoped_identifier":
        return _text(function).split("::")[-1]
    if function.type == "field_expression":
        for child in function.children:
            if child.type == "field_identifier":
                return _text(child)
    return None


def _enclosing_function(node: Node) -> str | None:
    """The name of the innermost function_item enclosing a node."""
    current = node.parent
    while current is not None:
        if current.type == "function_item":
            name = current.child_by_field_name("name")
            return _text(name) if name is not None else None
        current = current.parent
    return None


def _cfg_gated(node: Node) -> bool:
    """Whether a node's statement carries a #[cfg(...)] attribute."""
    current: Node | None = node
    while (
        current is not None
        and current.parent is not None
        and current.type
        not in (
            "expression_statement",
            "statement",
            "let_declaration",
        )
    ):
        current = current.parent
    if current is None:
        return False
    previous = current.prev_sibling
    while previous is not None:
        if previous.type == "attribute_item":
            if "cfg" in _text(previous):
                return True
        elif previous.type in ("comment", "line_comment", "block_comment"):
            pass
        else:
            break
        previous = previous.prev_sibling
    return False


def _in_cfg_test(node: Node) -> bool:
    """Whether a node sits inside a #[cfg(test)] module (test code, not production)."""
    current: Node | None = node
    while current is not None:
        if current.type == "mod_item":
            previous = current.prev_sibling
            while previous is not None:
                if previous.type == "attribute_item" and "test" in _text(previous):
                    return True
                if previous.type in ("comment", "line_comment", "block_comment"):
                    previous = previous.prev_sibling
                    continue
                break
        current = current.parent
    return False


# ---------------------------------------------------------------------------
# The ledger extraction.
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class LedgerRow:
    name: str
    mutates: bool
    action: str
    durability: str
    idempotent: bool
    audited: bool
    emits_cdc: bool
    txn: str
    consumer: str
    stability: str
    note: str
    source: str
    gated_feature: str


#: The row gating shape the extractor accepts: a plain ``#[cfg(feature = "...")]``
#: on the row. Anything else refuses -- an unknown gate is not guessed.
_GATE_RE = re.compile(r'^#\s*\[\s*cfg\s*\(\s*feature\s*=\s*"([^"]+)"\s*\)\s*\]$')


def _gate_feature(attribute: Node | None, name: str) -> str:
    """The feature a ledger row is gated behind ("" when the row is ungated)."""
    if attribute is None:
        return ""
    text = _text(attribute)
    match = _GATE_RE.match(text)
    if match is None:
        raise RefusalError(
            REFUSAL, name, f"ledger row gating is not a plain feature cfg: {text}"
        )
    return match.group(1)


def _ledger_row(
    tuple_node: Node, path: Path, root: Path, gated_attribute: Node | None = None
) -> LedgerRow:
    children = [
        child for child in tuple_node.children if child.type not in (",", "(", ")")
    ]
    if len(children) != 3:
        raise RefusalError(
            REFUSAL, "<ledger row>", f"tuple has {len(children)} elements, expected 3"
        )
    method_node, spec_node, note_node = children
    if method_node.type != "string_literal" or note_node.type != "string_literal":
        raise RefusalError(
            REFUSAL, "<ledger row>", "method name or note is not a literal"
        )
    name = _literal_text(method_node)

    spec_call = spec_node
    if spec_call.type != "call_expression" or _call_name(spec_call) != "spec":
        raise RefusalError(REFUSAL, name, "ledger row is not a spec(...) declaration")
    spec_arguments = spec_call.child_by_field_name("arguments")
    if spec_arguments is None:
        raise RefusalError(REFUSAL, name, "spec(...) has no argument list")
    spec_args = [
        child for child in spec_arguments.children if child.type not in (",", "(", ")")
    ]
    make_policy = next(
        (
            arg
            for arg in spec_args
            if arg.type == "call_expression" and _call_name(arg) == "make_policy"
        ),
        None,
    )
    if make_policy is None:
        raise RefusalError(REFUSAL, name, "spec(...) has no make_policy(...) call")
    policy_arguments = make_policy.child_by_field_name("arguments")
    if policy_arguments is None:
        raise RefusalError(REFUSAL, name, "make_policy(...) has no argument list")
    policy_args = [
        child
        for child in policy_arguments.children
        if child.type not in (",", "(", ")")
    ]
    if len(policy_args) != 5:
        raise RefusalError(
            REFUSAL, name, f"make_policy has {len(policy_args)} args, expected 5"
        )
    mutates_node, durability_node, action_node, flags_node, txn_node = policy_args
    if mutates_node.type != "boolean_literal":
        raise RefusalError(REFUSAL, name, "mutates is not a boolean literal")
    if action_node.type != "string_literal":
        raise RefusalError(REFUSAL, name, "authz action is not a string literal")
    if flags_node.type != "struct_expression":
        raise RefusalError(REFUSAL, name, "PolicyFlags is not a struct expression")

    flags: dict[str, bool] = {}
    initializer_list = flags_node.child_by_field_name("body")
    if initializer_list is None:
        raise RefusalError(REFUSAL, name, "PolicyFlags has no field list")
    for field in initializer_list.children:
        if field.type != "field_initializer":
            continue
        parts = [child for child in field.children if child.type not in (":", ",")]
        if len(parts) != 2:
            raise RefusalError(
                REFUSAL, name, f"PolicyFlags field is malformed: {_text(field)}"
            )
        field_name, field_value = parts
        if field_value.type != "boolean_literal":
            raise RefusalError(REFUSAL, name, "PolicyFlags field is not a boolean")
        flags[_text(field_name)] = _text(field_value) == "true"
    for required in ("idempotent", "audited", "emits_cdc"):
        if required not in flags:
            raise RefusalError(REFUSAL, name, f"PolicyFlags is missing {required}")

    consumer = next((_text(arg) for arg in spec_args if arg.type == "identifier"), "")
    stability = next(
        (_text(arg) for arg in spec_args if arg.type == "scoped_identifier"),
        "",
    )
    return LedgerRow(
        name=name,
        mutates=_text(mutates_node) == "true",
        action=_literal_text(action_node),
        durability=_text(durability_node),
        idempotent=flags["idempotent"],
        audited=flags["audited"],
        emits_cdc=flags["emits_cdc"],
        txn=_text(txn_node),
        consumer=consumer,
        stability=stability,
        note=_literal_text(note_node),
        source=rel(path, root),
        gated_feature=_gate_feature(gated_attribute, name),
    )


def extract_ledger(root: Path) -> list[LedgerRow]:
    """Every ledger ROWS declaration, in deterministic domain order."""
    rows: list[LedgerRow] = []
    for path in sorted(root.glob(LEDGER_GLOB)):
        for node in _walk(_parse(path)):
            if node.type != "const_item":
                continue
            name = node.child_by_field_name("name")
            if name is None or _text(name) != "ROWS":
                continue
            value = node.child_by_field_name("value")
            if value is None:
                continue
            array = next(
                (child for child in _walk(value) if child.type == "array_expression"),
                None,
            )
            if array is None:
                continue
            gated_attribute: Node | None = None
            for element in array.children:
                if element.type == "attribute_item":
                    gated_attribute = element
                    continue
                if element.type == "tuple_expression":
                    rows.append(_ledger_row(element, path, root, gated_attribute))
                    gated_attribute = None
    if not rows:
        raise ExportError("empty ledger universe: no ROWS declaration found")
    seen: set[str] = set()
    for row in rows:
        if row.name in seen:
            raise RefusalError(REFUSAL, row.name, "duplicate method name in the ledger")
        seen.add(row.name)
    return rows


# ---------------------------------------------------------------------------
# The dispatch extraction.
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class ChainLink:
    fn: str
    defs: int
    calls: int


@dataclass(frozen=True)
class MethodGateSite:
    """One `allows_method` call site, classified against the chokepoint."""

    path: str
    caller: str
    in_dispatch_universe: bool
    inside_chokepoint: bool


@dataclass(frozen=True)
class ServedAdmissionFacts:
    """The one served-method admission chain's facts (MEDULLA-IDENTITY-R764.3).

    ``decision_callers`` names the functions whose bodies call the typed
    method gate: the audit requires exactly the chain, so no surface decides
    the method gate itself. ``surface_callers`` is the descriptive set of
    functions admitting through the chain. ``token_mint_sites`` counts the
    production constructions of the admission token: the chain mints it and
    nothing else does.
    """

    fn: str
    defs: int
    decision_callers: list[str]
    decision_audit: list[MethodGateSite]
    token_mint_sites: int
    surface_callers: list[str]


@dataclass(frozen=True)
class DispatchFactsData:
    gate_links: list[ChainLink]
    serve_links: list[ChainLink]
    entry_callers: list[str]
    registrations: list[str]
    registrations_outside: list[str]
    method_gate_sites: list[MethodGateSite]
    cfg_gated_planes: list[str]
    served_admission: ServedAdmissionFacts


def _production_files(root: Path) -> list[Path]:
    return [
        path
        for path in sorted(root.glob(ALL_CRATE_GLOB))
        if not _is_test_path(path, root)
    ]


def _in_dispatch_crate(path: Path, root: Path) -> bool:
    relative = path.relative_to(root).as_posix()
    return any(relative.startswith(prefix) for prefix in ROUTER_PREFIXES)


def extract_dispatch(root: Path) -> DispatchFactsData:
    """The dispatch facts of the source, with every invariant checked.

    The facts universe is the protocol dispatch path (the router crates); the
    call graph spans every production crate, because the plane handlers the
    one registry dispatches live outside it. Every method-gate call site
    anywhere in the tree must sit inside the chokepoint; the audit
    classifies every site, and any site outside the chokepoint is refused.
    """
    files = _production_files(root)
    if not files:
        raise ExportError("empty dispatch universe: no crate source found")

    defs: dict[str, int] = {}
    call_sites: dict[str, list[str]] = {}
    planes: list[tuple[str, str, bool]] = []
    registry_constructions: list[tuple[str, str]] = []
    gate_sites: list[tuple[str, str, bool]] = []
    decision_sites: list[tuple[str, str, bool]] = []
    token_mint_sites: list[tuple[str, str]] = []

    for path in files:
        in_scope = _in_dispatch_crate(path, root)
        for node in _walk(_parse(path)):
            if node.type == "function_item":
                name = node.child_by_field_name("name")
                if name is not None:
                    defs[_text(name)] = defs.get(_text(name), 0) + 1
                continue
            if node.type == "struct_expression":
                type_name = node.child_by_field_name("name")
                if (
                    type_name is not None
                    and _text(type_name) == ADMISSION_TOKEN
                    and not _in_cfg_test(node)
                ):
                    token_mint_sites.append(
                        (rel(path, root), _enclosing_function(node) or "<toplevel>")
                    )
                if (
                    type_name is not None
                    and _text(type_name) == "HandlerRegistry"
                    and not _in_cfg_test(node)
                ):
                    registry_constructions.append(
                        (
                            f"{rel(path, root)} "
                            f"({_enclosing_function(node) or '<toplevel>'}) "
                            "constructs a HandlerRegistry",
                            _enclosing_function(node) or "<toplevel>",
                        )
                    )
                continue
            if node.type != "call_expression":
                continue
            function = node.child_by_field_name("function")
            if function is None:
                continue
            full = _text(function)
            if full.endswith("HandlerRegistry::new"):
                if not _in_cfg_test(node):
                    registry_constructions.append(
                        (
                            f"{rel(path, root)} "
                            f"({_enclosing_function(node) or '<toplevel>'}) "
                            "constructs a HandlerRegistry",
                            _enclosing_function(node) or "<toplevel>",
                        )
                    )
                continue
            if full.endswith("PlaneHandler::new"):
                if _in_cfg_test(node):
                    continue
                arguments = node.child_by_field_name("arguments")
                plane = ""
                if arguments is not None:
                    for child in arguments.children:
                        if child.type == "string_literal":
                            plane = _literal_text(child)
                            break
                enclosing = _enclosing_function(node) or "<toplevel>"
                planes.append((plane, enclosing, _cfg_gated(node)))
                continue
            name = _call_name(node)
            if name is None or _in_cfg_test(node):
                continue
            enclosing = _enclosing_function(node) or "<toplevel>"
            call_sites.setdefault(name, []).append(enclosing)
            if name == METHOD_GATE:
                gate_sites.append((rel(path, root), enclosing, in_scope))
            if name == DECISION_FN:
                decision_sites.append((rel(path, root), enclosing, in_scope))

    gate_links = [
        ChainLink(fn, defs.get(fn, 0), len(call_sites.get(fn, []))) for fn in GATE_CHAIN
    ]
    serve_links = [
        ChainLink(fn, defs.get(fn, 0), len(call_sites.get(fn, [])))
        for fn in SERVE_CHAIN
    ]
    entry_callers = sorted(set(call_sites.get(INNER_FN, [])))
    registrations = [
        plane for plane, enclosing, _ in planes if enclosing == REGISTRY_FN
    ]
    registrations_outside = [
        plane for plane, enclosing, _ in planes if enclosing != REGISTRY_FN
    ]
    registrations_outside.extend(
        label for label, enclosing in registry_constructions if enclosing != REGISTRY_FN
    )

    sites = [
        MethodGateSite(
            path,
            caller,
            in_scope,
            _inside_chokepoint(caller, call_sites, frozenset()),
        )
        for path, caller, in_scope in gate_sites
    ]
    facts = DispatchFactsData(
        gate_links=gate_links,
        serve_links=serve_links,
        entry_callers=entry_callers,
        registrations=registrations,
        registrations_outside=registrations_outside,
        method_gate_sites=sites,
        cfg_gated_planes=[plane for plane, _, gated in planes if gated],
        served_admission=ServedAdmissionFacts(
            fn=SERVED_ADMISSION_FN,
            defs=defs.get(SERVED_ADMISSION_FN, 0),
            decision_callers=sorted({enclosing for _, enclosing, _ in decision_sites}),
            decision_audit=[
                MethodGateSite(
                    path,
                    enclosing,
                    in_scope,
                    enclosing == SERVED_ADMISSION_FN,
                )
                for path, enclosing, in_scope in decision_sites
            ],
            token_mint_sites=len(token_mint_sites),
            surface_callers=sorted(set(call_sites.get(SERVED_ADMISSION_FN, []))),
        ),
    )
    _validate_dispatch(facts)
    return facts


def _inside_chokepoint(
    fn: str,
    call_sites: dict[str, list[str]],
    seen: frozenset[str],
) -> bool:
    """Whether a function is the chokepoint, its factored decision, or is
    only called from them."""
    if fn in GATE_CHAIN or fn in SERVE_CHAIN or fn in (ENTRY_FN, DECISION_FN):
        return True
    if fn in seen:
        return False
    callers = call_sites.get(fn, [])
    if not callers:
        return False
    return all(
        _inside_chokepoint(caller, call_sites, seen | {fn}) for caller in callers
    )


def _validate_dispatch(
    facts: DispatchFactsData,
) -> None:
    if facts.registrations_outside:
        raise RefusalError(
            REFUSAL,
            facts.registrations_outside[0],
            "a registration exists outside the one registry; the chokepoint "
            "claim does not cover it",
        )
    for link in [*facts.gate_links, *facts.serve_links]:
        if link.defs != 1:
            raise RefusalError(
                REFUSAL, link.fn, f"chain link has {link.defs} definitions, expected 1"
            )
        if link.calls != 1:
            raise RefusalError(
                REFUSAL, link.fn, f"chain link has {link.calls} call sites, expected 1"
            )
    if facts.entry_callers != [ENTRY_FN]:
        raise RefusalError(
            REFUSAL,
            INNER_FN,
            f"inner dispatch callers {facts.entry_callers}, "
            f"expected exactly ['{ENTRY_FN}']",
        )
    if not facts.registrations:
        raise RefusalError(REFUSAL, REGISTRY_FN, "the registry is empty")
    if not facts.method_gate_sites:
        raise RefusalError(
            REFUSAL,
            METHOD_GATE,
            "found ZERO method-gate call sites: either the scan paths "
            "drifted or the method gate was deleted; the audit must not "
            "go quietly blind",
        )
    for site in facts.method_gate_sites:
        if not site.inside_chokepoint:
            raise RefusalError(
                REFUSAL,
                f"{site.path}::{site.caller}",
                f"a {METHOD_GATE} call site sits outside the chokepoint; "
                f"the one method-gate decision is {DECISION_FN}, and no "
                "call site is disclosed or allowed",
            )
    served = facts.served_admission
    if served.defs != 1:
        raise RefusalError(
            REFUSAL,
            served.fn,
            f"the served-admission chain has {served.defs} definitions, "
            "expected 1: the one chain is defined once and every surface "
            "admits through it",
        )
    if not served.decision_callers:
        raise RefusalError(
            REFUSAL,
            served.fn,
            f"the chain never calls the typed gate {DECISION_FN}: either the "
            "scan paths drifted or the method gate was deleted; the audit "
            "must not go quietly blind",
        )
    if served.decision_callers != [SERVED_ADMISSION_FN]:
        raise RefusalError(
            REFUSAL,
            served.decision_audit[0].path + "::" + served.decision_audit[0].caller,
            f"a {DECISION_FN} call site sits outside the one admission "
            "chain; a surface never decides the method gate itself — every "
            f"surface admits through {SERVED_ADMISSION_FN} "
            "and no second admission path exists",
        )
    if served.token_mint_sites != 1:
        raise RefusalError(
            REFUSAL,
            ADMISSION_TOKEN,
            f"the admission token is constructed at {served.token_mint_sites} "
            "sites, expected 1: the chain mints it and nothing else does",
        )
    if not served.surface_callers:
        raise RefusalError(
            REFUSAL,
            served.fn,
            "no serving surface admits through the chain; every surface "
            "whose path does not reach dispatch must admit through "
            + SERVED_ADMISSION_FN,
        )


# ---------------------------------------------------------------------------
# The tenancy interface check.
# ---------------------------------------------------------------------------


def _const_string(root: Path, name: str) -> str | None:
    path = root / TENANCY_PATH
    if not path.is_file():
        return None
    for node in _walk(_parse(path)):
        if node.type != "const_item":
            continue
        const_name = node.child_by_field_name("name")
        if const_name is None or _text(const_name) != name:
            continue
        value = node.child_by_field_name("value")
        if value is None:
            continue
        for child in _walk(value):
            if child.type == "string_literal":
                return _literal_text(child)
    return None


def check_tenancy_interface(root: Path) -> None:
    prefix = _const_string(root, "TENANT_GRAPH_PREFIX")
    if prefix != TENANT_GRAPH_PREFIX:
        raise RefusalError(
            REFUSAL,
            TENANCY_PATH,
            f"TENANT_GRAPH_PREFIX is {prefix!r}, the model hard-codes "
            f"{TENANT_GRAPH_PREFIX!r}",
        )
    commons = _const_string(root, "COMMONS_GRAPH")
    if commons != COMMONS_GRAPH:
        raise RefusalError(
            REFUSAL,
            TENANCY_PATH,
            f"COMMONS_GRAPH is {commons!r}, the model hard-codes {COMMONS_GRAPH!r}",
        )


# ---------------------------------------------------------------------------
# The policy mirror (VerifiedRequestContext::allows_method).
# ---------------------------------------------------------------------------


def allows_action(scopes: list[str], action: str) -> bool:
    scope_index = set(scopes)
    wildcard_domains = {scope[: -len(":*")] for scope in scopes if scope.endswith(":*")}
    if "*" in scope_index or action in scope_index:
        return True
    for offset, char in enumerate(action):
        if char == ":" and action[:offset] in wildcard_domains:
            return True
    return False


def coarse_kg_admin_only(action: str) -> bool:
    return (
        action.startswith("admin:")
        or action.startswith("security:")
        or action.endswith(":admin")
        or action.endswith(":control")
        or action.endswith(":shared:write")
        or action.startswith("observe:")
    )


def decide_policy(scopes: list[str], action: str, mutates: bool) -> tuple[bool, str]:
    """The typed decision mirror of the engine's ``allows_method``.

    Returns ``(verdict, reason)``; the reason is one of the Lean inductive
    constructor names, in the engine's own checking order.
    """
    if allows_action(scopes, action):
        scope_index = set(scopes)
        if "*" in scope_index:
            return True, "globalScope"
        if action in scope_index:
            return True, "exactScope"
        return True, "wildcardDomain"
    if "kg:admin" in set(scopes):
        return True, "adminAggregate"
    if coarse_kg_admin_only(action):
        return False, "adminOnlyAction"
    if mutates:
        if "kg:write" in set(scopes):
            return True, "writeAggregate"
        return False, "writeNotHeld"
    if "kg:read" in set(scopes) or "kg:write" in set(scopes):
        return True, "readAggregate"
    return False, "readNotHeld"


# ---------------------------------------------------------------------------
# The isolation mirror (TenantTree::accessible_graphs / secured_read).
# ---------------------------------------------------------------------------


def tenant_graph(tenant: str) -> str:
    return TENANT_GRAPH_PREFIX + tenant


def _parent_of(links: list[tuple[str, str]], tenant: str) -> str | None:
    parent: str | None = None
    for child, par in links:
        if child == tenant:
            parent = par
    return parent


def ancestors(links: list[tuple[str, str]], tenant: str) -> list[str]:
    out: list[str] = []
    seen = {tenant}
    cursor = _parent_of(links, tenant)
    while cursor is not None and cursor not in seen:
        out.append(cursor)
        seen.add(cursor)
        cursor = _parent_of(links, cursor)
    return out


def accessible_graphs(
    links: list[tuple[str, str]], shared: list[str], tenant: str
) -> list[str]:
    shared_set = set(shared)
    graphs = [tenant_graph(tenant)]
    graphs.extend(tenant_graph(a) for a in ancestors(links, tenant) if a in shared_set)
    graphs.append(COMMONS_GRAPH)
    return graphs


def visible_ids(
    links: list[tuple[str, str]],
    shared: list[str],
    held: list[str],
    store: list[dict[str, Any]],
    reader: str,
) -> list[str]:
    graphs = set(accessible_graphs(links, shared, reader))
    held_set = set(held)
    return [
        node["id"]
        for node in store
        if node["graph"] in graphs
        and (node["marking"] is None or node["marking"] in held_set)
    ]


def write_appends(writer: str, node: dict[str, Any]) -> bool:
    return node["graph"] == tenant_graph(writer)


# ---------------------------------------------------------------------------
# The committed cells.
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class PolicyCell:
    principal: str
    tenant: str
    scopes: list[str]
    method: str
    action: str
    mutates: bool
    verdict: bool
    reason: str
    source: str


@dataclass(frozen=True)
class IsolationCell:
    name: str
    links: list[tuple[str, str]]
    shared: list[str]
    reader: str
    held: list[str]
    store: list[dict[str, Any]]
    expected_visible: list[str]


@dataclass(frozen=True)
class WriteCell:
    name: str
    writer: str
    node: dict[str, Any]
    expected_appended: bool


POLICY_SCENARIOS: list[tuple[str, list[str]]] = [
    ("global", ["*"]),
    ("exact-write", ["node:write"]),
    ("exact-read", ["node:read"]),
    ("wildcard", ["graph:*"]),
    ("wildcard-miss", ["memory:*"]),
    ("admin-aggregate", ["kg:admin"]),
    ("write-aggregate", ["kg:write"]),
    ("read-aggregate", ["kg:read"]),
    ("empty", []),
]

# Curated from the ledger: every coarse-classification branch, both
# mutates bits, and a spread of primitives. memory:write/memory:read and
# blob:admin are dropped: their shapes duplicate node:write/node:read and
# graph:admin, and the committed set stays inside the kernel's default
# decide budget.
POLICY_ACTIONS = [
    "node:write",
    "node:read",
    "graph:admin",
    "admin:cluster",
    "security:audit",
    "observe:read",
    "runs:control",
]

# The coarse `:shared:write` suffix has no ledger action; one synthetic cell
# per scenario exercises the branch (disclosed in the manifest).
SYNTHETIC_ACTION = ("ns:shared:write", True)

PRINCIPALS = ["agent:cell-writer", "agent:cell-reader", "service:formal-check"]
TENANTS = ["tenant:alpha", "tenant:beta"]


def policy_cells(ledger: list[LedgerRow]) -> list[PolicyCell]:
    by_action: dict[str, LedgerRow] = {}
    for row in ledger:
        by_action.setdefault(row.action, row)
    cells: list[PolicyCell] = []
    index = 0
    for action in POLICY_ACTIONS:
        action_row = by_action.get(action)
        if action_row is None:
            raise RefusalError(
                REFUSAL, action, "curated policy action is not in the ledger"
            )
        if action_row.gated_feature:
            raise RefusalError(
                REFUSAL,
                action,
                "the curated action's ledger row is feature-gated "
                f"({action_row.gated_feature}); an ordinary build would not serve it",
            )
        for scopes in dict(POLICY_SCENARIOS).values():
            verdict, reason = decide_policy(scopes, action, action_row.mutates)
            cells.append(
                PolicyCell(
                    principal=PRINCIPALS[index % len(PRINCIPALS)],
                    tenant=TENANTS[index % len(TENANTS)],
                    scopes=scopes,
                    method=action_row.name,
                    action=action,
                    mutates=action_row.mutates,
                    verdict=verdict,
                    reason=reason,
                    source="ledger",
                )
            )
            index += 1
    action, mutates = SYNTHETIC_ACTION
    for scopes in dict(POLICY_SCENARIOS).values():
        verdict, reason = decide_policy(scopes, action, mutates)
        cells.append(
            PolicyCell(
                principal=PRINCIPALS[index % len(PRINCIPALS)],
                tenant=TENANTS[index % len(TENANTS)],
                scopes=scopes,
                method="SyntheticSharedWrite",
                action=action,
                mutates=mutates,
                verdict=verdict,
                reason=reason,
                source="synthetic",
            )
        )
        index += 1
    return cells


def _node(node_id: str, graph: str, marking: str | None) -> dict[str, Any]:
    return {"id": node_id, "graph": graph, "marking": marking}


def isolation_cells() -> list[IsolationCell]:
    return [
        IsolationCell(
            name="private-read",
            links=[],
            shared=[],
            reader="acme",
            held=[],
            store=[
                _node("own", tenant_graph("acme"), None),
                _node("commons", COMMONS_GRAPH, None),
                _node("foreign", tenant_graph("other"), None),
            ],
            expected_visible=["own", "commons"],
        ),
        IsolationCell(
            name="shared-ancestor-read",
            links=[("acme", "root")],
            shared=["root"],
            reader="acme",
            held=[],
            store=[
                _node("own", tenant_graph("acme"), None),
                _node("ancestor", tenant_graph("root"), None),
                _node("commons", COMMONS_GRAPH, None),
                _node("foreign", tenant_graph("other"), None),
            ],
            expected_visible=["own", "ancestor", "commons"],
        ),
        IsolationCell(
            name="unshared-ancestor-read",
            links=[("acme", "root")],
            shared=[],
            reader="acme",
            held=[],
            store=[
                _node("own", tenant_graph("acme"), None),
                _node("ancestor", tenant_graph("root"), None),
                _node("commons", COMMONS_GRAPH, None),
                _node("foreign", tenant_graph("other"), None),
            ],
            expected_visible=["own", "commons"],
        ),
        IsolationCell(
            name="multi-level-share",
            links=[("a", "b"), ("b", "c")],
            shared=["b"],
            reader="a",
            held=[],
            store=[
                _node("own", tenant_graph("a"), None),
                _node("mid", tenant_graph("b"), None),
                _node("far", tenant_graph("c"), None),
                _node("commons", COMMONS_GRAPH, None),
                _node("foreign", tenant_graph("other"), None),
            ],
            expected_visible=["own", "mid", "commons"],
        ),
        IsolationCell(
            name="marking-filter",
            links=[],
            shared=[],
            reader="acme",
            held=["secret"],
            store=[
                _node("plain", tenant_graph("acme"), None),
                _node("held", tenant_graph("acme"), "secret"),
                _node("unheld", tenant_graph("acme"), "other"),
                _node("commons", COMMONS_GRAPH, None),
            ],
            expected_visible=["plain", "held", "commons"],
        ),
    ]


def write_cells() -> list[WriteCell]:
    return [
        WriteCell(
            name="write-lands-own-graph",
            writer="acme",
            node=_node("n", tenant_graph("acme"), None),
            expected_appended=True,
        ),
        WriteCell(
            name="write-refuses-foreign-graph",
            writer="acme",
            node=_node("n", tenant_graph("other"), None),
            expected_appended=False,
        ),
    ]


# ---------------------------------------------------------------------------
# Cell validation (the planted-refusal surface).
# ---------------------------------------------------------------------------


def validate_policy_cells(cells: list[PolicyCell]) -> None:
    for cell in cells:
        if not isinstance(cell.verdict, bool):
            raise RefusalError(
                REFUSAL,
                cell.method,
                f"cell verdict {cell.verdict!r} is not a typed decision: the "
                "input falls through",
            )
        if cell.verdict and cell.reason not in ALLOW_REASONS:
            raise RefusalError(
                REFUSAL, cell.method, f"allow reason {cell.reason!r} is not typed"
            )
        if not cell.verdict and cell.reason not in DENY_REASONS:
            raise RefusalError(
                REFUSAL, cell.method, f"deny reason {cell.reason!r} is not typed"
            )
        expected = decide_policy(cell.scopes, cell.action, cell.mutates)
        if (cell.verdict, cell.reason) != expected:
            raise RefusalError(
                REFUSAL,
                cell.method,
                f"cell ({cell.verdict!r}, {cell.reason!r}) contradicts the "
                f"evaluator mirror {expected}",
            )


def validate_isolation_cells(cells: list[IsolationCell]) -> None:
    for cell in cells:
        actual = visible_ids(
            cell.links, cell.shared, cell.held, cell.store, cell.reader
        )
        if actual != cell.expected_visible:
            raise RefusalError(
                REFUSAL,
                cell.name,
                f"planted cross-tenant read: expected visible {cell.expected_visible}, "
                f"the isolation model yields {actual}",
            )


def validate_write_cells(cells: list[WriteCell]) -> None:
    for cell in cells:
        actual = write_appends(cell.writer, cell.node)
        if actual != cell.expected_appended:
            raise RefusalError(
                REFUSAL,
                cell.name,
                f"write cell expects appended={cell.expected_appended}, the "
                f"write rule yields {actual}",
            )


# ---------------------------------------------------------------------------
# The build.
# ---------------------------------------------------------------------------


@dataclass
class BuildResult:
    ledger: list[LedgerRow]
    dispatch: DispatchFactsData
    policy_cells: list[PolicyCell]
    isolation_cells: list[IsolationCell]
    write_cells: list[WriteCell]


def build(root: Path) -> BuildResult:
    ledger = extract_ledger(root)
    dispatch = extract_dispatch(root)
    check_tenancy_interface(root)
    cells = policy_cells(ledger)
    validate_policy_cells(cells)
    isolation = isolation_cells()
    validate_isolation_cells(isolation)
    writes = write_cells()
    validate_write_cells(writes)
    return BuildResult(
        ledger=ledger,
        dispatch=dispatch,
        policy_cells=cells,
        isolation_cells=isolation,
        write_cells=writes,
    )


# ---------------------------------------------------------------------------
# The Lean emission.
# ---------------------------------------------------------------------------

CASES_HEADER = """\
/-
 GENERATED FILE - DO NOT EDIT.

 Committed identity cells and dispatch facts (MEDULLA-IDENTITY-R764).
 Emitted by scripts/export_identity_models.py from the current Rust source
 and pinned by content hash in formal/identity-manifest.json. The hand-written
 models live in models/identity_isolation.lean, models/identity_policy.lean
 and models/identity_dispatch.lean.

 Every committed cell is checked in-file: the policy cells against the typed
 decision cascade, the isolation cells against the secured-read filter, the
 write cells against the write rule, and the dispatch facts against the
 chokepoint invariants.
-/
"""


def _lean_string(text: str) -> str:
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def _lean_string_list(items: list[str]) -> str:
    return "[" + ", ".join(_lean_string(item) for item in items) + "]"


def _lean_pair_list(pairs: list[tuple[str, str]]) -> str:
    return (
        "["
        + ", ".join(f"({_lean_string(a)}, {_lean_string(b)})" for a, b in pairs)
        + "]"
    )


def _lean_option_string(text: str | None) -> str:
    return "none" if text is None else f"some {_lean_string(text)}"


def _decision_literal(verdict: bool, reason: str) -> str:
    return f".allow .{reason}" if verdict else f".deny .{reason}"


def emit_cases(result: BuildResult) -> str:
    lines: list[str] = [CASES_HEADER]
    lines.append("import models.identity_isolation")
    lines.append("import models.identity_policy")
    lines.append("import models.identity_dispatch")
    lines.append("")
    lines.append("namespace Formal")
    lines.append("")
    lines.append("namespace Cases")
    lines.append("")
    lines.append("open Isolation Dispatch")
    lines.append("")

    # Policy cells.
    lines.append("/-- One committed policy cell: a (principal, tenant, scopes,")
    lines.append("method) case with the typed decision the model must produce. -/")
    lines.append("structure PolicyCell where")
    lines.append("  principal : String")
    lines.append("  tenant : String")
    lines.append("  scopes : List String")
    lines.append("  method : String")
    lines.append("  action : String")
    lines.append("  mutates : Bool")
    lines.append("  expected : Policy.Decision")
    lines.append("")
    lines.append("def policyCells : List PolicyCell :=")
    cell_lines = []
    for policy_cell in result.policy_cells:
        cell_lines.append(
            "  { principal := "
            + _lean_string(policy_cell.principal)
            + ", tenant := "
            + _lean_string(policy_cell.tenant)
            + ", scopes := "
            + _lean_string_list(policy_cell.scopes)
            + ",\n    method := "
            + _lean_string(policy_cell.method)
            + ", action := "
            + _lean_string(policy_cell.action)
            + ", mutates := "
            + ("true" if policy_cell.mutates else "false")
            + ",\n    expected := "
            + _decision_literal(policy_cell.verdict, policy_cell.reason)
            + " }"
        )
    lines.append("  [")
    lines.append(",\n".join(cell_lines))
    lines.append("  ]")
    lines.append("")
    lines.append("theorem committed_policy_cells_agree :")
    lines.append("    policyCells.all fun cell =>")
    lines.append(
        "      decide (Policy.decide cell.scopes cell.action cell.mutates "
        "= cell.expected) = true := by"
    )
    lines.append("  decide")
    lines.append("")

    # Isolation cells.
    lines.append("/-- One committed isolation cell: a tenant tree, a reader and")
    lines.append("a store, with the visible set the secured read must yield. -/")
    lines.append("structure IsolationCell where")
    lines.append("  name : String")
    lines.append("  links : List (String × String)")
    lines.append("  shared : List String")
    lines.append("  reader : String")
    lines.append("  held : List String")
    lines.append("  store : List Node")
    lines.append("  expected_visible : List String")
    lines.append("")
    lines.append("def cellTree (cell : IsolationCell) : TenantTree :=")
    lines.append("  { links := cell.links, shared := cell.shared }")
    lines.append("")
    lines.append("def isolationCells : List IsolationCell :=")
    iso_lines = []
    for isolation_cell in result.isolation_cells:
        store_lines = ",\n               ".join(
            "{ id := "
            + _lean_string(node["id"])
            + ", graph := "
            + _lean_string(node["graph"])
            + ", marking := "
            + _lean_option_string(node["marking"])
            + " }"
            for node in isolation_cell.store
        )
        iso_lines.append(
            "  { name := "
            + _lean_string(isolation_cell.name)
            + ",\n    links := "
            + _lean_pair_list(isolation_cell.links)
            + ",\n    shared := "
            + _lean_string_list(isolation_cell.shared)
            + ",\n    reader := "
            + _lean_string(isolation_cell.reader)
            + ",\n    held := "
            + _lean_string_list(isolation_cell.held)
            + ",\n    store := [\n               "
            + store_lines
            + " ],\n    expected_visible := "
            + _lean_string_list(isolation_cell.expected_visible)
            + " }"
        )
    lines.append("  [")
    lines.append(",\n".join(iso_lines))
    lines.append("  ]")
    lines.append("")
    lines.append("theorem committed_isolation_cells_agree :")
    lines.append("    isolationCells.all fun cell =>")
    lines.append("      decide (")
    lines.append(
        "        (visible (cellTree cell) cell.held cell.store cell.reader).map Node.id"
    )
    lines.append("          = cell.expected_visible) = true := by")
    lines.append("  decide")
    lines.append("")

    # Write cells (model-only: the write rule is prose in tenancy.rs).
    lines.append("/-- One committed write cell (model-only: the write rule is")
    lines.append("prose in tenancy.rs (accessible_graphs doc), not a function). -/")
    lines.append("structure WriteCell where")
    lines.append("  name : String")
    lines.append("  writer : String")
    lines.append("  node : Node")
    lines.append("  expected_appended : Bool")
    lines.append("")
    lines.append("def writeCells : List WriteCell :=")
    write_lines = []
    for write_cell in result.write_cells:
        write_lines.append(
            "  { name := "
            + _lean_string(write_cell.name)
            + ", writer := "
            + _lean_string(write_cell.writer)
            + ",\n    node := { id := "
            + _lean_string(write_cell.node["id"])
            + ", graph := "
            + _lean_string(write_cell.node["graph"])
            + ", marking := "
            + _lean_option_string(write_cell.node["marking"])
            + " },\n    expected_appended := "
            + ("true" if write_cell.expected_appended else "false")
            + " }"
        )
    lines.append("  [")
    lines.append(",\n".join(write_lines))
    lines.append("  ]")
    lines.append("")
    lines.append("theorem committed_write_cells_agree :")
    lines.append("    writeCells.all fun cell =>")
    lines.append("      decide ((applyWrite [] cell.writer cell.node).map Node.id =")
    lines.append(
        "        (if cell.expected_appended then [cell.node.id] else [])) = true := by"
    )
    lines.append("  decide")
    lines.append("")

    # Dispatch facts.
    lines.append("/-- The committed dispatch facts, extracted from the source by")
    lines.append("scripts/export_identity_models.py. -/")
    lines.append("def dispatchFacts : DispatchFacts :=")
    gate_lines = ",\n                 ".join(
        "{ fn := "
        + _lean_string(link.fn)
        + ", defs := "
        + str(link.defs)
        + ", calls := "
        + str(link.calls)
        + " }"
        for link in result.dispatch.gate_links
    )
    serve_lines = ",\n                  ".join(
        "{ fn := "
        + _lean_string(link.fn)
        + ", defs := "
        + str(link.defs)
        + ", calls := "
        + str(link.calls)
        + " }"
        for link in result.dispatch.serve_links
    )
    lines.append("  { gateLinks := [")
    lines.append("                 " + gate_lines)
    lines.append("  ]")
    lines.append("  , serveLinks := [")
    lines.append("                  " + serve_lines)
    lines.append("  ]")
    lines.append(
        "  , entryCallers := " + _lean_string_list(result.dispatch.entry_callers)
    )
    lines.append(
        "  , registrations := " + _lean_string_list(result.dispatch.registrations)
    )
    lines.append("  , registrationsOutsideRegistry := [] }")
    lines.append("")
    lines.append(
        "theorem dispatch_facts_gate_is_linear : "
        "gateIsLinear dispatchFacts = true := by decide"
    )
    lines.append(
        "theorem dispatch_facts_serve_is_linear : "
        "serveIsLinear dispatchFacts = true := by decide"
    )
    lines.append(
        "theorem dispatch_facts_entry_is_chokepoint : "
        "entryIsChokepoint dispatchFacts = true := by decide"
    )
    lines.append(
        "theorem dispatch_facts_registry_is_closed : "
        "registryIsClosed dispatchFacts = true := by decide"
    )
    lines.append("")
    lines.append("theorem eid_single_dispatch_chokepoint_committed (entity : String)")
    lines.append("    (hreg : isRegistered dispatchFacts entity = true) :")
    lines.append("    routeOf dispatchFacts entity = some chain :=")
    lines.append("  eid_single_dispatch_chokepoint dispatchFacts entity hreg")
    lines.append("    dispatch_facts_gate_is_linear dispatch_facts_serve_is_linear")
    lines.append(
        "    dispatch_facts_entry_is_chokepoint dispatch_facts_registry_is_closed"
    )
    lines.append("")

    # The served-admission facts (MEDULLA-IDENTITY-R764.3): the one chain is
    # defined exactly once, every typed method-gate decision call site sits
    # inside the chain, and the admission token is minted only by the chain.
    served = result.dispatch.served_admission
    lines.append("/-- One committed served-admission fact: the one served-method")
    lines.append("    admission chain is defined exactly once, every typed")
    lines.append("    method-gate decision call site sits inside the chain, and")
    lines.append("    the admission token is minted only by the chain. -/")
    lines.append("structure ServedAdmissionFacts where")
    lines.append("  fn : String")
    lines.append("  defs : Nat")
    lines.append("  decisionCallers : List String")
    lines.append("  tokenMintSites : Nat")
    lines.append("")
    lines.append("def servedAdmissionFacts : ServedAdmissionFacts :=")
    lines.append(
        "  { fn := "
        + _lean_string(served.fn)
        + ", defs := "
        + str(served.defs)
        + ",\n    decisionCallers := "
        + _lean_string_list(served.decision_callers)
        + ", tokenMintSites := "
        + str(served.token_mint_sites)
        + " }"
    )
    lines.append("")
    lines.append("theorem served_admission_chain_is_one :")
    lines.append("    servedAdmissionFacts.defs = " + str(served.defs) + " ∧")
    lines.append(
        "    servedAdmissionFacts.decisionCallers = "
        + _lean_string_list(served.decision_callers)
        + " ∧"
    )
    lines.append(
        "    servedAdmissionFacts.tokenMintSites = "
        + str(served.token_mint_sites)
        + " := by"
    )
    lines.append("  decide")
    lines.append("")
    lines.append("end Cases")
    lines.append("")
    lines.append("end Formal")
    lines.append("")
    return "\n".join(lines)


# ---------------------------------------------------------------------------
# The manifest.
# ---------------------------------------------------------------------------


def _source_entries(root: Path) -> dict[str, Any]:
    ledger_files = sorted(root.glob(LEDGER_GLOB))
    router_files = {
        path
        for prefix in ROUTER_PREFIXES
        for path in (root / prefix.rstrip("/") / "src").rglob("*.rs")
        if not _is_test_path(path, root)
    }
    pinned = set(router_files)
    for path in _production_files(root):
        data = path.read_bytes()
        if (
            b"allows_method" in data
            or b"PlaneHandler::new" in data
            or b"HandlerRegistry" in data
        ):
            pinned.add(path)
    tenancy = root / TENANCY_PATH
    return {
        "ledger": [
            {"path": rel(path, root), "sha256": sha256_file(path)}
            for path in ledger_files
        ],
        "dispatch": [
            {"path": rel(path, root), "sha256": sha256_file(path)}
            for path in sorted(pinned)
        ],
        "tenancy": {
            "path": rel(tenancy, root),
            "sha256": sha256_file(tenancy),
        },
    }


def _model_entries(root: Path, result: BuildResult) -> dict[str, str]:
    models = {
        "formal/models/identity_isolation.lean": sha256_file(
            root / "formal" / "models" / "identity_isolation.lean"
        ),
        "formal/models/identity_policy.lean": sha256_file(
            root / "formal" / "models" / "identity_policy.lean"
        ),
        "formal/models/identity_dispatch.lean": sha256_file(
            root / "formal" / "models" / "identity_dispatch.lean"
        ),
        "formal/Identity.lean": sha256_file(root / "formal" / "Identity.lean"),
        "formal/models/identity_cases.lean": sha256_bytes(emit_cases(result).encode()),
    }
    return models


def manifest_text(result: BuildResult, root: Path) -> str:
    actions = sorted({row.action for row in result.ledger})
    manifest: dict[str, Any] = {
        "row": ROW_ID,
        "formal": FORMAL_CHECKS,
        "toolchain": toolchain(root),
        "generator_sha256": sha256_bytes(Path(__file__).read_bytes()),
        "sources": _source_entries(root),
        "models": _model_entries(root, result),
        "ledger": {
            "methods": len(result.ledger),
            "actions": len(actions),
            "names": [row.name for row in result.ledger],
            "action_names": actions,
            "gated": {
                feature: [
                    row.name for row in result.ledger if row.gated_feature == feature
                ]
                for feature in sorted(
                    {row.gated_feature for row in result.ledger if row.gated_feature}
                )
            },
            "gated_actions": sorted(
                {row.action for row in result.ledger if row.gated_feature}
            ),
            "cell_methods": sorted({cell.method for cell in result.policy_cells}),
        },
        "policy_cells": [
            {
                "principal": cell.principal,
                "tenant": cell.tenant,
                "scopes": cell.scopes,
                "method": cell.method,
                "action": cell.action,
                "mutates": cell.mutates,
                "verdict": cell.verdict,
                "reason": cell.reason,
                "source": cell.source,
            }
            for cell in result.policy_cells
        ],
        "isolation_cells": [
            {
                "name": cell.name,
                "links": [list(link) for link in cell.links],
                "shared": cell.shared,
                "reader": cell.reader,
                "held": cell.held,
                "store": cell.store,
                "expected_visible": cell.expected_visible,
            }
            for cell in result.isolation_cells
        ],
        "write_cells": [
            {
                "name": cell.name,
                "writer": cell.writer,
                "node": cell.node,
                "expected_appended": cell.expected_appended,
            }
            for cell in result.write_cells
        ],
        "tenancy_interface": {
            "tenant_graph_prefix": TENANT_GRAPH_PREFIX,
            "commons_graph": COMMONS_GRAPH,
        },
        "tenancy_refusals": [
            {"case": "self-parent", "code": "TENANT_PARENT_CYCLE"},
            {"case": "cycle-link", "code": "TENANT_PARENT_CYCLE"},
            {"case": "invalid-identifier", "code": "INVALID_IDENTIFIER"},
        ],
        "dispatch_facts": {
            "gateLinks": [
                {"fn": link.fn, "defs": link.defs, "calls": link.calls}
                for link in result.dispatch.gate_links
            ],
            "serveLinks": [
                {"fn": link.fn, "defs": link.defs, "calls": link.calls}
                for link in result.dispatch.serve_links
            ],
            "entryCallers": result.dispatch.entry_callers,
            "registrations": result.dispatch.registrations,
            "registrationsOutsideRegistry": result.dispatch.registrations_outside,
            "servedAdmission": {
                "fn": result.dispatch.served_admission.fn,
                "defs": result.dispatch.served_admission.defs,
                "decisionCallers": result.dispatch.served_admission.decision_callers,
                "decisionAudit": [
                    {
                        "path": site.path,
                        "caller": site.caller,
                        "in_dispatch_universe": site.in_dispatch_universe,
                        "inside_chokepoint": site.inside_chokepoint,
                    }
                    for site in result.dispatch.served_admission.decision_audit
                ],
                "tokenMintSites": result.dispatch.served_admission.token_mint_sites,
                "surfaceCallers": result.dispatch.served_admission.surface_callers,
            },
        },
        "method_gate_audit": [
            {
                "path": site.path,
                "caller": site.caller,
                "in_dispatch_universe": site.in_dispatch_universe,
                "inside_chokepoint": site.inside_chokepoint,
            }
            for site in result.dispatch.method_gate_sites
        ],
        "planes": {
            "registered": result.dispatch.registrations,
            "cfg_gated": result.dispatch.cfg_gated_planes,
        },
        "write_cells_note": "model-only: the write rule is prose in tenancy.rs "
        "(accessible_graphs doc), not a function; no engine counterpart exists.",
    }
    return json.dumps(manifest, indent=2, ensure_ascii=False) + "\n"


def outputs(result: BuildResult, root: Path) -> dict[Path, bytes]:
    return {
        root / "formal" / "models" / "identity_cases.lean": emit_cases(result).encode(),
        root / "formal" / "identity-manifest.json": manifest_text(
            result, root
        ).encode(),
    }


def write_outputs(files: dict[Path, bytes]) -> None:
    for path, data in sorted(files.items()):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)


def check_drift(files: dict[Path, bytes], root: Path) -> list[str]:
    """Compare regenerated bytes with the committed files; drift list."""
    drifted: list[str] = []
    for path, data in sorted(files.items()):
        if not path.exists():
            drifted.append(f"{rel(path, root)}: missing")
        elif path.read_bytes() != data:
            drifted.append(f"{rel(path, root)}: content drift")
    return drifted


# ---------------------------------------------------------------------------
# The entry point.
# ---------------------------------------------------------------------------


def discover(root: Path) -> dict[str, Any]:
    ledger = extract_ledger(root)
    dispatch = extract_dispatch(root)
    return {
        "ledger_methods": len(ledger),
        "ledger_actions": len({row.action for row in ledger}),
        "gate_links": [
            {"fn": link.fn, "defs": link.defs, "calls": link.calls}
            for link in dispatch.gate_links
        ],
        "serve_links": [
            {"fn": link.fn, "defs": link.defs, "calls": link.calls}
            for link in dispatch.serve_links
        ],
        "entry_callers": dispatch.entry_callers,
        "registrations": dispatch.registrations,
        "method_gate_audit": [
            {
                "path": site.path,
                "caller": site.caller,
                "in_dispatch_universe": site.in_dispatch_universe,
                "inside_chokepoint": site.inside_chokepoint,
            }
            for site in dispatch.method_gate_sites
        ],
    }


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--check",
        action="store_true",
        help="drift gate: regenerate and compare, never write",
    )
    parser.add_argument(
        "--discover",
        action="store_true",
        help="print the discovered universe as JSON",
    )
    parser.add_argument(
        "--root", default=str(ROOT), help="repository root (default: this repo)"
    )
    args = parser.parse_args(argv)
    root = Path(args.root).resolve()
    try:
        if args.discover:
            print(json.dumps(discover(root), indent=2))
            return 0
        result = build(root)
        files = outputs(result, root)
        if args.check:
            drifted = check_drift(files, root)
            if drifted:
                for line in drifted:
                    print(f"DRIFT {line}", file=sys.stderr)
                return 1
            print(f"no drift: {len(files)} files reproduce byte-identically")
            return 0
        write_outputs(files)
        print(f"emitted {len(files)} files under formal/")
        return 0
    except RefusalError as error:
        print(f"REFUSED {error}", file=sys.stderr)
        return 1
    except ExportError as error:
        print(f"ERROR: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
