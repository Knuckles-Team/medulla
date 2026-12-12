#!/usr/bin/env python3
"""MEDULLA-FORMAL-VERIFICATION-R001.8: the statechart -> Lean model generator.

Statically parses every explicit state machine declared through
medulla-statechart (tree-sitter-rust; no cargo, no execution of Rust), mirrors
the definition-time checks of ``crates/medulla-statechart/src/check.rs`` and
the pure transition function of ``crates/medulla-statechart/src/transition.rs``,
and emits one Lean model per machine under ``formal/models/`` plus a
content-hash manifest. Every emitted model carries the three invariants:

* reachability invariant -- the reachable set is closed under firing and every
  firing target is a declared state,
* no dead state -- every declared state is reachable from the initial state,
* total transition -- every (state, event) pair of the declared grid is
  decided: a candidate edge fires, or the call is a documented no-op.

A machine whose definition fails the definition-time checks, or whose guards
leave the payload-evaluable subset (``always``/``never``/``eventEq``/``all``/
``any``/``not``), is refused with a refusal code (``FORMAL_MACHINE_DEAD_STATE``,
``FORMAL_MACHINE_UNTOTAL``, ``FORMAL_GUARD_UNSUPPORTED``) and never exported;
a refused run writes nothing. Regenerating from unchanged Rust reproduces
every committed byte: ``--check`` is the drift gate.

Usage:
    export_statecharts.py            regenerate the formal/ outputs
    export_statecharts.py --check    drift gate (compare, never write)
    export_statecharts.py --discover print the discovered machine universe
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from collections.abc import Callable, Sequence
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

import tree_sitter_rust
from tree_sitter import Language, Node, Parser

ROW_ID = "MEDULLA-FORMAL-VERIFICATION-R001.8"
FORMAL_NAME = "fv/generated_model_matches_the_statechart"
REFUSAL_DEAD_STATE = "FORMAL_MACHINE_DEAD_STATE"
REFUSAL_UNTOTAL = "FORMAL_MACHINE_UNTOTAL"
REFUSAL_GUARD = "FORMAL_GUARD_UNSUPPORTED"
REFUSAL_DEF_ERROR = "FORMAL_DEF_ERROR"

GUARD_SUBSET = frozenset({"always", "never", "eventEq", "all", "any", "not"})
JSON_KINDS = frozenset({"bool", "string", "number"})
IDENT_RE = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")

ROOT = Path(__file__).resolve().parents[1]

# Guards whose evaluation reads the machine CONTEXT (guard.rs): the payload
# subset cannot model them, so a chart using one is refused, never exported.
CONTEXT_GUARDS = frozenset({"exists", "missing", "eq", "ne", "gt", "ge", "lt", "le"})


class ExportError(Exception):
    """A generator-level failure: nothing is written when one is raised."""


class RefusalError(Exception):
    """A machine is refused export; carries the refusal code."""

    def __init__(self, code: str, machine: str, detail: str) -> None:
        super().__init__(f"{code} ({machine}): {detail}")
        self.code = code
        self.machine = machine
        self.detail = detail


# ---------------------------------------------------------------------------
# The evaluated data model (the chart as structured data, engine-faithful).
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class JsonVal:
    """A ``serde_json::Value`` restricted to the exactly-decidable kinds."""

    kind: str
    value: Any

    def lean(self) -> str:
        if self.kind == "bool":
            return f".bool {'true' if self.value else 'false'}"
        if self.kind == "number":
            return f".number {int(self.value)}"
        return f".string {json_string(str(self.value))}"


def fold_guard(op: str, children: Sequence[Guard]) -> str:
    """The Lean emission of an ``all``/``any`` guard: a right-nested binary
    conjunction/disjunction chain (the empty list folds to the matching
    empty constructor). Shared.lean documents why the fold is needed."""
    ctor = "conjunction" if op == "all" else "disjunction"
    empty = "conjunctionEmpty" if op == "all" else "disjunctionEmpty"
    if not children:
        return f".{empty}"
    text = children[-1].lean()
    for child in reversed(tuple(children[:-1])):
        text = f".{ctor} ({child.lean()}) ({text})"
    return text


@dataclass(frozen=True)
class Guard:
    """The payload-evaluable guard subset (guard.rs::Guard)."""

    op: str
    key: str = ""
    value: JsonVal | None = None
    children: tuple[Guard, ...] = ()

    def lean(self) -> str:
        if self.op == "always":
            return ".always"
        if self.op == "never":
            return ".never"
        if self.op == "eventEq":
            assert self.value is not None
            return f".eventEq {json_string(self.key)} ({self.value.lean()})"
        if self.op == "not":
            return f".not ({self.children[0].lean()})"
        if self.op in ("all", "any"):
            return fold_guard(self.op, self.children)
        raise ExportError(f"guard op '{self.op}' has no Lean emission")


@dataclass(frozen=True)
class TransitionVal:
    """One ``model::Transition`` (state part; actions are context-only)."""

    src: str
    event: str
    dst: str
    guard: Guard | None
    label: str | None


@dataclass(frozen=True)
class StateVal:
    """One ``model::State``; the declared charts are all atomic."""

    id: str
    composite: bool = False


@dataclass(frozen=True)
class ChartDef:
    """A ``model::StatechartDef``: M = (S, Sigma, delta, s0, F)."""

    name: str
    schema_version: int
    states: tuple[StateVal, ...]
    alphabet: tuple[str, ...]
    transitions: tuple[TransitionVal, ...]
    initial: str
    finals: tuple[str, ...]


@dataclass(frozen=True)
class EnumVariant:
    """A value of a closed enum (LoopState, FrictionState, ...)."""

    enum_name: str
    variant: str
    enum_info: EnumInfo | None = None


@dataclass(frozen=True)
class EdgeVal:
    """One ``transition_refused::Edge`` of a MachineDef table."""

    id: str
    from_: EnumVariant
    event: EnumVariant
    guard: Any
    to: EnumVariant


@dataclass(frozen=True)
class MachineVal:
    """A ``transition_refused::MachineDef`` (the machines the chart builders
    of medulla-store project into StatechartDefs)."""

    name: str
    states: tuple[EnumVariant, ...]
    initial: EnumVariant
    terminals: tuple[EnumVariant, ...]
    events: tuple[EnumVariant, ...]
    guards: tuple[Any, ...]
    edges: tuple[EdgeVal, ...]


@dataclass
class IterVal:
    """An iterator value (eager: every declared chart is finite data)."""

    items: list[Any]


@dataclass
class ClosureVal:
    """A closure value: parameters, body node and the defining environment."""

    params: tuple[str, ...]
    tuple_param: bool
    body: Node
    env: Env
    scope: Path
    ss: str | None


@dataclass
class Env:
    """A lexical environment chain (locals, then captures, then scope)."""

    bindings: dict[str, Any]
    parent: Env | None = None

    def lookup(self, name: str) -> Any:
        env: Env | None = self
        while env is not None:
            if name in env.bindings:
                return env.bindings[name]
            env = env.parent
        raise ExportError(f"unbound name '{name}'")

    def has(self, name: str) -> bool:
        env: Env | None = self
        while env is not None:
            if name in env.bindings:
                return True
            env = env.parent
        return False

    def child(self, bindings: dict[str, Any]) -> Env:
        return Env(bindings, self)


def json_string(text: str) -> str:
    """A Lean string literal for ``text`` (control characters are refused)."""
    for char in text:
        if ord(char) < 0x20:
            raise ExportError(f"control character in string literal: {text!r}")
    escaped = text.replace("\\", "\\\\").replace('"', '\\"')
    return f'"{escaped}"'


# ---------------------------------------------------------------------------
# tree-sitter plumbing.
# ---------------------------------------------------------------------------

_LANGUAGE = Language(tree_sitter_rust.language())


def rel(path: Path, root: Path) -> str:
    try:
        return str(path.resolve().relative_to(root))
    except ValueError:
        return str(path)


def named(node: Node) -> list[Node]:
    return [child for child in node.children if child.is_named]


def _attrs_are_test(pending: Sequence[str]) -> bool:
    """True when an attribute marking the item as a test precedes it
    (tree-sitter attaches ``#[...]`` as a SIBLING ``attribute_item`` node
    before the item it decorates, so the item itself carries nothing)."""
    for text in pending:
        if "cfg(test)" in text or text.lstrip().startswith(("#[test", "# [test")):
            return True
    return False


def tag_test(items: Sequence[Node]) -> list[tuple[Node, bool]]:
    """Pair every non-attribute item with whether its preceding attributes
    mark it as a test; attribute items themselves are consumed."""
    out: list[tuple[Node, bool]] = []
    pending: list[str] = []
    for node in items:
        if node.type == "attribute_item":
            pending.append(node.text.decode())
            continue
        out.append((node, _attrs_are_test(pending)))
        pending = []
    return out


def find_equal(node: Node) -> Node | None:
    """The node after the ``=`` token of a declaration (the initializer)."""
    children = list(node.children)
    for index, child in enumerate(children):
        if child.type == "=":
            for candidate in children[index + 1 :]:
                if candidate.is_named:
                    return candidate
    return None


def path_segments(node: Node) -> list[str]:
    """The ``::``-separated segments of a path-like node, flattened (a nested
    ``scoped_identifier`` splits into its own segments; a bare leaf is one)."""
    segments: list[str] = []
    for child in named(node):
        if child.type in ("scoped_identifier", "scoped_type_identifier"):
            segments.extend(path_segments(child))
        else:
            segments.append(child.text.decode())
    return segments or [node.text.decode()]


# ---------------------------------------------------------------------------
# Per-file symbol scope.
# ---------------------------------------------------------------------------


@dataclass
class FileScope:
    """Everything one Rust file contributes to the evaluation."""

    path: Path
    root: Node
    const_nodes: dict[str, Node] = field(default_factory=dict)
    impl_consts: dict[tuple[str, str], Node] = field(default_factory=dict)
    fns: dict[str, Node] = field(default_factory=dict)
    uses: dict[str, str] = field(default_factory=dict)


@dataclass
class EnumInfo:
    """A closed enum: declaration order, stored/name texts, bool predicates."""

    name: str
    variants: tuple[str, ...]
    string_methods: dict[str, dict[str, str]] = field(default_factory=dict)
    bool_methods: dict[str, dict[str, bool]] = field(default_factory=dict)
    delegated: dict[str, str] = field(default_factory=dict)


@dataclass
class GlobalIndex:
    """The cross-file enum registry the evaluator resolves names against.

    The same enum name can be declared in two crates (Rust allows it); such
    names move to ``ambiguous`` and resolve only when exactly one candidate
    carries the referenced variant -- anything else fails closed."""

    enums: dict[str, EnumInfo] = field(default_factory=dict)
    ambiguous: dict[str, list[EnumInfo]] = field(default_factory=dict)


class Generator:
    """The whole pipeline: scan, evaluate, check, emit (one instance per run)."""

    def __init__(self, root: Path) -> None:
        self.root = root
        self.index = GlobalIndex()
        self.scopes: dict[Path, FileScope] = {}
        self.const_index: dict[str, list[Path]] = {}
        self.impl_const_index: dict[tuple[str, str], list[Path]] = {}
        self.const_cache: dict[tuple[str, str], Any] = {}
        self.skipped_unparseable: list[Path] = []

    # -- scanning ---------------------------------------------------------

    def rust_files(self) -> list[Path]:
        return sorted(self.root.glob("crates/*/src/**/*.rs"))

    def scan(self) -> None:
        """Parse every crate source file and build the symbol registries.

        A file tree-sitter cannot parse is a hard failure when it mentions
        ``StatechartDef`` (the name every chart declaration must spell, its
        imports included); a file that never mentions it cannot declare a
        medulla-statechart machine, so it is skipped and disclosed on stderr
        (tree-sitter-rust has no ``let ... else`` support; the affected files
        are never chart declarations). Skipping changes no output byte."""
        self.skipped_unparseable = []
        for path in self.rust_files():
            source = path.read_bytes()
            tree = Parser(_LANGUAGE).parse(source)
            if tree.root_node.has_error:
                if b"StatechartDef" in source:
                    raise ExportError(
                        f"{rel(path, self.root)}: unparseable and mentions "
                        "StatechartDef"
                    )
                self.skipped_unparseable.append(path)
                continue
            scope = FileScope(path=path, root=tree.root_node)
            self.scopes[path] = scope
            self._collect_items(scope, named(scope.root), None)

    def _collect_items(
        self, scope: FileScope, items: Sequence[Node], self_scope: str | None
    ) -> None:
        for node, is_test in tag_test(items):
            if is_test:
                continue
            kind = node.type
            if kind == "mod_item":
                self._collect_mod(scope, node)
            elif kind == "function_item":
                name = child_text(node, "name")
                if name:
                    scope.fns[name] = node
            elif kind in ("const_item", "static_item"):
                self._collect_const(scope, node, self_scope)
            elif kind == "impl_item":
                self._collect_impl(scope, node)
            elif kind == "enum_item":
                self._collect_enum(scope, node)
            elif kind == "use_declaration":
                for alias, full in use_entries(node):
                    scope.uses[alias] = full

    def _collect_mod(self, scope: FileScope, node: Node) -> None:
        body = node.child_by_field_name("body") or first_of(node, "declaration_list")
        if body is not None:
            self._collect_items(scope, named(body), None)

    def _collect_const(
        self, scope: FileScope, node: Node, self_scope: str | None
    ) -> None:
        name = child_text(node, "name")
        if not name:
            return
        value = find_equal(node)
        if value is None:
            return
        if self_scope is not None:
            scope.impl_consts[(self_scope, name)] = value
            self.impl_const_index.setdefault((self_scope, name), []).append(scope.path)
            return
        scope.const_nodes[name] = value
        self.const_index.setdefault(name, []).append(scope.path)

    def _collect_impl(self, scope: FileScope, node: Node) -> None:
        target = impl_target(node)
        if target is None:
            return
        body = first_of(node, "declaration_list")
        if body is None:
            return
        self._collect_items(scope, named(body), target)
        self._collect_enum_methods(scope, target, body)

    def _collect_enum(self, scope: FileScope, node: Node) -> None:
        name = child_text(node, "name")
        if name is None:
            for kid in named(node):
                if kid.type == "identifier":
                    name = kid.text.decode()
                    break
        if name is None:
            return
        variants: list[str] = []
        for kid in named(node):
            if kid.type == "enum_variant":
                variants.append(variant_name(kid))
            elif kid.type in ("declaration_list", "enum_variant_list"):
                for inner in named(kid):
                    if inner.type == "enum_variant":
                        variants.append(variant_name(inner))
        info = EnumInfo(name=name, variants=tuple(variants))
        candidates = self.index.ambiguous.get(name)
        if candidates is not None:
            if not any(c.variants == info.variants for c in candidates):
                candidates.append(info)
            return
        existing = self.index.enums.get(name)
        if existing is None:
            self.index.enums[name] = info
        elif existing.variants == info.variants:
            return
        else:
            del self.index.enums[name]
            self.index.ambiguous[name] = [existing, info]

    def _collect_enum_methods(self, scope: FileScope, target: str, body: Node) -> None:
        info = self.index.enums.get(target)
        if info is None:
            return
        for fn, is_test in tag_test(named(body)):
            if is_test or fn.type != "function_item":
                continue
            fn_name = child_text(fn, "name")
            if fn_name in ("stored", "name", "as_str"):
                mapping = self._string_method(info, fn)
                if mapping is not None:
                    info.string_methods.setdefault(fn_name, {}).update(mapping)
                else:
                    delegate = delegated_method(fn)
                    if delegate is not None:
                        info.delegated[fn_name] = delegate
            elif fn_name in ("is_active", "is_final"):
                bool_mapping = self._bool_method(info, fn)
                if bool_mapping is not None:
                    info.bool_methods.setdefault(fn_name, {}).update(bool_mapping)

    def _string_method(self, info: EnumInfo, fn: Node) -> dict[str, str] | None:
        body = fn.child_by_field_name("body") or last_named(fn)
        if body is None or body.type != "block":
            return None
        for statement in named(body):
            if statement.type != "expression_statement":
                continue
            inner = named(statement)
            if inner and inner[0].type == "match_expression":
                return self._match_arms(info, inner[0])
        return None

    def _match_arms(self, info: EnumInfo, expr: Node) -> dict[str, str] | None:
        block = first_of(expr, "match_block")
        if block is None:
            return None
        mapping: dict[str, str] = {}
        for arm in named(block):
            if arm.type != "match_arm":
                continue
            variant = match_arm_variant(arm)
            body = arm.child_by_field_name("body") or last_named(arm)
            if variant is None or body is None or body.type != "string_literal":
                return None
            mapping[variant] = unquote(body.text.decode())
        if set(mapping) != set(info.variants):
            return None
        return mapping

    def _bool_method(self, info: EnumInfo, fn: Node) -> dict[str, bool] | None:
        body = fn.child_by_field_name("body") or last_named(fn)
        if body is None or body.type != "block":
            return None
        expr: Node | None = None
        for statement in named(body):
            # A block value is its last expression; ``matches!(..)`` and
            # ``!matches!(..)`` appear bare (no expression_statement wrap).
            if statement.type == "expression_statement":
                inner = named(statement)
                if inner:
                    expr = inner[0]
            elif statement.type in ("macro_invocation", "unary_expression"):
                expr = statement
        if expr is None:
            return None
        negated = False
        if expr.type == "unary_expression":
            negated = first_token_text(expr) == "!"
            inner = named(expr)
            expr = inner[0] if inner else None
        if expr is None or expr.type != "macro_invocation":
            return None
        if named(expr)[0].text.decode() != "matches":
            return None
        listed = matches_macro_variants(expr, info.variants)
        if listed is None:
            return None
        return {v: ((v in listed) != negated) for v in info.variants}

    # -- name resolution ----------------------------------------------------

    def resolve_scope(self, path: Path) -> FileScope:
        scope = self.scopes.get(path)
        if scope is None:
            raise ExportError(f"file not scanned: {rel(path, self.root)}")
        return scope

    def const_value(self, path: Path, name: str, self_scope: str | None = None):
        """Evaluate one file-local const (cached; impl consts by scope key)."""
        scope = self.resolve_scope(path)
        if self_scope is not None:
            node = scope.impl_consts.get((self_scope, name))
            if node is None:
                raise ExportError(f"const {self_scope}::{name} not found")
            key = (f"impl::{self_scope}", name)
        else:
            node = scope.const_nodes.get(name)
            if node is None:
                raise ExportError(f"const {name} not found in {rel(path, self.root)}")
            key = (rel(path, self.root), name)
        if key in self.const_cache:
            return self.const_cache[key]
        value = self._eval_const_node(scope, self_scope, node)
        self.const_cache[key] = value
        return value

    def _eval_const_node(self, scope: FileScope, self_scope: str | None, node: Node):
        return self.eval_expr(node, Env(bindings={}), scope, self_scope)

    def _const_locations(self, name: str) -> list[Path]:
        return self.const_index.get(name, [])

    def enum_all(self, enum_name: str) -> Any:
        """The enum's ALL array, resolved across files (the impl may live in
        another crate than the chart body that names it) and checked to
        enumerate exactly the enum's variants: a chart that builds its state
        list from ALL must not silently drop one."""
        paths = self.impl_const_index.get((enum_name, "ALL"), [])
        if not paths:
            raise ExportError(f"enum '{enum_name}' has no ALL array")
        values = [self.const_value(path, "ALL", enum_name) for path in paths]
        first = values[0]
        for value in values[1:]:
            if value != first:
                raise ExportError(f"ambiguous ALL of enum '{enum_name}'")
        info = self.index.enums.get(enum_name)
        if info is not None and isinstance(first, list):
            names = [
                item.variant
                for item in first
                if isinstance(item, EnumVariant) and item.enum_name == enum_name
            ]
            if sorted(names) != sorted(info.variants):
                raise ExportError(f"ALL of {enum_name} does not enumerate its variants")
        return first

    def _expand_alias(self, segments: Sequence[str], scope: FileScope) -> list[str]:
        """Replace a file-level ``use ... as`` alias in the head position."""
        if not segments:
            return list(segments)
        full = scope.uses.get(segments[0])
        if full is None:
            return list(segments)
        return full.split("::") + list(segments[1:])

    def resolve_enum_ref(
        self, head: str, tail: str
    ) -> tuple[EnumInfo, str | None] | None:
        """Resolve ``Head::tail`` against the enum registry: an unambiguous
        enum by name, an ambiguous one only when exactly one candidate
        carries ``tail`` (or is the unique ALL holder). None = not a ref."""
        info = self.index.enums.get(head)
        if info is not None:
            if tail == "ALL":
                return info, None
            if tail in info.variants:
                return info, tail
            return None
        candidates = [
            candidate
            for candidate in self.index.ambiguous.get(head, [])
            if tail == "ALL" or tail in candidate.variants
        ]
        if len(candidates) == 1:
            return candidates[0], None if tail == "ALL" else tail
        return None

    # -- expression evaluation ----------------------------------------------

    def eval_block(
        self, node: Node, env: Env, scope: FileScope, self_scope: str | None
    ) -> Any:
        statements = [
            child
            for child in named(node)
            if child.type not in ("attribute_item", "line_comment", "block_comment")
        ]
        value: Any = None
        for index, statement in enumerate(statements):
            if statement.type == "let_declaration":
                self._eval_let(statement, env, scope, self_scope)
                continue
            if statement.type == "use_declaration":
                self._eval_use(statement, env, scope)
                continue
            result = self.eval_expr(statement, env, scope, self_scope)
            if index == len(statements) - 1:
                value = result
        return value

    def _eval_let(
        self, node: Node, env: Env, scope: FileScope, self_scope: str | None
    ) -> None:
        pattern = None
        for kid in named(node):
            if kid.type == "identifier":
                pattern = kid
                break
        value_node = find_equal(node)
        if pattern is None or value_node is None:
            raise ExportError(f"unsupported let pattern: {node.text.decode()[:60]!r}")
        env.bindings[pattern.text.decode()] = self.eval_expr(
            value_node, env, scope, self_scope
        )

    def _eval_use(self, node: Node, env: Env, scope: FileScope) -> None:
        for alias, full in use_entries(node):
            value = self.lookup_path(full.split("::"), scope, None, allow_skip=True)
            if value is not _SKIP:
                env.bindings[alias] = value

    def eval_expr(
        self, node: Node, env: Env, scope: FileScope, self_scope: str | None
    ) -> Any:
        handler = self._expr_handlers().get(node.type)
        if handler is None:
            raise ExportError(
                f"{rel(scope.path, self.root)}: cannot evaluate node "
                f"'{node.type}': {node.text.decode()[:80]!r}"
            )
        return handler(node, env, scope, self_scope)

    def _expr_handlers(self) -> dict[str, Callable[..., Any]]:
        return {
            "identifier": self._h_identifier,
            "scoped_identifier": self._h_path,
            "scoped_type_identifier": self._h_path,
            "string_literal": self._h_string,
            "boolean_literal": self._h_bool,
            "integer_literal": self._h_int,
            "array_expression": self._h_array,
            "tuple_expression": self._h_tuple,
            "call_expression": self._h_call,
            "field_expression": self._h_field,
            "index_expression": self._h_index,
            "unary_expression": self._h_unary,
            "reference_expression": self._h_reference,
            "binary_expression": self._h_binary,
            "struct_expression": self._h_struct,
            "closure_expression": self._h_closure,
            "macro_invocation": self._h_macro,
            "block": self._h_block,
            "expression_statement": self._h_statement,
        }

    def _h_identifier(
        self, node: Node, env: Env, scope: FileScope, ss: str | None
    ) -> Any:
        name = node.text.decode()
        if name == "None":
            return None
        if env.has(name):
            return env.lookup(name)
        if name in scope.const_nodes:
            return self.const_value(scope.path, name)
        return self.lookup_path([name], scope, ss, allow_skip=False)

    def _h_path(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        segments = path_segments(node)
        if segments and segments[0] == "Self" and ss is not None:
            segments = [ss] + segments[1:]
        return self.lookup_path(segments, scope, ss, allow_skip=False)

    def lookup_path(
        self,
        segments: Sequence[str],
        scope: FileScope,
        self_scope: str | None,
        allow_skip: bool,
    ) -> Any:
        segments = self._expand_alias(segments, scope)
        if len(segments) >= 2:
            head, tail = segments[-2], segments[-1]
            if head == "Guard" and tail in ("Always", "Never"):
                return Guard(op="always" if tail == "Always" else "never")
            resolved = self.resolve_enum_ref(head, tail)
            if resolved is not None:
                info, variant = resolved
                if variant is None:
                    return self.enum_all(info.name)
                return EnumVariant(enum_name=info.name, variant=variant, enum_info=info)
        last = segments[-1]
        locations = self._const_locations(last)
        if locations:
            values = [self.const_value(path, last) for path in locations]
            first = values[0]
            for value in values[1:]:
                if value != first:
                    raise ExportError(f"ambiguous const '{last}'")
            return first
        if allow_skip:
            return _SKIP
        joined = "::".join(segments)
        raise ExportError(f"unknown path '{joined}'")

    def _h_string(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        return unquote(node.text.decode())

    def _h_bool(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        return node.text.decode() == "true"

    def _h_int(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        return int(node.text.decode().replace("_", ""))

    def _h_array(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        return [self.eval_expr(child, env, scope, ss) for child in named(node)]

    def _h_tuple(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        return tuple(self._h_array(node, env, scope, ss))

    def _h_reference(
        self, node: Node, env: Env, scope: FileScope, ss: str | None
    ) -> Any:
        inner = named(node)
        if len(inner) != 1:
            raise ExportError(f"unsupported reference: {node.text.decode()[:60]}")
        return self.eval_expr(inner[0], env, scope, ss)

    def _h_unary(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        op = first_token_text(node)
        inner = named(node)
        if len(inner) != 1:
            raise ExportError(f"unsupported unary: {node.text.decode()[:60]}")
        value = self.eval_expr(inner[0], env, scope, ss)
        if op == "*":
            return value
        if op == "!":
            if not isinstance(value, bool):
                raise ExportError("negation of a non-boolean")
            return not value
        raise ExportError(f"unsupported unary operator '{op}'")

    def _h_binary(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        op = operator_text(node)
        parts = named(node)
        if len(parts) != 2 or op not in ("==", "!="):
            raise ExportError(
                f"unsupported binary operator '{op}' in {node.text.decode()[:60]!r}"
            )
        left = self.eval_expr(parts[0], env, scope, ss)
        right = self.eval_expr(parts[1], env, scope, ss)
        equal = left == right
        if op == "==":
            return equal
        return not equal

    def _h_index(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        parts = named(node)
        if len(parts) != 2:
            raise ExportError(f"unsupported index: {node.text.decode()[:60]}")
        target = self.eval_expr(parts[0], env, scope, ss)
        index = self.eval_expr(parts[1], env, scope, ss)
        if not isinstance(target, list) or not isinstance(index, int):
            raise ExportError(f"unsupported index expression: {parts[1].text.decode()}")
        return target[index]

    def _h_field(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        parts = named(node)
        if len(parts) != 2:
            raise ExportError(f"unsupported field access: {node.text.decode()[:60]}")
        target = self.eval_expr(parts[0], env, scope, ss)
        return field_of(target, parts[1].text.decode(), node, self)

    def _h_call(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        kids = named(node)
        if len(kids) < 2:
            raise ExportError("call without function or arguments")
        function, args_node = kids[0], kids[1]
        args = named(args_node)
        if function.type == "field_expression":
            return self._call_method(function, env, scope, ss, args)
        segments = path_segments(function)
        if not segments:
            raise ExportError(f"unsupported call: {node.text.decode()[:60]}")
        return self._call_path(segments, env, scope, ss, args)

    def _call_method(
        self,
        function: Node,
        env: Env,
        scope: FileScope,
        ss: str | None,
        args: Sequence[Node],
    ) -> Any:
        parts = named(function)
        if len(parts) != 2:
            raise ExportError(f"unsupported method call: {function.text.decode()[:60]}")
        receiver = self.eval_expr(parts[0], env, scope, ss)
        method = parts[1].text.decode()
        return self.call_method(receiver, method, args, env, scope, ss)

    def call_method(
        self,
        receiver: Any,
        method: str,
        args: Sequence[Node],
        env: Env,
        scope: FileScope,
        ss: str | None,
    ) -> Any:
        arg_values = [self.eval_expr(arg, env, scope, ss) for arg in args]
        table = METHOD_TABLE.get(type_of(receiver), {})
        handler = table.get(method)
        if handler is None:
            raise ExportError(
                f"method '{method}' not supported for {type_of(receiver)}"
            )
        return handler(self, receiver, arg_values, env, scope, ss)

    def _call_path(
        self,
        segments: Sequence[str],
        env: Env,
        scope: FileScope,
        ss: str | None,
        args: Sequence[Node],
    ) -> Any:
        name = segments[-1]
        if env.has(name):
            value = env.lookup(name)
            if isinstance(value, ClosureVal):
                return self.call_closure(value, args, env, scope, ss)
            raise ExportError(f"'{name}' is a value, not callable")
        if len(segments) >= 2 and segments[-2] in ("Transition", "State"):
            return self._ctor_call(name, segments[-2], args, env, scope, ss)
        if list(segments) == ["Vec", "new"]:
            return []
        if list(segments) == ["Default", "default"]:
            return {}
        if list(segments) == ["LazyLock", "new"]:
            raise ExportError("LazyLock::new is not evaluable in chart bodies")
        fn = scope.fns.get(name)
        if fn is not None:
            return self.call_fn(fn, args, env, scope, ss)
        value = self.lookup_path(segments, scope, ss, allow_skip=False)
        if isinstance(value, ClosureVal):
            return self.call_closure(value, args, env, scope, ss)
        joined = "::".join(segments)
        raise ExportError(f"cannot call '{joined}'")

    def _ctor_call(
        self,
        name: str,
        ctor: str,
        args: Sequence[Node],
        env: Env,
        scope: FileScope,
        ss: str | None,
    ) -> Any:
        values = [self.eval_expr(arg, env, scope, ss) for arg in args]
        if ctor == "Transition" and name == "new" and len(values) == 3:
            src, event, dst = values
            for value in (src, event, dst):
                if not isinstance(value, str):
                    raise ExportError(
                        f"Transition::new needs string labels, got {type(value)}"
                    )
            return TransitionVal(
                src=src,
                event=event,
                dst=dst,
                guard=None,
                label=None,
            )
        if ctor == "State" and name == "new" and len(values) == 1:
            if not isinstance(values[0], str):
                raise ExportError(
                    f"State::new needs a string id, got {type(values[0])}"
                )
            return StateVal(id=values[0])
        raise ExportError(
            f"unsupported constructor call {ctor}::{name} with {len(values)} args"
        )

    def call_fn(
        self,
        fn: Node,
        args: Sequence[Node],
        env: Env,
        scope: FileScope,
        ss: str | None,
    ) -> Any:
        params = parameter_names(fn)
        if len(params) != len(args):
            raise ExportError(
                f"{child_text(fn, 'name')}: {len(params)} params, {len(args)} args"
            )
        values = [self.eval_expr(arg, env, scope, ss) for arg in args]
        body = fn_body(fn)
        return self.eval_block(
            body,
            Env(bindings=dict(zip(params, values, strict=True))),
            scope,
            ss,
        )

    def call_closure(
        self,
        closure: ClosureVal,
        args: Sequence[Any],
        env: Env | None = None,
        scope: FileScope | None = None,
        ss: str | None = None,
    ) -> Any:
        # Call-site arguments arrive as AST nodes (from ``_call_path``) or as
        # already-evaluated values (from the iterator adapters); nodes are
        # evaluated in the caller's context before binding.
        values = [
            self.eval_expr(arg, env, scope, ss)
            if isinstance(arg, Node) and env is not None and scope is not None
            else arg
            for arg in args
        ]
        bindings = self._closure_bindings(closure, values)
        return self.eval_closure_body(closure, bindings)

    def _closure_bindings(
        self, closure: ClosureVal, args: Sequence[Any]
    ) -> dict[str, Any]:
        if closure.tuple_param:
            if len(args) != 1:
                raise ExportError("tuple-parameter closure called wrongly")
            item = args[0]
            if not isinstance(item, tuple) or len(item) != len(closure.params):
                raise ExportError("tuple destructuring mismatch")
            return dict(zip(closure.params, item, strict=True))
        if len(args) != len(closure.params):
            raise ExportError("closure arity mismatch")
        return dict(zip(closure.params, args, strict=True))

    def eval_closure_body(self, closure: ClosureVal, bindings: dict[str, Any]) -> Any:
        env = closure.env.child(bindings)
        scope = self.resolve_scope(closure.scope)
        if closure.body.type == "block":
            return self.eval_block(closure.body, env, scope, closure.ss)
        return self.eval_expr(closure.body, env, scope, closure.ss)

    def _h_closure(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        params_node = first_of(node, "closure_parameters")
        if params_node is None:
            raise ExportError("closure without parameters")
        params, tuple_param = _closure_params(params_node)
        body = last_named(node)
        if body is None:
            raise ExportError("closure without body")
        return ClosureVal(
            params=params,
            tuple_param=tuple_param,
            body=body,
            env=env,
            scope=scope.path,
            ss=ss,
        )

    def _h_macro(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        kids = named(node)
        if len(kids) < 2:
            raise ExportError("macro without a name or token tree")
        macro = kids[0].text.decode()
        tree = first_of(node, "token_tree")
        if tree is None:
            raise ExportError("macro without a token tree")
        if macro in ("serde_json::json", "json"):
            return self._macro_json(tree, env, scope, ss)
        if macro == "vec":
            return self._macro_vec(tree, env, scope, ss)
        raise ExportError(f"macro '{macro}' is not supported in chart bodies")

    def _macro_json(
        self, tree: Node, env: Env, scope: FileScope, ss: str | None
    ) -> JsonVal:
        pieces = split_top_level(inner_text(tree), ",")
        if len(pieces) != 1:
            raise ExportError("json! with multiple arguments is not supported")
        value = self._parse_piece(pieces[0], env, scope, ss)
        if isinstance(value, str):
            return JsonVal(kind="string", value=value)
        if isinstance(value, bool):
            return JsonVal(kind="bool", value=value)
        if isinstance(value, int):
            return JsonVal(kind="number", value=value)
        raise ExportError(
            f"json payload kind not in the decidable subset: {pieces[0][:60]!r}"
        )

    def _macro_vec(
        self, tree: Node, env: Env, scope: FileScope, ss: str | None
    ) -> list[Any]:
        content = inner_text(tree)
        pieces = [piece for piece in split_top_level(content, ",") if piece.strip()]
        return [self._parse_piece(piece, env, scope, ss) for piece in pieces]

    def _parse_piece(
        self, piece: str, env: Env, scope: FileScope, ss: str | None
    ) -> Any:
        # A bare expression is not a valid top-level item, so parse it inside
        # a ``let`` declaration (fail-closed: a parse error is a hard stop).
        wrapped = f"let __piece__ = ({piece});"
        tree = Parser(_LANGUAGE).parse(wrapped.encode())
        root = tree.root_node
        if root.has_error:
            raise ExportError(f"macro fragment does not parse: {piece[:60]!r}")
        decl = first_named(root)
        if decl is None or decl.type != "let_declaration":
            raise ExportError(f"macro fragment has no expression: {piece[:60]!r}")
        value_node = find_equal(decl)
        if value_node is None:
            raise ExportError(f"macro fragment has no expression: {piece[:60]!r}")
        if value_node.type == "parenthesized_expression":
            inner = named(value_node)
            if len(inner) != 1:
                raise ExportError(f"macro fragment is not one expression: {piece!r}")
            value_node = inner[0]
        return self.eval_expr(value_node, env, scope, ss)

    def _h_struct(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        kids = named(node)
        if not kids:
            raise ExportError("struct expression without a type")
        segments = path_segments(kids[0])
        type_path = "::".join(segments[-2:]) if len(segments) >= 2 else segments[-1]
        list_node = first_of(node, "field_initializer_list")
        if list_node is None:
            raise ExportError(f"struct without fields: {type_path}")
        fields = struct_fields(list_node, env, self, scope, ss)
        return build_struct(type_path, fields, node, self)

    def _h_block(self, node: Node, env: Env, scope: FileScope, ss: str | None) -> Any:
        return self.eval_block(node, env, scope, ss)

    def _h_statement(
        self, node: Node, env: Env, scope: FileScope, ss: str | None
    ) -> Any:
        inner = named(node)
        if not inner:
            raise ExportError("empty statement")
        return self.eval_expr(inner[0], env, scope, ss)


_SKIP = object()


# ---------------------------------------------------------------------------
# AST navigation helpers (small, total).
# ---------------------------------------------------------------------------


def child_text(node: Node, field: str) -> str | None:
    child = node.child_by_field_name(field)
    return None if child is None else child.text.decode()


def named_of(node: Node, kind: str) -> list[Node]:
    return [child for child in named(node) if child.type == kind]


def first_of(node: Node, kind: str) -> Node | None:
    found = named_of(node, kind)
    return found[0] if found else None


def first_named(node: Node) -> Node | None:
    kids = named(node)
    return kids[0] if kids else None


def last_named(node: Node) -> Node | None:
    kids = named(node)
    return kids[-1] if kids else None


def first_token_text(node: Node) -> str | None:
    for child in node.children:
        if not child.is_named:
            return child.text.decode()
    return None


def operator_text(node: Node) -> str:
    for child in node.children:
        if child.type in ("==", "!=", "<", ">", "<=", ">=", "+", "-", "*", "/"):
            return child.type
    return "?"


def unquote(text: str) -> str:
    body = text[1:-1]
    return body.replace('\\"', '"').replace("\\\\", "\\")


def inner_text(node: Node) -> str:
    text = node.text.decode()
    opens = [
        index
        for index in (text.find("("), text.find("["), text.find("{"))
        if index >= 0
    ]
    if not opens:
        return text
    open_index = min(opens)
    closer = {"(": ")", "[": "]", "{": "}"}[text[open_index]]
    return text[open_index + 1 : text.rfind(closer)]


def split_top_level(text: str, sep: str) -> list[str]:
    """Split on ``sep`` at bracket depth zero (macro token trees)."""
    pieces: list[str] = []
    depth = 0
    current: list[str] = []
    quote: str | None = None
    for char in text:
        if quote is not None:
            current.append(char)
            if char == quote:
                quote = None
            continue
        if char in ("'", '"'):
            quote = char
            current.append(char)
            continue
        if char in "([{":
            depth += 1
        elif char in ")]}":
            depth -= 1
        if char == sep and depth == 0:
            pieces.append("".join(current))
            current = []
            continue
        current.append(char)
    pieces.append("".join(current))
    return pieces


def parameter_names(fn: Node) -> list[str]:
    params = fn.child_by_field_name("parameters")
    if params is None:
        return []
    names: list[str] = []
    for param in named(params):
        if param.type != "parameter":
            continue
        pattern = first_named(param)
        if pattern is None:
            raise ExportError("parameter without a pattern")
        names.append(pattern.text.decode())
    return names


def fn_body(fn: Node) -> Node:
    body = fn.child_by_field_name("body")
    if body is not None:
        return body
    last = last_named(fn)
    if last is None or last.type != "block":
        raise ExportError(f"function without body: {child_text(fn, 'name')}")
    return last


def after_token(node: Node, token: str) -> Node | None:
    """The first named sibling after ``token`` (for '->' and ':' positions)."""
    kids = list(node.children)
    for index, kid in enumerate(kids):
        if kid.type != token:
            continue
        for nxt in kids[index + 1 :]:
            if nxt.is_named:
                return nxt
    return None


def return_type_node(fn: Node) -> Node | None:
    return after_token(fn, "->")


def impl_target(node: Node) -> str | None:
    kids = named(node)
    for index, kid in enumerate(kids):
        if kid.type not in ("type_identifier", "scoped_type_identifier"):
            continue
        following = kids[index + 1 :]
        if not following:
            continue
        if following[0].type in ("type_identifier", "scoped_type_identifier"):
            return last_segment(following[0])
        if following[0].type == "declaration_list":
            return last_segment(kid)
    return None


def last_segment(path_node: Node) -> str:
    segments = path_segments(path_node)
    return segments[-1] if segments else path_node.text.decode()


def match_arm_variant(arm: Node) -> str | None:
    pattern = arm.child_by_field_name("pattern")
    if pattern is None:
        pattern = first_of(arm, "match_pattern")
    if pattern is None:
        return None
    inner = first_named(pattern)
    if inner is None:
        return None
    segments = path_segments(inner)
    if len(segments) == 1:
        return segments[0]
    if len(segments) == 2:
        return segments[1]
    return None


def variant_name(variant: Node) -> str:
    name = child_text(variant, "name")
    if name is not None:
        return name
    for kid in named(variant):
        if kid.type == "identifier":
            return kid.text.decode()
    raise ExportError(f"enum variant without name: {variant.text.decode()[:40]!r}")


def matches_macro_variants(node: Node, variants: Sequence[str]) -> list[str] | None:
    tree = first_of(node, "token_tree")
    if tree is None:
        return None
    text = tree.text.decode()
    comma = text.find(",")
    if comma < 0:
        return None
    pattern_part = text[comma + 1 : text.rfind(")")]
    found: list[str] = []
    for piece in pattern_part.split("|"):
        piece = piece.strip()
        if not piece:
            continue
        segment = piece.rsplit("::", 1)[-1]
        if segment not in variants:
            return None
        found.append(segment)
    return found


def delegated_method(fn: Node) -> str | None:
    """``fn stored(self) { self.as_str() }`` delegates to ``as_str``."""
    body = fn.child_by_field_name("body") or last_named(fn)
    if body is None or body.type != "block":
        return None
    for statement in named(body):
        if statement.type != "expression_statement":
            continue
        inner = named(statement)
        if not inner:
            continue
        expr = inner[0]
        if expr.type != "call_expression":
            continue
        kids = named(expr)
        if len(kids) < 1:
            continue
        function = kids[0]
        if function.type != "field_expression":
            continue
        parts = named(function)
        if len(parts) == 2 and parts[0].type == "self":
            return parts[1].text.decode()
    return None


def use_entries(node: Node) -> list[tuple[str, str]]:
    """(alias, full path) for every import a ``use`` declaration binds."""
    entries: list[tuple[str, str]] = []
    walk_use(node, "", entries)
    return entries


def walk_use(node: Node, prefix: str, entries: list[tuple[str, str]]) -> None:
    for child in named(node):
        kind = child.type
        if kind == "use_as_clause":
            kids = named(child)
            if len(kids) >= 2:
                entries.append((kids[-1].text.decode(), kids[0].text.decode()))
        elif kind == "scoped_use_list":
            parts = [c for c in named(child) if c.type != "use_list"]
            path_prefix = parts[0].text.decode() if parts else ""
            for inner in named_of(child, "use_list"):
                walk_use(inner, path_prefix, entries)
        elif kind == "use_list":
            for inner in named(child):
                walk_use(inner, prefix, entries)
        elif kind in ("identifier", "scoped_identifier", "scoped_type_identifier"):
            full = f"{prefix}::{child.text.decode()}" if prefix else child.text.decode()
            entries.append((child.text.decode().rsplit("::", 1)[-1], full))


def is_lazy_lock(node: Node) -> bool:
    type_node = node.child_by_field_name("type")
    return type_node is not None and "LazyLock" in type_node.text.decode()


def _closure_params(params_node: Node) -> tuple[tuple[str, ...], bool]:
    params: list[str] = []
    tuple_param = False
    for param in named(params_node):
        if param.type == "tuple_pattern":
            tuple_param = True
            params.extend(child.text.decode() for child in named(param))
        elif param.type == "identifier":
            params.append(param.text.decode())
        elif param.type in ("parameter", "closure_parameter"):
            inner = first_named(param)
            if inner is None:
                raise ExportError(
                    f"closure parameter without pattern: {param.text.decode()[:40]}"
                )
            if inner.type == "identifier":
                params.append(inner.text.decode())
            elif inner.type == "tuple_pattern":
                tuple_param = True
                params.extend(child.text.decode() for child in named(inner))
            else:
                raise ExportError(f"unsupported closure parameter {inner.type}")
        else:
            raise ExportError(f"unsupported closure parameter {param.type}")
    if not params:
        raise ExportError("closure without parameters")
    return tuple(params), tuple_param


# ---------------------------------------------------------------------------
# Method tables (kept flat so every dispatcher stays within the complexity
# budget; an unsupported method is an error, never a guess).
# ---------------------------------------------------------------------------


def _iter_items(recv: Any) -> list[Any]:
    return recv.items if isinstance(recv, IterVal) else list(recv)


def _iter_map(gen: Generator, recv: Any, args: list[Any], env, scope, ss):
    closure = args[0]
    if not isinstance(closure, ClosureVal):
        raise ExportError("iterator adapter expects a closure")
    return IterVal([gen.call_closure(closure, [item]) for item in _iter_items(recv)])


def _iter_filter(gen: Generator, recv: Any, args: list[Any], env, scope, ss):
    closure = args[0]
    if not isinstance(closure, ClosureVal):
        raise ExportError("filter expects a closure")
    kept = [
        item for item in _iter_items(recv) if bool(gen.call_closure(closure, [item]))
    ]
    return IterVal(kept)


def _iter_flat_map(gen: Generator, recv: Any, args: list[Any], env, scope, ss):
    closure = args[0]
    if not isinstance(closure, ClosureVal):
        raise ExportError("flat_map expects a closure")
    out: list[Any] = []
    for item in _iter_items(recv):
        produced = gen.call_closure(closure, [item])
        if isinstance(produced, (IterVal, list)):
            out.extend(produced.items if isinstance(produced, IterVal) else produced)
        else:
            raise ExportError("flat_map closure must produce an iterator")
    return IterVal(out)


def _iter_chain(gen: Generator, recv: Any, args: list[Any], env, scope, ss):
    other = args[0]
    return IterVal(_iter_items(recv) + _iter_items(other))


def _iter_collect(gen: Generator, recv: Any, args: list[Any], env, scope, ss):
    return _iter_items(recv)


def _iter_len(gen: Generator, recv: Any, args: list[Any], env, scope, ss):
    return len(_iter_items(recv))


def _identity(gen: Generator, recv: Any, args: list[Any], env, scope, ss):
    return recv


def _enum_string(gen: Generator, recv: Any, args: list[Any], env, scope, ss):
    assert isinstance(recv, EnumVariant)
    info = recv.enum_info or gen.index.enums.get(recv.enum_name)
    if info is None:
        raise ExportError(f"unknown enum '{recv.enum_name}'")
    for method in ("stored", "name", "as_str"):
        mapping = info.string_methods.get(method)
        if mapping is None:
            continue
        if recv.variant in mapping:
            return mapping[recv.variant]
        target = info.delegated.get(method)
        target_map = info.string_methods.get(target or "")
        if target_map and recv.variant in target_map:
            return target_map[recv.variant]
    raise ExportError(
        f"enum '{recv.enum_name}' has no stored/name text for {recv.variant}"
    )


def _enum_bool(gen: Generator, recv: Any, method: str, args: list[Any], env, scope, ss):
    assert isinstance(recv, EnumVariant)
    info = recv.enum_info or gen.index.enums.get(recv.enum_name)
    if info is None:
        raise ExportError(f"unknown enum '{recv.enum_name}'")
    mapping = info.bool_methods.get(method)
    if mapping is not None and recv.variant in mapping:
        return mapping[recv.variant]
    raise ExportError(
        f"enum '{recv.enum_name}' has no {method} predicate for {recv.variant}"
    )


def _make_enum_bool(method: str) -> Callable[..., Any]:
    def handler(gen: Generator, recv: Any, args: list[Any], env, scope, ss):
        return _enum_bool(gen, recv, method, args, env, scope, ss)

    return handler


def _with_guard(gen: Generator, recv: Any, args: list[Any], env, scope, ss):
    assert isinstance(recv, TransitionVal)
    return TransitionVal(
        src=recv.src,
        event=recv.event,
        dst=recv.dst,
        guard=args[0],
        label=recv.label,
    )


def _with_actions(gen: Generator, recv: Any, args: list[Any], env, scope, ss):
    assert isinstance(recv, TransitionVal)
    return TransitionVal(
        src=recv.src,
        event=recv.event,
        dst=recv.dst,
        guard=recv.guard,
        label=recv.label,
    )


def _list_clone(gen: Generator, recv: Any, args: list[Any], env, scope, ss):
    return list(recv)


def _list_extend(gen: Generator, recv: Any, args: list[Any], env, scope, ss):
    item = args[0]
    values = item.items if isinstance(item, IterVal) else list(item)
    recv.extend(values)
    return recv


def _list_push(gen: Generator, recv: Any, args: list[Any], env, scope, ss):
    recv.append(args[0])
    return recv


TYPE_NAMES: dict[type, str] = {
    str: "str",
    int: "int",
    list: "list",
    dict: "dict",
    IterVal: "iter",
    EnumVariant: "enum",
    TransitionVal: "transition",
    Guard: "guard",
    MachineVal: "machine",
    EdgeVal: "edge",
    ClosureVal: "closure",
    JsonVal: "json",
    StateVal: "state",
    ChartDef: "chart",
}


def type_of(value: Any) -> str:
    if value is None:
        return "none"
    cls = type(value)
    if cls is bool:
        return "bool"
    return TYPE_NAMES.get(cls, cls.__name__)


METHOD_TABLE: dict[str, dict[str, Callable[..., Any]]] = {
    "list": {
        "iter": lambda g, r, a, e, s, x: IterVal(list(r)),
        "into_iter": lambda g, r, a, e, s, x: IterVal(list(r)),
        "clone": _list_clone,
        "extend": _list_extend,
        "push": _list_push,
    },
    "iter": {
        "map": _iter_map,
        "filter": _iter_filter,
        "flat_map": _iter_flat_map,
        "chain": _iter_chain,
        "collect": _iter_collect,
        "len": _iter_len,
        "clone": _identity,
    },
    "str": {
        "to_string": _identity,
        "to_owned": _identity,
        "into": _identity,
        "clone": _identity,
        "as_str": _identity,
    },
    "bool": {"clone": _identity},
    "int": {"clone": _identity},
    "enum": {
        "stored": _enum_string,
        "name": _enum_string,
        "as_str": _enum_string,
        "is_active": _make_enum_bool("is_active"),
        "is_final": _make_enum_bool("is_final"),
        "clone": _identity,
    },
    "transition": {
        "with_guard": _with_guard,
        "with_actions": _with_actions,
        "clone": _identity,
    },
    "guard": {"clone": _identity},
    "closure": {},
    "machine": {},
    "edge": {},
    "none": {},
    "dict": {},
}


def field_of(target: Any, name: str, node: Node, gen: Generator) -> Any:
    """Attribute access on the evaluated values (MachineDef/Edge projections)."""
    if isinstance(target, MachineVal):
        table: dict[str, Any] = {
            "name": target.name,
            "states": list(target.states),
            "initial": target.initial,
            "terminals": list(target.terminals),
            "events": list(target.events),
            "guards": list(target.guards),
            "edges": list(target.edges),
        }
        if name in table:
            return table[name]
    if isinstance(target, EdgeVal):
        table_edge: dict[str, Any] = {
            "id": target.id,
            "from": target.from_,
            "event": target.event,
            "guard": target.guard,
            "to": target.to,
        }
        if name in table_edge:
            return table_edge[name]
    if isinstance(target, EnumVariant):
        raise ExportError(f"field '{name}' on enum variant {target.variant}")
    raise ExportError(
        f"field '{name}' not supported on {type_of(target)}: "
        f"{node.text.decode()[:60]!r}"
    )


def struct_fields(
    list_node: Node, env: Env, gen: Generator, scope: FileScope, ss: str | None
) -> dict[str, Any]:
    fields: dict[str, Any] = {}
    for child in named(list_node):
        if child.type == "field_initializer":
            parts = named(child)
            if len(parts) != 2:
                raise ExportError(
                    f"unsupported field initializer: {child.text.decode()[:60]}"
                )
            fields[parts[0].text.decode()] = gen.eval_expr(parts[1], env, scope, ss)
        elif child.type == "shorthand_field_initializer":
            name = named(child)[0].text.decode()
            fields[name] = env.lookup(name)
    return fields


def need(fields: dict[str, Any], key: str, what: str) -> Any:
    if key not in fields:
        raise ExportError(f"{what}: missing field '{key}'")
    return fields[key]


GUARD_CONTEXT_OPS = {
    "Guard::Exists": "exists",
    "Guard::Missing": "missing",
    "Guard::Eq": "eq",
    "Guard::Ne": "ne",
    "Guard::Gt": "gt",
    "Guard::Ge": "ge",
    "Guard::Lt": "lt",
    "Guard::Le": "le",
}


def build_context_guard(type_path: str, fields: dict[str, Any]) -> Guard:
    """Parse one context-reading guard of guard.rs. Parsing (not rejecting
    at parse time) lets a chart using one reach the definition-time gate,
    which refuses it with FORMAL_GUARD_UNSUPPORTED: the payload subset
    cannot model a context read, so it is never exported."""
    op = GUARD_CONTEXT_OPS[type_path]
    key = str(need(fields, "key", type_path))
    if op in ("eq", "ne"):
        return Guard(op=op, key=key, value=need(fields, "value", type_path))
    return Guard(op=op, key=key)


def build_struct(
    type_path: str, fields: dict[str, Any], node: Node, gen: Generator
) -> Any:
    if type_path == "StatechartDef":
        return ChartDef(
            name=str(need(fields, "name", "StatechartDef")),
            schema_version=int(need(fields, "schema_version", "StatechartDef")),
            states=tuple(need(fields, "states", "StatechartDef")),
            alphabet=tuple(need(fields, "alphabet", "StatechartDef")),
            transitions=tuple(need(fields, "transitions", "StatechartDef")),
            initial=str(need(fields, "initial", "StatechartDef")),
            finals=tuple(need(fields, "finals", "StatechartDef")),
        )
    if type_path == "Guard::EventEq":
        value = need(fields, "value", "Guard::EventEq")
        if not isinstance(value, JsonVal):
            raise ExportError("EventEq value is not a json literal")
        return Guard(
            op="eventEq", key=str(need(fields, "key", "Guard::EventEq")), value=value
        )
    if type_path in ("Guard::All", "Guard::Any"):
        op = "all" if type_path.endswith("All") else "any"
        return Guard(op=op, children=tuple(need(fields, "guards", type_path)))
    if type_path == "Guard::Not":
        return Guard(op="not", children=(need(fields, "guard", "Guard::Not"),))
    if type_path == "Edge":
        return EdgeVal(
            id=str(need(fields, "id", "Edge")),
            from_=need(fields, "from", "Edge"),
            event=need(fields, "event", "Edge"),
            guard=need(fields, "guard", "Edge"),
            to=need(fields, "to", "Edge"),
        )
    if type_path == "MachineDef":
        return MachineVal(
            name=str(need(fields, "name", "MachineDef")),
            states=tuple(need(fields, "states", "MachineDef")),
            initial=need(fields, "initial", "MachineDef"),
            terminals=tuple(need(fields, "terminals", "MachineDef")),
            events=tuple(need(fields, "events", "MachineDef")),
            guards=tuple(need(fields, "guards", "MachineDef")),
            edges=tuple(need(fields, "edges", "MachineDef")),
        )
    if type_path == "Action::Log":
        return ("log", str(need(fields, "message", "Action::Log")))
    if type_path == "Action::Assign":
        return (
            "assign",
            str(need(fields, "key", "Action::Assign")),
            need(fields, "value", "Action::Assign"),
        )
    if type_path == "ActionValue::Event":
        return ("event", str(need(fields, "key", "ActionValue::Event")))
    if type_path in GUARD_CONTEXT_OPS:
        return build_context_guard(type_path, fields)
    raise ExportError(f"struct '{type_path}' is not supported in chart bodies")


# ---------------------------------------------------------------------------
# Machine discovery (the declared universe).
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class MachineSource:
    """One discovered declared machine: the fn that builds it."""

    name: str
    path: Path
    kind: str  # "fn" | "static"


def discover(gen: Generator) -> list[MachineSource]:
    """Every non-test item whose type is ``StatechartDef`` and that takes no
    parameters (a parameterised ``-> StatechartDef`` fn is a builder helper,
    evaluated on demand, not a declared machine)."""
    machines: list[MachineSource] = []
    for _path, scope in gen.scopes.items():
        for node, is_test in tag_test(named(scope.root)):
            if is_test:
                continue
            machines.extend(discover_top(gen, scope, node))
    ordered = {machine.name: machine for machine in machines}
    if len(ordered) != len(machines):
        raise ExportError("duplicate machine names discovered")
    return [ordered[name] for name in sorted(ordered)]


def discover_top(gen: Generator, scope: FileScope, node: Node) -> list[MachineSource]:
    if node.type == "mod_item":
        return discover_in_mod(scope, node)
    if node.type == "function_item":
        return machine_from_fn(scope, node)
    if node.type == "static_item" and not is_lazy_lock(node):
        return machine_from_static(scope, node)
    return []


def discover_in_mod(scope: FileScope, node: Node) -> list[MachineSource]:
    body = node.child_by_field_name("body") or first_of(node, "declaration_list")
    if body is None:
        return []
    out: list[MachineSource] = []
    for child, is_test in tag_test(named(body)):
        if is_test:
            continue
        if child.type == "function_item":
            out.extend(machine_from_fn(scope, child))
        elif child.type == "mod_item":
            out.extend(discover_in_mod(scope, child))
    return out


def machine_from_fn(scope: FileScope, node: Node) -> list[MachineSource]:
    returns = return_type_node(node)
    if returns is None or "StatechartDef" not in returns.text.decode():
        return []
    params = node.child_by_field_name("parameters")
    if params is not None and named(params):
        return []
    name = child_text(node, "name")
    if name is None:
        raise ExportError("chart fn without a name")
    return [MachineSource(name=name, path=scope.path, kind="fn")]


def machine_from_static(scope: FileScope, node: Node) -> list[MachineSource]:
    type_node = after_token(node, ":")
    if type_node is None or type_node.text.decode() != "StatechartDef":
        return []
    name = child_text(node, "name")
    if name is None:
        raise ExportError("chart static without a name")
    return [MachineSource(name=name, path=scope.path, kind="static")]


def evaluate_machine(gen: Generator, machine: MachineSource) -> ChartDef:
    """Statically evaluate one declared machine's definition into a ChartDef."""
    scope = gen.resolve_scope(machine.path)
    if machine.kind == "static":
        for node in named(scope.root):
            if node.type == "static_item" and child_text(node, "name") == machine.name:
                value = find_equal(node)
                if value is None:
                    raise ExportError(f"static {machine.name} has no value")
                chart = gen.eval_expr(value, Env(bindings={}), scope, None)
                return as_chart(chart, machine.name)
        raise ExportError(f"static {machine.name} vanished")
    fn = scope.fns.get(machine.name)
    if fn is None:
        raise ExportError(f"chart fn {machine.name} vanished")
    chart = gen.eval_block(fn_body(fn), Env(bindings={}), scope, None)
    return as_chart(chart, machine.name)


