# spec: MEDULLA-FEDERATED-QUERY-R757.5
"""Bound tests for the fixpoint-termination model
(MEDULLA-FEDERATED-QUERY-R757.5).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted non-terminating program is rejected with
FORMAL_CHECK_FAILED."

What is bound here:

* the model file declares the row's theorem
  (`fixpoint_run_is_bounded_and_honest`) and the termination/budget
  theorems it rests on;
* the pinned toolchain and fresh model artifacts — the check runs against
  the CURRENT model content;
* the fixpoint computation terminates on every committed fixture: the
  reference semantics saturates each program within the declared round
  cap, and the model evaluator's run reports `complete` (a complete
  report is a genuine fixpoint — the model's own honesty theorem);
* refusal: a planted non-terminating program — a value generator whose
  derived atoms never stop growing — is rejected with
  FORMAL_CHECK_FAILED (it never reaches a fixpoint; the reference
  checker refuses rather than pretending saturation).
"""

from __future__ import annotations

from fractions import Fraction

import pytest
import reasoning_oracle as ro

pytestmark = [
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R757.5"),
    pytest.mark.no_engine,
]


@pytest.fixture(scope="module")
def model_answers() -> dict:
    if not ro.lean_toolchain_available():
        pytest.skip("pinned Lean toolchain unavailable (lake/ELAN_HOME)")
    answers = ro.run_lean_oracle(build_if_missing=True)
    stale = ro.model_oleans_fresh()
    assert not stale, f"stale model artifacts: {stale}"
    return answers


def test_toolchain_is_pinned() -> None:
    assert ro.toolchain_pinned(), "formal/lean-toolchain is not the pinned toolchain"


def test_model_declares_the_termination_theorems() -> None:
    missing = ro.theorems_missing(
        "models/reasoning_fixpoint.lean",
        "fixpoint_run_is_bounded_and_honest",
        "runGo_terminates",
        "runBounded_complete_is_fixpoint",
        "runBounded_incomplete_hits_bound",
    )
    assert not missing, f"fixpoint model is missing theorems: {missing}"


def test_fixpoint_computation_terminates(model_answers: dict) -> None:
    """The contract test: on every committed fixture the fixpoint
    computation terminates — the reference saturates within the declared
    round cap and the model evaluator's run completes (and its answers are
    the least fixpoint)."""
    fixtures = ro.load_fixtures()
    canonical = ro._canonical_answers(model_answers)
    for fx in fixtures:
        reference = ro.reference_atoms(fx)  # refuses non-terminating programs
        assert canonical[fx.name]["complete"], fx.name
        fact_keys = {(pred, args) for pred, args, _conf in canonical[fx.name]["facts"]}
        assert fact_keys == reference, fx.name


def _planted_divergent_fixture() -> ro.Fixture:
    """A planted non-terminating program: every generated atom spawns the
    next value (`gen(a0) -> gen(a0"1") -> gen(a0"11") -> …`). The producer
    builtin sits in the BODY (the engine's SWRL convention: the first
    argument is the result) and its output variable counts toward head-var
    range safety, so the rule is range-restricted and the engine accepts
    it — it simply never reaches a fixpoint (the step budget stops it with
    `complete = false`). `stringConcat` rather than `add`: the generator's
    universe is IRIs, and `add` would need numeric arguments (and never
    fire), while string concatenation is total and injective — exactly one
    new atom per round, forever."""
    return ro.Fixture(
        "planted_divergent",
        ro.DEFAULT_RULE_MAX_STEPS,
        (ro.Fact("<http://ex.org/prop/gen>", (ro._INDS[0],), Fraction(1)),),
        ("g: gen(?x),swrlb:stringConcat(?y,?x,1) -> gen(?y) @ 1",),
        None,
    )


def test_planted_nonterminating_program_is_refused() -> None:
    """The contract refusal: a planted non-terminating program is rejected
    with FORMAL_CHECK_FAILED — the reference checker refuses to declare a
    saturation that never happens."""
    planted = _planted_divergent_fixture()
    # The program itself is legal (range-restricted, in-language): the
    # refusal is about termination, not grammar.
    ro.parse_rule("g: gen(?x),swrlb:stringConcat(?y,?x,1) -> gen(?y) @ 1")
    with pytest.raises(ro.FormalCheckFailed) as excinfo:
        ro.reference_atoms(planted, round_cap=64)
    assert ro.FORMAL_CHECK_FAILED == ro.FormalCheckFailed.code
    assert "fixpoint" in str(excinfo.value)


def test_planted_divergence_is_not_silently_truncated() -> None:
    """The refusal is honest: the planted program really grows (the atom
    count strictly increases round over round), so the refusal is not a
    cap artifact — a convergent program under the same cap saturates."""
    planted = _planted_divergent_fixture()
    prules = ro.fixture_program(planted)
    keys = {(f.pred, f.args) for f in planted.facts}
    previous = len(keys)
    for _round in range(8):
        derived: set[ro.Key] = set()
        for rule in prules:
            for solution in ro._solutions(rule.body, sorted(keys), {}):
                for hpred, hterms in rule.head:
                    inst = ro._instantiate_head(hterms, solution)
                    if inst is not None:
                        derived.add((hpred, tuple(inst)))
        keys |= derived
        assert len(keys) > previous, "the planted program stopped growing"
        previous = len(keys)
