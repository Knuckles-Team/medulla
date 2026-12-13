# spec: MEDULLA-IDENTITY-R764.3
"""Bound tests for the dispatch-chokepoint model (MEDULLA-IDENTITY-R764.3).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted bypass registration is rejected with
`FORMAL_CHECK_FAILED`."

What is bound here:

* the model file carries the chokepoint theorem and its uniqueness
  lemmas, and the manifest's content hash pins the file as it stands
  (MEDULLA-FORMAL-VERIFICATION-R001.3);
* the committed dispatch facts recompute deterministically from the
  generator's static extraction of the router source: every chain link has
  one definition and one call site, the inner dispatch has exactly one
  caller (the chokepoint entry), the one registry holds every plane
  registration, and no registration exists outside it;
* every `allows_method` call site anywhere in the tree sits inside the
  chokepoint — the one decision is the factored typed gate
  `gate_served_method` that every serving surface outside dispatch asks —
  and the manifest carries no allowlist;
* the one served-method admission chain (`admit_served_method`, the
  server-auth access module) is defined exactly once, every typed
  method-gate decision call site sits inside the chain, the
  `ServedMethodAdmission` token is minted only by the chain, and every
  serving surface admits through the chain;
* the drift gate: regenerating from the current Rust reproduces the
  committed models byte-identically, and tampering is detected;
* refusal behaviour: a planted bypass registration, a planted
  method-gate call site outside the chokepoint (inside or outside the
  dispatch universe), and an empty audit are refused with
  `FORMAL_CHECK_FAILED`.

The Rust-side binding tests (real router source re-checked against these
facts) live in `crates/medulla-server-router/tests/formal_dispatch_binding.rs`;
they need cargo and are run wherever cargo is available.
"""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
from typing import Any

import export_identity_models as ex
import pytest

ROOT = Path(__file__).resolve().parents[2]
MANIFEST_PATH = ROOT / "formal" / "identity-manifest.json"
MODEL_PATH = ROOT / "formal" / "models" / "identity_dispatch.lean"

TOOLCHAIN_PIN = "leanprover/lean4:v4.37.0-rc2"

pytestmark = [
    pytest.mark.spec("MEDULLA-IDENTITY-R764.3"),
    pytest.mark.no_engine,
]


def read_manifest() -> dict[str, Any]:
    return json.loads(MANIFEST_PATH.read_text())


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


@pytest.fixture(scope="session")
def built() -> ex.BuildResult:
    """Statically evaluate the universe once per session."""
    return ex.build(ROOT)