def as_chart(value: Any, machine: str) -> ChartDef:
    if not isinstance(value, ChartDef):
        raise ExportError(f"{machine}: definition did not evaluate to a StatechartDef")
    return value


# ---------------------------------------------------------------------------
# The definition-time checks (mirror of crates/medulla-statechart/src/check.rs)
# and the refusal mapping.
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class DefErrorLite:
    kind: str
    detail: str


DEAD_STATE_ERRORS = {"UnreachableState"}
UNTOTAL_ERRORS = {
    "TransitionToUndeclared",
    "EventNotInAlphabet",
    "CompositeUnsupported",
}


def state_ids(chart: ChartDef) -> list[str]:
    return [state.id for state in chart.states]


def validate_chart(chart: ChartDef) -> tuple[list[DefErrorLite], list[str]]:
    """Mirror of check.rs::validate; returns (errors, warnings) in check.rs
    order. Any error refuses the export."""
    errors: list[DefErrorLite] = []
    warnings: list[str] = []
    ids = state_ids(chart)
    declared = set(ids)
    if not ids:
        errors.append(DefErrorLite("NoStates", "chart has no states"))
    seen: set[str] = set()
    for state_id in ids:
        if state_id in seen:
            errors.append(DefErrorLite("DuplicateState", state_id))
        seen.add(state_id)
    for state in chart.states:
        if state.composite:
            errors.append(DefErrorLite("CompositeUnsupported", f"state {state.id}"))
    alphabet_seen: set[str] = set()
    for symbol in chart.alphabet:
        if symbol in alphabet_seen:
            errors.append(DefErrorLite("DuplicateAlphabetSymbol", symbol))
        alphabet_seen.add(symbol)
    if chart.initial not in declared:
        errors.append(DefErrorLite("InitialNotDeclared", chart.initial))
    for final_id in chart.finals:
        if final_id not in declared:
            errors.append(DefErrorLite("FinalNotDeclared", final_id))
    finals = set(chart.finals)
    for transition in chart.transitions:
        label = (
            transition.label or f"{transition.src}-{transition.event}->{transition.dst}"
        )
        check_transition(
            chart, declared, alphabet_seen, finals, transition, label, errors
        )
    warnings.extend(alphabet_warnings(chart))
    if chart.initial in declared:
        reachable = reachable_set(chart)
        for state_id in ids:
            if state_id not in reachable:
                errors.append(DefErrorLite("UnreachableState", state_id))
    return errors, warnings


