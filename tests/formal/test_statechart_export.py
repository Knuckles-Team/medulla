# spec: MEDULLA-FORMAL-VERIFICATION-R001.8
"""Bound tests for the statechart->Lean generator (MEDULLA-FORMAL-VERIFICATION-R001.8).

The row's test-spec contract, verbatim: "every declared machine exports, the
three invariants check, and the exported relation equals the statechart
function on sampled (state, event) pairs; a planted untotal machine is
refused with `FORMAL_MACHINE_UNTOTAL`."

What is bound here:

* the discovered universe (every ``StatechartDef``-returning declaration in
  the crate sources, found by static Rust parse -- no cargo) equals the
  committed manifest and the pinned shape table;
* every exported model carries the three invariant theorems and the row's
  umbrella theorem;
* the committed relation equals the generator's transition mirror of the
  freshly evaluated chart on every sampled (state, event) pair, plus
  hand-checked cells from the declared Rust;
* the drift gate: regenerating from the current Rust reproduces the
  committed models byte-identically, and tampering is detected;
* refusal behaviour: a planted untotal machine, a planted dead state and a
  planted context-reading guard are refused with their row codes; an empty
  machine universe fails.

The Rust-side binding tests (real `transition.rs` output against these
tables) live in `crates/medulla-store/tests/formal_model_binding.rs` and
`crates/medulla-h-jobs/tests/formal_model_binding.rs`; they need cargo and
are run on R710 (listed in the lane REPORT).
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import export_statecharts as ex
import pytest

ROOT = Path(__file__).resolve().parents[2]
MANIFEST_PATH = ROOT / "formal" / "models" / "manifest.json"

# The declared universe: the eleven StatechartDef-returning declarations in
# non-test Rust code (INSTANCE_MACHINE and the MachineDef family are a
# different engine family and are disclosed in the lane REPORT).
EXPECTED_MACHINES = frozenset(
    {
        "agent_instance",
        "agent_lifecycle",
        "belief_ledger",
        "claim",
        "feature_ledger",
        "friction",
        "knowledge_flag",
        "loop",
        "loop_record",
        "research_artifact",
        "spec_proposal",
    }
)

# (states, events, transitions, finals) -- read off the declared Rust.
SHAPE_PINS: dict[str, tuple[int, int, int, int]] = {
    "agent_instance": (4, 3, 4, 1),
    "agent_lifecycle": (3, 3, 4, 1),
    "belief_ledger": (1, 2, 2, 0),
    "claim": (5, 2, 14, 1),
    "feature_ledger": (1, 1, 1, 0),
    "friction": (10, 9, 13, 2),
    "knowledge_flag": (3, 4, 4, 0),
    "loop": (16, 6, 76, 10),
    "loop_record": (1, 1, 1, 0),
    "research_artifact": (1, 0, 0, 0),
    "spec_proposal": (6, 5, 5, 2),
}

INVARIANT_THEOREMS = (
    "no_dead_state",
    "reachable_closed",
    "total_transition",
    "targets_declared",
    "coverage_matrix_is",
    "step_table_is",
    "generated_model_matches_the_statechart",
)

TOOLCHAIN_PIN = "leanprover/lean4:v4.37.0-rc2"

pytestmark = [
    pytest.mark.spec("MEDULLA-FORMAL-VERIFICATION-R001.8"),
    pytest.mark.no_engine,
]


def read_manifest() -> dict[str, Any]:
    return json.loads(MANIFEST_PATH.read_text())


@pytest.fixture(scope="session")
def charts() -> dict[str, ex.ChartDef]:
    """Statically evaluate every declared machine once per session. The
    manifest keys machines by the chart name declared in the Rust (the
    `StatechartDef`'s `name` field), not by the fn name."""
    gen = ex.Generator(ROOT)
    gen.scan()
    evaluated: dict[str, ex.ChartDef] = {}
    for machine in ex.discover(gen):
        chart = ex.evaluate_machine(gen, machine)
        evaluated[chart.name] = chart
    return evaluated


def test_discovery_finds_every_declared_machine(charts: dict[str, ex.ChartDef]) -> None:
    assert set(charts) == EXPECTED_MACHINES


def test_committed_manifest_covers_the_discovered_universe(
    charts: dict[str, ex.ChartDef],
) -> None:
    manifest = read_manifest()
    assert manifest["row"] == "MEDULLA-FORMAL-VERIFICATION-R001.8"
    assert manifest["formal"] == "fv/generated_model_matches_the_statechart"
    assert manifest["toolchain"] == TOOLCHAIN_PIN
    assert {entry["name"] for entry in manifest["machines"]} == set(charts)


def test_manifest_sources_declare_the_chart_functions() -> None:
    for entry in read_manifest()["machines"]:
        source = ROOT / entry["source"]
        assert source.is_file(), entry["source"]
        assert entry["chart_fn"] in source.read_text()


def test_exported_models_carry_the_three_invariants(
    charts: dict[str, ex.ChartDef],
) -> None:
    for name, chart in charts.items():
        text = ex.emit_model(chart)
        assert "GENERATED FILE - DO NOT EDIT" in text, name
        assert f"namespace Formal.Machine.{ex.lean_ident(name)}" in text, name
        for theorem in INVARIANT_THEOREMS:
            assert f"theorem {theorem}" in text, f"{name}: {theorem}"


def test_relation_equals_the_statechart_function_on_every_cell(
    charts: dict[str, ex.ChartDef],
) -> None:
    """The committed relation is the transition mirror of the freshly
    evaluated chart on every sampled (state, event) pair."""
    committed = {entry["name"]: entry for entry in read_manifest()["machines"]}
    for name, chart in charts.items():
        assert committed[name]["relation"] == ex.relation_table(chart), name


def test_sampled_pairs_match_the_declared_edges(charts: dict[str, ex.ChartDef]) -> None:
    # loop.rs: submitted --claim--> running is unconditional.
    assert ex.step(charts["loop"].transitions, "submitted", "claim", ()) == (
        "fired",
        "running",
        None,
    )
    # friction.rs: reported --Triage--> triaged is unconditional.
    assert ex.step(charts["friction"].transitions, "reported", "Triage", ()) == (
        "fired",
        "triaged",
        None,
    )
    # claim_statechart.rs: the advance edge needs BOTH payload fields; with
    # them it fires to supported, without them no candidate is enabled.
    claim = charts["claim"].transitions
    enabling: ex.Payload = (
        ("to", ex.JsonVal("string", "supported")),
        ("guard_met", ex.JsonVal("bool", True)),
    )
    assert ex.step(claim, "proposed", "advance", enabling) == (
        "fired",
        "supported",
        None,
    )
    assert ex.step(claim, "proposed", "advance", ()) == (
        "noop",
        "allGuardsFalse",
        None,
    )
    # research_artifact is degenerate on purpose: one state, empty alphabet,
    # zero transitions -- every cell of the empty grid is trivially decided.
    assert ex.relation_table(charts["research_artifact"]) == []


def test_committed_models_reproduce_byte_identically() -> None:
    """The drift gate: regenerating from the current Rust reproduces the
    committed models and manifest by content hash."""
    assert ex.main(["--check"]) == 0


def test_declared_shapes_are_pinned() -> None:
    counts = {entry["name"]: entry["counts"] for entry in read_manifest()["machines"]}
    assert set(counts) == EXPECTED_MACHINES
    for name, expected in SHAPE_PINS.items():
        got = counts[name]
        actual = (
            got["states"],
            got["events"],
            got["transitions"],
            got["finals"],
        )
        assert actual == expected, name


PLANTED_VALID = """
pub fn planted_statechart_def() -> StatechartDef {
    StatechartDef {
        name: "planted".to_string(),
        schema_version: 1,
        states: vec![State::new("a"), State::new("b")],
        alphabet: vec!["go".to_string()],
        transitions: vec![
            Transition::new("a", "go", "b").with_guard(Guard::Always)
        ],
        initial: "a".to_string(),
        finals: Vec::new(),
        meta: Default::default(),
    }
}
"""

PLANTED_UNTOTAL = PLANTED_VALID.replace(
    'Transition::new("a", "go", "b")', 'Transition::new("a", "go", "ghost")'
)

PLANTED_DEAD_STATE = PLANTED_VALID.replace(
    'Transition::new("a", "go", "b").with_guard(Guard::Always)',
    'Transition::new("a", "go", "a").with_guard(Guard::Always)',
)

PLANTED_CONTEXT_GUARD = PLANTED_VALID.replace(
    "Guard::Always",
    'Guard::Exists { key: "ctx".to_string() }',
)


def planted_root(tmp_path: Path, chart: str) -> Path:
    root = tmp_path / "repo"
    src = root / "crates" / "planted" / "src"
    src.mkdir(parents=True)
    (src / "lib.rs").write_text(chart)
    formal = root / "formal"
    formal.mkdir()
    (formal / "lean-toolchain").write_text(TOOLCHAIN_PIN + "\n")
    return root


def refusals_of(result: ex.BuildResult) -> dict[str, str]:
    return {refusal.machine: refusal.code for refusal in result.refusals}


def test_planted_untotal_machine_is_refused(tmp_path: Path) -> None:
    result = ex.build(planted_root(tmp_path, PLANTED_UNTOTAL))
    codes = refusals_of(result)
    assert codes.get("planted_statechart_def") == ex.REFUSAL_UNTOTAL
    assert "planted" not in result.models


def test_planted_dead_state_machine_is_refused(tmp_path: Path) -> None:
    result = ex.build(planted_root(tmp_path, PLANTED_DEAD_STATE))
    assert refusals_of(result).get("planted_statechart_def") == (ex.REFUSAL_DEAD_STATE)


def test_planted_context_guard_machine_is_refused(tmp_path: Path) -> None:
    result = ex.build(planted_root(tmp_path, PLANTED_CONTEXT_GUARD))
    assert refusals_of(result).get("planted_statechart_def") == (ex.REFUSAL_GUARD)


def test_valid_planted_machine_exports(tmp_path: Path) -> None:
    result = ex.build(planted_root(tmp_path, PLANTED_VALID))
    assert result.refusals == []
    assert set(result.models) == {"planted"}


def test_empty_machine_universe_fails(tmp_path: Path) -> None:
    root = tmp_path / "empty"
    src = root / "crates" / "nothing" / "src"
    src.mkdir(parents=True)
    (src / "lib.rs").write_text("pub fn nothing() {}\n")
    with pytest.raises(ex.ExportError):
        ex.build(root)


def test_drift_gate_detects_tampering_and_deletion(tmp_path: Path) -> None:
    root = planted_root(tmp_path, PLANTED_VALID)
    result = ex.build(root)
    assert result.refusals == []
    files = ex.outputs(result, root)
    ex.write_outputs(files)
    assert ex.check_drift(files, root) == []
    model = root / "formal" / "models" / "planted.lean"
    model.write_bytes(model.read_bytes() + b"\n-- tampered\n")
    drifted = ex.check_drift(files, root)
    assert any("content drift" in line for line in drifted), drifted
    model.unlink()
    assert any("missing" in line for line in ex.check_drift(files, root))