def test_no_method_bypasses_the_filter(built: ex.BuildResult) -> None:
    """The required bound test: the theorem is checked against the current
    model content, and a planted bypass registration is refused."""
    text = MODEL_PATH.read_text()
    assert "theorem eid_single_dispatch_chokepoint" in text
    assert "theorem policy_filter_runs_exactly_once" in text
    assert "theorem no_second_dispatch_path" in text
    assert "theorem unregistered_entity_has_no_route" in text

    manifest = read_manifest()
    assert manifest["row"] == "MEDULLA-IDENTITY-R764"
    assert (
        manifest["formal"]["eid/single_dispatch_chokepoint"]
        == "Formal.Dispatch.eid_single_dispatch_chokepoint"
    )
    assert manifest["toolchain"] == TOOLCHAIN_PIN
    assert manifest["models"]["formal/models/identity_dispatch.lean"] == (
        sha256_file(MODEL_PATH)
    )

    # The committed facts: the gate and serve paths are linear, the inner
    # dispatch has exactly one caller, and the registry is closed.
    facts = manifest["dispatch_facts"]
    assert facts["gateLinks"] == [
        {"fn": link.fn, "defs": link.defs, "calls": link.calls}
        for link in built.dispatch.gate_links
    ]
    assert facts["serveLinks"] == [
        {"fn": link.fn, "defs": link.defs, "calls": link.calls}
        for link in built.dispatch.serve_links
    ]
    assert facts["entryCallers"] == ["dispatch_with_context"]
    assert facts["registrations"] == built.dispatch.registrations
    assert facts["registrationsOutsideRegistry"] == []
    assert facts["registrations"], "the registry must not be empty"

    # Every method-gate call site anywhere in the tree sits inside the
    # chokepoint; the one decision is the factored typed gate.
    assert built.dispatch.method_gate_sites, "the audit must not be empty"
    for site in built.dispatch.method_gate_sites:
        assert site.inside_chokepoint, site

    # A planted bypass registration is refused.
    planted = ex.DispatchFactsData(
        gate_links=built.dispatch.gate_links,
        serve_links=built.dispatch.serve_links,
        entry_callers=built.dispatch.entry_callers,
        registrations=["service_control"],
        registrations_outside=["bypass_plane"],
        method_gate_sites=[],
        cfg_gated_planes=[],
        served_admission=built.dispatch.served_admission,
    )
    with pytest.raises(ex.RefusalError) as refusal:
        ex._validate_dispatch(planted)
    assert refusal.value.code == ex.REFUSAL
    assert "bypass_plane" in str(refusal.value)

    # A planted method-gate call site outside the chokepoint is refused —
    # the refusal is tree-wide, inside or outside the dispatch universe.
    for universe in (True, False):
        planted_site = ex.MethodGateSite(
            path="crates/planted/src/lib.rs",
            caller="planted_handler",
            in_dispatch_universe=universe,
            inside_chokepoint=False,
        )
        planted_facts = ex.DispatchFactsData(
            gate_links=built.dispatch.gate_links,
            serve_links=built.dispatch.serve_links,
            entry_callers=built.dispatch.entry_callers,
            registrations=["service_control"],
            registrations_outside=[],
            method_gate_sites=[planted_site],
            cfg_gated_planes=[],
            served_admission=built.dispatch.served_admission,
        )
        with pytest.raises(ex.RefusalError) as refusal:
            ex._validate_dispatch(planted_facts)
        assert refusal.value.code == ex.REFUSAL
        assert "planted_handler" in str(refusal.value)

    # An empty audit is refused too: the gate must not go quietly blind.
    empty_facts = ex.DispatchFactsData(
        gate_links=built.dispatch.gate_links,
        serve_links=built.dispatch.serve_links,
        entry_callers=built.dispatch.entry_callers,
        registrations=["service_control"],
        registrations_outside=[],
        method_gate_sites=[],
        cfg_gated_planes=[],
        served_admission=built.dispatch.served_admission,
    )
    with pytest.raises(ex.RefusalError) as refusal:
        ex._validate_dispatch(empty_facts)
    assert refusal.value.code == ex.REFUSAL

    # A surface that decides the method gate itself is refused: every typed
    # gate call site must sit inside the one admission chain.
    surface_decision = ex.ServedAdmissionFacts(
        fn=ex.SERVED_ADMISSION_FN,
        defs=1,
        decision_callers=["some_surface_handler"],
        decision_audit=[
            ex.MethodGateSite(
                path="crates/planted/src/lib.rs",
                caller="some_surface_handler",
                in_dispatch_universe=False,
                inside_chokepoint=False,
            )
        ],
        token_mint_sites=1,
        surface_callers=["some_surface_handler"],
    )
    surface_facts = ex.DispatchFactsData(
        gate_links=built.dispatch.gate_links,
        serve_links=built.dispatch.serve_links,
        entry_callers=built.dispatch.entry_callers,
        registrations=["service_control"],
        registrations_outside=[],
        method_gate_sites=built.dispatch.method_gate_sites,
        cfg_gated_planes=[],
        served_admission=surface_decision,
    )
    with pytest.raises(ex.RefusalError) as refusal:
        ex._validate_dispatch(surface_facts)
    assert refusal.value.code == ex.REFUSAL
    assert "some_surface_handler" in str(refusal.value)

    # A token minted outside the chain is refused: the chain mints it and
    # nothing else does.
    minted_facts = ex.DispatchFactsData(
        gate_links=built.dispatch.gate_links,
        serve_links=built.dispatch.serve_links,
        entry_callers=built.dispatch.entry_callers,
        registrations=["service_control"],
        registrations_outside=[],
        method_gate_sites=built.dispatch.method_gate_sites,
        cfg_gated_planes=[],
        served_admission=ex.ServedAdmissionFacts(
            fn=ex.SERVED_ADMISSION_FN,
            defs=1,
            decision_callers=built.dispatch.served_admission.decision_callers,
            decision_audit=built.dispatch.served_admission.decision_audit,
            token_mint_sites=2,
            surface_callers=built.dispatch.served_admission.surface_callers,
        ),
    )
    with pytest.raises(ex.RefusalError) as refusal:
        ex._validate_dispatch(minted_facts)
    assert refusal.value.code == ex.REFUSAL
    assert ex.ADMISSION_TOKEN in str(refusal.value)