def check_transition(
    chart: ChartDef,
    declared: set[str],
    alphabet: set[str],
    finals: set[str],
    transition: TransitionVal,
    label: str,
    errors: list[DefErrorLite],
) -> None:
    if transition.src not in declared:
        errors.append(DefErrorLite("TransitionFromUndeclared", label))
    if transition.dst not in declared:
        errors.append(DefErrorLite("TransitionToUndeclared", label))
    if transition.event not in alphabet:
        errors.append(DefErrorLite("EventNotInAlphabet", label))
    if transition.src in finals:
        errors.append(DefErrorLite("FinalHasOutgoing", label))


def alphabet_warnings(chart: ChartDef) -> list[str]:
    used = {transition.event for transition in chart.transitions}
    return [
        f"UnusedAlphabetSymbol:{symbol}"
        for symbol in chart.alphabet
        if symbol not in used
    ]


def reachable_set(chart: ChartDef) -> set[str]:
    """check.rs::reachable_from (flat charts: edges only, guards ignored)."""
    if chart.initial not in set(state_ids(chart)):
        return set()
    reachable = {chart.initial}
    queue = [chart.initial]
    while queue:
        current = queue.pop(0)
        for transition in chart.transitions:
            if transition.src == current and transition.dst not in reachable:
                reachable.add(transition.dst)
                queue.append(transition.dst)
    return reachable


