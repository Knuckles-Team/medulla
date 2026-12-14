# spec: MEDULLA-FEDERATED-QUERY-R757.7
"""Bound tests for the reasoning-equivalence model
(MEDULLA-FEDERATED-QUERY-R757.7).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted divergent answer is rejected with
FORMAL_CHECK_FAILED."

What is bound here:

* the model file declares the row's theorem
  (`reasoning_matches_reference_semantics`);
* the pinned toolchain and fresh model artifacts — the check runs against
  the CURRENT model content;
* the model evaluator — the same bounded fixpoint the interactive
  reasoning path runs through (the `RunRules` op is a thin pass-through
  to the engine core the oracle binds) — returns answers equivalent to
  the reference semantics on every committed fixture: the answer set
  equals the least fixpoint, with the engine's exact step accounting and
  completeness report;
* the check is deterministic: two model runs agree answer-for-answer;
* refusal: a planted divergent answer — a claimed answer set that differs
  from the reference semantics, in either direction — is rejected with
  FORMAL_CHECK_FAILED.
"""

from __future__ import annotations

import pytest
import reasoning_oracle as ro

pytestmark = [
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R757.7"),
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


def test_model_declares_the_equivalence_theorem() -> None:
    missing = ro.theorems_missing(
        "models/reasoning_equivalence.lean",
        "reasoning_matches_reference_semantics",
    )
    assert not missing, f"equivalence model is missing the theorem: {missing}"


def test_answers_match_the_reference_semantics(model_answers: dict) -> None:
    """The contract test: the interactive reasoning path's answers equal
    the reference semantics on every committed fixture — the model
    evaluator's fact set (with confidences), derived set, step
    accounting and completeness report all match the least fixpoint's
    atom set, fixture for fixture."""
    fixtures = ro.load_fixtures()
    ro.check_model_against_reference(model_answers, fixtures)
    # The differential binding: the same answers the REAL engine gives
    # (driven separately through the Rust harness and
    # `reasoning_oracle.py compare`) are exactly these.
    canonical = ro._canonical_answers(model_answers)
    for fx in fixtures:
        reference = ro.reference_atoms(fx)
        fact_keys = {(pred, args) for pred, args, _conf in canonical[fx.name]["facts"]}
        assert fact_keys == reference, fx.name


def test_the_check_is_deterministic(model_answers: dict) -> None:
    """The row matrix: the check is deterministic over the model content —
    a second model run reproduces the first answer-for-answer."""
    if not ro.lean_toolchain_available():
        pytest.skip("pinned Lean toolchain unavailable (lake/ELAN_HOME)")
    second = ro.run_lean_oracle(build_if_missing=True)
    ro.compare_answers(model_answers, second, require_served=False)


def test_planted_divergent_answer_is_refused() -> None:
    """The contract refusal, in both directions: a claimed answer set
    missing an entailed atom, and one claiming a non-entailed atom, are
    both rejected with FORMAL_CHECK_FAILED."""
    fixtures = {fx.name: fx for fx in ro.load_fixtures()}
    fx = fixtures["owl_rl_full"]
    reference = ro.reference_atoms(fx)
    assert reference, "the owl fixture must derive something"
    # A missing atom: drop one derived atom from the claim.
    some_derived = next(
        key for key in reference if key not in {(f.pred, f.args) for f in fx.facts}
    )
    with pytest.raises(ro.FormalCheckFailed):
        ro.check_claimed_answers(fx, reference - {some_derived})
    # An invented atom: claim one the premises do not entail.
    with pytest.raises(ro.FormalCheckFailed):
        ro.check_claimed_answers(
            fx, reference | {("ghost", ("<http://ex.org/ind/a0>",))}
        )
    # The honest claim is accepted (the refusal is not vacuous).
    ro.check_claimed_answers(fx, reference)