def test_dispatch_facts_recompute_deterministically(built: ex.BuildResult) -> None:
    manifest = read_manifest()
    assert manifest["dispatch_facts"] == {
        "gateLinks": [
            {"fn": link.fn, "defs": link.defs, "calls": link.calls}
            for link in built.dispatch.gate_links
        ],
        "serveLinks": [
            {"fn": link.fn, "defs": link.defs, "calls": link.calls}
            for link in built.dispatch.serve_links
        ],
        "entryCallers": built.dispatch.entry_callers,
        "registrations": built.dispatch.registrations,
        "registrationsOutsideRegistry": built.dispatch.registrations_outside,
        "servedAdmission": {
            "fn": built.dispatch.served_admission.fn,
            "defs": built.dispatch.served_admission.defs,
            "decisionCallers": built.dispatch.served_admission.decision_callers,
            "decisionAudit": [
                {
                    "path": site.path,
                    "caller": site.caller,
                    "in_dispatch_universe": site.in_dispatch_universe,
                    "inside_chokepoint": site.inside_chokepoint,
                }
                for site in built.dispatch.served_admission.decision_audit
            ],
            "tokenMintSites": built.dispatch.served_admission.token_mint_sites,
            "surfaceCallers": built.dispatch.served_admission.surface_callers,
        },
    }
    assert manifest["planes"] == {
        "registered": built.dispatch.registrations,
        "cfg_gated": built.dispatch.cfg_gated_planes,
    }
    assert manifest["method_gate_audit"] == [
        {
            "path": site.path,
            "caller": site.caller,
            "in_dispatch_universe": site.in_dispatch_universe,
            "inside_chokepoint": site.inside_chokepoint,
        }
        for site in built.dispatch.method_gate_sites
    ]


def test_no_allowlist_exists_and_every_site_is_inside(
    built: ex.BuildResult,
) -> None:
    """The audit's totality: the manifest carries no allowlist, and every
    `allows_method` call site anywhere in the tree sits inside the
    chokepoint — the one decision is the factored typed gate
    `gate_served_method`, which every serving surface outside dispatch
    asks."""
    manifest = read_manifest()
    assert "parallel_surfaces" not in manifest
    sites = built.dispatch.method_gate_sites
    assert sites, "the audit must not be empty"
    for site in sites:
        assert site.inside_chokepoint, site
    decision = [site for site in sites if site.caller == ex.DECISION_FN]
    assert decision, "the factored typed gate is not audited"
    assert all(site.inside_chokepoint for site in decision)


def test_hand_checked_chain_facts() -> None:
    """Facts hand-checked against the router source: the gate path is
    `dispatch_inner -> dispatch_preamble_checks ->
    check_scope_and_admin_authority -> ledger_allows`, the serve path is
    `dispatch_admitted_request -> dispatch_request_method ->
    dispatch_request_method_inner -> method_handler_registry`, the registry
    holds the plane handlers, and the one served-method admission chain is
    defined once with the typed gate's every call site inside it (the
    surfaces admit through `admit_served_method` and the chain is the one
    minter of the admission token)."""
    facts = ex.extract_dispatch(ROOT)
    assert [link.fn for link in facts.gate_links] == [
        "dispatch_inner",
        "dispatch_preamble_checks",
        "check_scope_and_admin_authority",
        "ledger_allows",
    ]
    assert [link.fn for link in facts.serve_links] == [
        "dispatch_admitted_request",
        "dispatch_request_method",
        "dispatch_request_method_inner",
        "method_handler_registry",
    ]
    for link in [*facts.gate_links, *facts.serve_links]:
        assert (link.defs, link.calls) == (1, 1), link.fn
    assert facts.entry_callers == ["dispatch_with_context"]
    assert "service_control" in facts.registrations
    assert "graph_lifecycle" in facts.registrations
    assert facts.registrations_outside == []

    served = facts.served_admission
    assert served.fn == "admit_served_method"
    assert served.defs == 1
    assert served.decision_callers == ["admit_served_method"]
    assert served.token_mint_sites == 1
    assert all(site.inside_chokepoint for site in served.decision_audit)
    # Every serving surface admits through the chain: the Bolt session probe
    # and statement gate, the SQL carrier's signed-request gate, the GraphQL
    # subscription connection, the HTTP ingest status read and prepare write,
    # the jobs delegation seam and the pending-call lease seam.
    assert served.surface_callers == [
        "authenticate_request",
        "authenticate_session",
        "authorize_cypher",
        "authorize_ingestion",
        "handle_conn",
        "require_pending_work_authority",
        "status",
        "validate_request_binding",
    ]
    assert served.decision_audit[0].path == (
        "crates/medulla-server-auth/src/access/served_admission.rs"
    )


def test_committed_models_reproduce_byte_identically() -> None:
    """The drift gate: regenerating from the current Rust reproduces the
    committed models and manifest by content hash."""
    assert ex.main(["--check"]) == 0