def guard_subset_errors(chart: ChartDef) -> list[DefErrorLite]:
    """Every guard must live in the payload-evaluable subset with decidable
    JSON values; context-reading guards are refused, never exported."""
    errors: list[DefErrorLite] = []
    for index, transition in enumerate(chart.transitions):
        if transition.guard is not None:
            walk_guard(transition.guard, f"transition {index}", errors)
    return errors


def walk_guard(guard: Guard, where: str, errors: list[DefErrorLite]) -> None:
    if guard.op not in GUARD_SUBSET or guard.op in CONTEXT_GUARDS:
        errors.append(DefErrorLite(REFUSAL_GUARD, f"{where}: {guard.op}"))
        return
    if guard.op == "eventEq":
        assert guard.value is not None
        if guard.value.kind not in JSON_KINDS:
            errors.append(DefErrorLite(REFUSAL_GUARD, f"{where}: payload kind"))
    for child in guard.children:
        walk_guard(child, where, errors)


def refusal_for(errors: Sequence[DefErrorLite]) -> str | None:
    kinds = {error.kind for error in errors}
    if kinds & UNTOTAL_ERRORS:
        return REFUSAL_UNTOTAL
    if kinds & DEAD_STATE_ERRORS:
        return REFUSAL_DEAD_STATE
    if any(error.kind == REFUSAL_GUARD for error in errors):
        return REFUSAL_GUARD
    if errors:
        return REFUSAL_DEF_ERROR
    return None


def check_machine(chart: ChartDef) -> tuple[list[DefErrorLite], list[str]]:
    """Full definition-time gate: structural validity + guard subset."""
    errors, warnings = validate_chart(chart)
    errors.extend(guard_subset_errors(chart))
    return errors, warnings


# ---------------------------------------------------------------------------
# The transition-function mirror (transition.rs) used for the relation table,
# the reachability derivations and the sampled-pair checks.
# ---------------------------------------------------------------------------

Payload = tuple[tuple[str, JsonVal], ...]


def eval_guard(guard: Guard | None, payload: Payload) -> bool:
    if guard is None:
        return True
    if guard.op == "always":
        return True
    if guard.op == "never":
        return False
    if guard.op == "eventEq":
        assert guard.value is not None
        return any(key == guard.key and value == guard.value for key, value in payload)
    if guard.op == "all":
        return all(eval_guard(child, payload) for child in guard.children)
    if guard.op == "any":
        return any(eval_guard(child, payload) for child in guard.children)
    return not eval_guard(guard.children[0], payload)


def cell_candidates(
    transitions: Sequence[TransitionVal], src: str, event: str
) -> list[TransitionVal]:
    return [t for t in transitions if t.src == src and t.event == event]


def step(
    transitions: Sequence[TransitionVal], src: str, event: str, payload: Payload
) -> tuple[str, str, str | None]:
    """Mirror of transition.rs on the declared grid: ('fired', dst, label) or
    ('noop', reason, None)."""
    candidates = cell_candidates(transitions, src, event)
    for candidate in candidates:
        if eval_guard(candidate.guard, payload):
            return ("fired", candidate.dst, candidate.label)
    reason = "noTransitionDefined" if not candidates else "allGuardsFalse"
    return ("noop", reason, None)


def coverage_cell(
    transitions: Sequence[TransitionVal], src: str, event: str
) -> tuple[str, Any]:
    """Mirror of check.rs::coverage for flat charts."""
    candidates = cell_candidates(transitions, src, event)
    if not candidates:
        return ("noOp", None)
    if len(candidates) == 1:
        only = candidates[0]
        return ("defined", (only.dst, only.guard is not None))
    return ("definedMany", tuple(t.dst for t in candidates))


def coverage_matrix(chart: ChartDef) -> list[tuple[str, str, tuple[str, Any]]]:
    return [
        (src, event, coverage_cell(chart.transitions, src, event))
        for src in state_ids(chart)
        for event in chart.alphabet
    ]


def alt_value(value: JsonVal) -> JsonVal:
    """A decidable value different from ``value`` (to falsify a guard)."""
    if value.kind == "bool":
        return JsonVal("bool", not bool(value.value))
    if value.kind == "number":
        return JsonVal("number", int(value.value) + 1)
    return JsonVal("string", str(value.value) + "!")


def probe_for_true(guard: Guard | None) -> Payload | None:
    """A payload enabling ``guard``, or None when no payload can."""
    if guard is None or guard.op == "always":
        return ()
    if guard.op == "never":
        return None
    if guard.op == "eventEq":
        assert guard.value is not None
        return ((guard.key, guard.value),)
    if guard.op == "all":
        return merge_payloads(
            child_probe(probe_for_true, child) for child in guard.children
        )
    if guard.op == "any":
        for child in guard.children:
            payload = probe_for_true(child)
            if payload is not None:
                return payload
        return None
    return probe_for_false(guard.children[0])


def probe_for_false(guard: Guard) -> Payload | None:
    """A payload falsifying ``guard``, or None when no payload can."""
    if guard.op == "always":
        return None
    if guard.op == "never":
        return ()
    if guard.op == "eventEq":
        assert guard.value is not None
        return ((guard.key, alt_value(guard.value)),)
    if guard.op == "all":
        for child in guard.children:
            payload = probe_for_false(child)
            if payload is not None:
                return payload
        return None
    if guard.op == "any":
        return merge_payloads(
            child_probe(probe_for_false, child) for child in guard.children
        )
    return probe_for_true(guard.children[0])


def child_probe(fn: Callable[[Guard], Payload | None], child: Guard) -> Payload | None:
    return fn(child)


def merge_payloads(payloads: Any) -> Payload | None:
    merged: dict[str, JsonVal] = {}
    for payload in payloads:
        if payload is None:
            return None
        for key, value in payload:
            if key in merged and merged[key] != value:
                return None
            merged[key] = value
    return tuple(merged.items())


def cell_probes(
    transitions: Sequence[TransitionVal], src: str, event: str
) -> list[Payload]:
    """The sampled payloads of one cell: the empty payload plus one enabling
    (or falsifying) probe per candidate guard."""
    probes: list[Payload] = [()]
    seen: set[Payload] = {()}
    for candidate in cell_candidates(transitions, src, event):
        payload = probe_for_true(candidate.guard) if candidate.guard is not None else ()
        if payload is None or payload in seen:
            continue
        seen.add(payload)
        probes.append(payload)
    return probes


@dataclass
class Derivation:
    """One firing step of a reachability derivation."""

    src: str
    event: str
    payload: Payload
    dst: str
    label: str | None


def derivation_parents(chart: ChartDef) -> dict[str, Derivation | None] | None:
    """BFS under the SIMULATED transition semantics (first enabled edge wins):
    the computational counterpart of the Lean ``Reachable`` inductive. None
    when some declared state has no firing path from the initial state."""
    parents: dict[str, Derivation | None] = {chart.initial: None}
    queue = [chart.initial]
    while queue:
        current = queue.pop(0)
        for event in chart.alphabet:
            for payload in cell_probes(chart.transitions, current, event):
                outcome = step(chart.transitions, current, event, payload)
                if outcome[0] != "fired":
                    continue
                dst = outcome[1]
                if dst in parents:
                    continue
                parents[dst] = Derivation(
                    src=current,
                    event=event,
                    payload=payload,
                    dst=dst,
                    label=outcome[2],
                )
                queue.append(dst)
    if len(parents) != len(set(state_ids(chart))):
        return None
    return parents


def derivation_chain(
    chart: ChartDef, target: str, parents: dict[str, Derivation | None]
) -> list[Derivation]:
    chain: list[Derivation] = []
    current = target
    while parents[current] is not None:
        derivation = parents[current]
        assert derivation is not None
        chain.append(derivation)
        current = derivation.src
    chain.reverse()
    return chain


def relation_table(chart: ChartDef) -> list[dict[str, Any]]:
    """The sampled (state, event, payload) -> outcome relation: the exported
    transition function on every cell's probes."""
    rows: list[dict[str, Any]] = []
    for src in state_ids(chart):
        for event in chart.alphabet:
            for payload in cell_probes(chart.transitions, src, event):
                outcome = step(chart.transitions, src, event, payload)
                rows.append(
                    {
                        "state": src,
                        "event": event,
                        "payload": payload_json(payload),
                        "outcome": outcome_json(outcome),
                    }
                )
    return rows


def payload_json(payload: Payload) -> list[list[Any]]:
    return [[key, json_value_out(value)] for key, value in payload]


def json_value_out(value: JsonVal) -> dict[str, Any]:
    return {"kind": value.kind, "value": value.value}


def outcome_json(outcome: tuple[str, str, str | None]) -> dict[str, Any]:
    if outcome[0] == "fired":
        return {"kind": "fired", "target": outcome[1], "label": outcome[2]}
    return {"kind": "noop", "reason": outcome[1]}


# ---------------------------------------------------------------------------
# Lean emission.
# ---------------------------------------------------------------------------


def lean_ident(name: str) -> str:
    if not IDENT_RE.match(name):
        raise ExportError(f"'{name}' is not a valid Lean identifier")
    return name


def emit_transitions(chart: ChartDef) -> str:
    rows = []
    for transition in chart.transitions:
        src = lean_ident(transition.src)
        event = lean_ident(transition.event)
        dst = lean_ident(transition.dst)
        guard = (
            "none" if transition.guard is None else f"some ({transition.guard.lean()})"
        )
        label = (
            "none"
            if transition.label is None
            else f"some {json_string(transition.label)}"
        )
        rows.append(
            f"{{ src := .{src}, event := .{event}, dst := .{dst}, "
            f"guard := {guard}, label := {label} }}"
        )
    if not rows:
        return "  []"
    return "[\n  " + "\n, ".join(row.strip() for row in rows) + "\n  ]"


def emit_coverage_literal(chart: ChartDef) -> str:
    rows = []
    for src, event, cell in coverage_matrix(chart):
        kind, payload = cell
        if kind == "defined":
            dst, guarded = payload
            rendered = f".defined .{lean_ident(dst)} {'true' if guarded else 'false'}"
        elif kind == "definedMany":
            targets = ", ".join(f".{lean_ident(dst)}" for dst in payload)
            rendered = f".definedMany [{targets}]"
        else:
            rendered = ".noOp"
        rows.append(f"(.{lean_ident(src)}, .{lean_ident(event)}, {rendered})")
    if not rows:
        return "[]"
    return "[\n  " + "\n, ".join(rows) + "\n  ]"


def emit_step_literal(chart: ChartDef) -> str:
    rows = []
    for src in state_ids(chart):
        for event in chart.alphabet:
            outcome = step(chart.transitions, src, event, ())
            if outcome[0] == "fired":
                label = (
                    "none" if outcome[2] is None else f"some {json_string(outcome[2])}"
                )
                rendered = f".fired .{lean_ident(outcome[1])} {label}"
            else:
                reason = (
                    ".noTransitionDefined"
                    if outcome[1] == "noTransitionDefined"
                    else ".allGuardsFalse"
                )
                rendered = f".noOp {reason}"
            rows.append(f"(.{lean_ident(src)}, .{lean_ident(event)}, {rendered})")
    if not rows:
        return "[]"
    return "[\n  " + "\n, ".join(rows) + "\n  ]"


def emit_payload_lean(payload: Payload) -> str:
    if not payload:
        return "[]"
    parts = [f"({json_string(key)}, ({value.lean()}))" for key, value in payload]
    return "[\n" + "\n  , ".join(f"  {part}" for part in parts) + "\n  ]"


def emit_reachability(chart: ChartDef, parents: dict[str, Derivation | None]) -> str:
    lines: list[str] = []
    for state_id in state_ids(chart):
        ctor = lean_ident(state_id)
        chain = derivation_chain(chart, state_id, parents)
        term = "Reachable.init" if not chain else build_reach_term(chain)
        lines.append(
            f"/-- `{state_id}` is reachable from the initial state. -/\n"
            f"theorem reach_{ctor} : Reachable transitions initial .{ctor} :=\n"
            f"  {term}"
        )
    return "\n\n".join(lines)


def reach_fact(derivation: Derivation) -> str:
    return (
        f"(by decide : transitionStep transitions "
        f".{lean_ident(derivation.src)} .{lean_ident(derivation.event)} "
        f"{emit_payload_lean(derivation.payload)} = "
        f"StepResult.fired .{lean_ident(derivation.dst)} "
        f"{label_lean(derivation.label)})"
    )


def build_reach_term(chain: list[Derivation]) -> str:
    term = f"Reachable.step Reachable.init {reach_fact(chain[0])}"
    for derivation in chain[1:]:
        term = f"Reachable.step (\n{indent(term)}\n) {reach_fact(derivation)}"
    return term


def label_lean(label: str | None) -> str:
    return "none" if label is None else f"some {json_string(label)}"


def indent(text: str, pad: str = "    ") -> str:
    return "\n".join(pad + line for line in text.splitlines())


def emit_model(chart: ChartDef) -> str:
    """One machine's Lean model: the declared data plus the three invariant
    theorems and the umbrella ``generated_model_matches_the_statechart``."""
    parents = derivation_parents(chart)
    if parents is None:
        raise RefusalError(
            REFUSAL_DEAD_STATE,
            chart.name,
            "a declared state has no firing path from the initial state "
            "under the transition semantics",
        )
    states = ", ".join(f".{lean_ident(s)}" for s in state_ids(chart))
    alphabet = ", ".join(f".{lean_ident(e)}" for e in chart.alphabet)
    finals = ", ".join(f".{lean_ident(f)}" for f in chart.finals)
    cases = "\n".join(f"  exact reach_{lean_ident(s)}" for s in state_ids(chart))
    machine_ns = lean_ident(chart.name)
    return (
        MODEL_HEADER
        + f"""
namespace Formal.Machine.{machine_ns}

open Formal

inductive State where
{indented_constructors(chart.states)}

deriving instance DecidableEq, BEq, Repr for State

inductive Event where
{indented_events(chart)}

deriving instance DecidableEq, BEq, Repr for Event

def states : List State := [{states}]

def alphabet : List Event := [{alphabet}]

def initial : State := .{lean_ident(chart.initial)}

def finals : List State := [{finals}]

def transitions : List (TransitionRec State Event) :=
{emit_transitions(chart)}

def stepTable : List (State × Event × StepResult State) :=
  states.flatMap fun s => alphabet.map fun e =>
    (s, e, transitionStep transitions s e [])

/-- The coverage matrix of the declared S x Sigma grid (check.rs): every cell
is classified -- the engine's own totality statement, decided. -/
theorem coverage_matrix_is :
    coverageMatrix states alphabet transitions =
{emit_coverage_literal(chart)} := by decide

/-- The transition relation sampled on the empty payload: what the machine
does on every declared (state, event) cell when no signal field is sent. -/
theorem step_table_is : stepTable =
{emit_step_literal(chart)} := by decide

/-- List-level certificate: every declared transition targets a declared
state (the TransitionToUndeclared refusal, decided over the table; at the
type level the inductive `State` encoding makes it structural). -/
theorem targets_declared :
    transitions.all (fun tr => states.contains tr.dst) = true := by decide

/-! ## Reachability invariant + no dead state -/

{emit_reachability(chart, parents)}

theorem no_dead_state (s : State) : Reachable transitions initial s := by
  cases s
{cases}

/-- Reachability invariant: the reachable set is closed under firing -- every
state a firing step lands in from a reachable state is itself reachable. -/
theorem reachable_closed {{s t : State}} {{e : Event}} {{p : Payload}}
    {{label : Option String}}
    (hs : Reachable transitions initial s)
    (hstep : transitionStep transitions s e p = StepResult.fired t label) :
    Reachable transitions initial t :=
  Reachable.step hs hstep

/-! ## Total transitions -/

/-- Total transitions: every (state, event, payload) triple is decided --
a candidate edge fires, or the call is a well-defined no-op (transition.rs
never errors on the declared grid). -/
theorem total_transition (s : State) (e : Event) (p : Payload) :
    (∃ t label, transitionStep transitions s e p = StepResult.fired t label) ∨
      ∃ r, transitionStep transitions s e p = StepResult.noOp r :=
  transition_decided transitions s e p

/-! ## The umbrella theorem of the row -/

/-- `{FORMAL_NAME}` ({ROW_ID}): the generated model IS the declared
statechart -- the three invariants are proved for the declared table, and
every transition targets a declared state. -/
theorem generated_model_matches_the_statechart :
    (∀ (s : State), Reachable transitions initial s) ∧
      (∀ (s : State) (e : Event) (p : Payload),
        (∃ t label, transitionStep transitions s e p = StepResult.fired t label) ∨
          ∃ r, transitionStep transitions s e p = StepResult.noOp r) ∧
      transitions.all (fun tr => states.contains tr.dst) = true :=
  ⟨no_dead_state, total_transition, targets_declared⟩

end Formal.Machine.{machine_ns}
"""
    )


MODEL_HEADER = """import models.Shared

/-!
 GENERATED FILE - DO NOT EDIT.

 One Lean model per explicit state machine declared through
 medulla-statechart (MEDULLA-FORMAL-VERIFICATION-R001.8). Emitted by
 `scripts/export_statecharts.py`; the drift gate (`--check`) regenerates
 from the current Rust and compares content hashes against
 `formal/models/manifest.json`.

 Every machine lives in its own namespace (`Formal.Machine.<machine>`):
 the derived `DecidableEq`/`BEq`/`Repr` instances of the machine's
 `State`/`Event` would otherwise collide across modules (the auto-generated
 instance names are global), and the root module imports every machine.
-/
"""


def indented_constructors(states: Sequence[StateVal]) -> str:
    if not states:
        raise ExportError("a validated chart always has at least one state")
    return "\n".join(f"  | {lean_ident(state.id)}" for state in states)


def indented_events(chart: ChartDef) -> str:
    if not chart.alphabet:
        return "  -- the declared alphabet is empty: no event exists"
    return "\n".join(f"  | {lean_ident(e)}" for e in chart.alphabet)


# ---------------------------------------------------------------------------
# Manifest + drift gate + CLI.
# ---------------------------------------------------------------------------


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def machine_entry(
    chart: ChartDef, source: MachineSource, model_text: str, root: Path
) -> dict[str, Any]:
    model_bytes = model_text.encode()
    warnings = check_machine(chart)[1]
    return {
        "name": chart.name,
        "module": f"models.{chart.name}",
        "file": f"formal/models/{chart.name}.lean",
        "chart_fn": source.name,
        "source": rel(source.path, root),
        "source_sha256": sha256_bytes(source.path.read_bytes()),
        "model_sha256": sha256_bytes(model_bytes),
        "chart_name": chart.name,
        "initial": chart.initial,
        "finals": list(chart.finals),
        "counts": {
            "states": len(chart.states),
            "events": len(chart.alphabet),
            "transitions": len(chart.transitions),
            "finals": len(chart.finals),
        },
        "warnings": warnings,
        "relation": relation_table(chart),
    }


@dataclass(frozen=True)
class Refusal:
    machine: str
    code: str
    detail: str


@dataclass
class BuildResult:
    models: dict[str, str]
    entries: list[dict[str, Any]]
    root_module: str
    refusals: list[Refusal]
    skipped: list[Path] = field(default_factory=list)


def toolchain(root: Path) -> str:
    return (root / "formal" / "lean-toolchain").read_text().strip()


def build(root: Path) -> BuildResult:
    """The full pipeline: discover, evaluate, gate, emit. Refusals are
    collected; a non-empty refusal list fails the run (nothing is written)."""
    gen = Generator(root)
    gen.scan()
    machines = discover(gen)
    if not machines:
        raise ExportError(
            "empty machine universe: no StatechartDef-returning declarations "
            "found under crates/*/src"
        )
    result = BuildResult(models={}, entries=[], root_module="", refusals=[])
    for machine in machines:
        try:
            chart = evaluate_machine(gen, machine)
            errors, _ = check_machine(chart)
            refusal = refusal_for(errors)
            if refusal is not None:
                detail = "; ".join(f"{e.kind}:{e.detail}" for e in errors)
                result.refusals.append(Refusal(machine.name, refusal, detail))
                continue
            model_text = emit_model(chart)
            result.models[chart.name] = model_text
            result.entries.append(machine_entry(chart, machine, model_text, root))
        except (ExportError, RefusalError) as error:
            code = error.code if isinstance(error, RefusalError) else "GENERATOR_ERROR"
            result.refusals.append(Refusal(machine.name, code, str(error)))
    result.entries.sort(key=lambda entry: str(entry["name"]))
    result.skipped = gen.skipped_unparseable
    ordered_names = sorted(result.models)
    imports = "\n".join(f"import models.{name}" for name in ordered_names)
    result.root_module = (
        ROOT_MODULE_HEADER
        + "\nimport models.Shared\n"
        + (imports + "\n" if imports else "")
    )
    return result


ROOT_MODULE_HEADER = (
    "/-\n"
    " GENERATED FILE - DO NOT EDIT.\n"
    "\n"
    " Root module of the emitted statechart models\n"
    " (MEDULLA-FORMAL-VERIFICATION-R001.8). It imports every machine module so\n"
    " `lake build` checks all of them; the machine modules under `models/` are\n"
    " emitted by `scripts/export_statecharts.py` and pinned by content hash in\n"
    " `formal/models/manifest.json`.\n"
    "-/\n"
)


def manifest_text(result: BuildResult, root: Path) -> str:
    manifest: dict[str, Any] = {
        "row": ROW_ID,
        "formal": FORMAL_NAME,
        "toolchain": toolchain(root),
        "generator_sha256": sha256_bytes(Path(__file__).read_bytes()),
        "machines": result.entries,
    }
    return json.dumps(manifest, indent=2, ensure_ascii=False) + "\n"


def outputs(result: BuildResult, root: Path) -> dict[Path, bytes]:
    models_dir = root / "formal" / "models"
    files = {
        models_dir / f"{name}.lean": text.encode()
        for name, text in sorted(result.models.items())
    }
    files[root / "formal" / "models.lean"] = result.root_module.encode()
    files[models_dir / "manifest.json"] = manifest_text(result, root).encode()
    return files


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


def disclose_skipped(skipped: Sequence[Path], root: Path) -> None:
    if not skipped:
        return
    print(
        f"WARNING: {len(skipped)} file(s) tree-sitter cannot parse "
        "(none mentions StatechartDef, so none can declare a chart) were "
        "skipped:",
        file=sys.stderr,
    )
    for path in skipped:
        print(f"  skipped {rel(path, root)}", file=sys.stderr)


def main(argv: Sequence[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--check",
        action="store_true",
        help="drift gate: regenerate and compare, never write",
    )
    parser.add_argument(
        "--discover",
        action="store_true",
        help="print the discovered machine universe as JSON",
    )
    parser.add_argument(
        "--root", default=str(ROOT), help="repository root (default: this repo)"
    )
    args = parser.parse_args(argv)
    root = Path(args.root).resolve()
    try:
        if args.discover:
            gen = Generator(root)
            gen.scan()
            disclose_skipped(gen.skipped_unparseable, root)
            machines = discover(gen)
            print(
                json.dumps(
                    [
                        {"name": m.name, "source": rel(m.path, root), "kind": m.kind}
                        for m in machines
                    ],
                    indent=2,
                )
            )
            return 0
        result = build(root)
        disclose_skipped(result.skipped, root)
        if result.refusals:
            for refusal in result.refusals:
                print(
                    f"REFUSED {refusal.machine}: {refusal.code}: {refusal.detail}",
                    file=sys.stderr,
                )
            return 1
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
    except ExportError as error:
        print(f"ERROR: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
