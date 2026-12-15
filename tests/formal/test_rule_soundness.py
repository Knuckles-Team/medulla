# spec: MEDULLA-FEDERATED-QUERY-R757.3
"""Bound tests for the rule-soundness model (MEDULLA-FEDERATED-QUERY-R757.3).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted unsound rule is rejected with
FORMAL_CHECK_FAILED."

What is bound here:

* the model file declares the row's theorem (`rules_are_sound`) and the
  consequence-relation theorems it rests on;
* the pinned toolchain and fresh model artifacts — the check runs against
  the CURRENT model content (olean newer than every model source), and the
  model evaluator runs on the committed fixtures under it;
* every fact the model evaluator derives is a logical consequence of the
  premises: its answer set equals the reference semantics' least
  fixpoint, and every derived atom is in that set;
* refusal: a planted unsound rule (an unsafe head variable — the engine's
  own parser refusal, mirrored at the fixture layer) and a planted
  unsound answer claim are both rejected with FORMAL_CHECK_FAILED.
"""

from __future__ import annotations

import pytest
import reasoning_oracle as ro

MODELS = ro.MODEL_SOURCES

pytestmark = [
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R757.3"),
    pytest.mark.no_engine,
]


@pytest.fixture(scope="module")
def model_answers() -> dict:
    """The model evaluator's answers on the committed fixtures, run under
    the pinned toolchain. Skipped only when the toolchain is unavailable;
    the artifacts are rebuilt if stale, so the check always runs against
    current model content."""
    if not ro.lean_toolchain_available():
        pytest.skip("pinned Lean toolchain unavailable (lake/ELAN_HOME)")
    answers = ro.run_lean_oracle(build_if_missing=True)
    stale = ro.model_oleans_fresh()
    assert not stale, (
        f"stale model artifacts (check would not be current content): {stale}"
    )
    return answers


def test_toolchain_is_pinned() -> None:
    assert ro.toolchain_pinned(), "formal/lean-toolchain is not the pinned toolchain"


def test_model_declares_the_soundness_theorems() -> None:
    missing = ro.theorems_missing(
        "models/reasoning_soundness.lean",
        "rules_are_sound",
        "derives_minimal",
        "derives_iff_all_models",
    )
    assert not missing, f"soundness model is missing theorems: {missing}"


def test_model_artifacts_are_current_model_content(model_answers: dict) -> None:
    # The module fixture already asserted freshness; this names the binding.
    assert not ro.model_oleans_fresh()


def test_derived_facts_are_consequences(model_answers: dict) -> None:
    """The contract test: every derived fact is a logical consequence of
    the premises — the model evaluator's answers equal the reference
    semantics' least fixpoint on every committed fixture, and every atom
    the run marks DERIVED is in that consequence set."""
    fixtures = ro.load_fixtures()
    canonical = ro._canonical_answers(model_answers)
    for fx in fixtures:
        reference = ro.reference_atoms(fx)
        fact_keys = {(pred, args) for pred, args, _conf in canonical[fx.name]["facts"]}
        assert fact_keys == reference, fx.name
        for pred, args in canonical[fx.name]["derived"]:
            assert (pred, args) in reference, (fx.name, pred, args)
        assert canonical[fx.name]["complete"], fx.name
    # And the whole-file binding: the oracle's own comparison passes.
    ro.check_model_against_reference(model_answers, fixtures)


def test_planted_unsound_rule_is_refused() -> None:
    """A planted unsound rule: a head variable the body does not restrict
    (`?y` appears only in the head). The engine's parser refuses it
    (`check_range_restricted`); the fixture layer mirrors the refusal with
    FORMAL_CHECK_FAILED — an unsound rule never enters the oracle."""
    with pytest.raises(ro.FormalCheckFailed) as excinfo:
        ro.parse_rule("planted: p(?x) -> q(?y) @ 1")
    assert ro.FORMAL_CHECK_FAILED == ro.FormalCheckFailed.code
    assert "unsafe rule" in str(excinfo.value)


def test_planted_unsound_answer_claim_is_refused() -> None:
    """A planted unsound answer: claiming a fact the premises do not
    entail. The reference semantics refuses the claim."""
    fixtures = {fx.name: fx for fx in ro.load_fixtures()}
    fx = fixtures["hand_transitive"]
    reference = ro.reference_atoms(fx)
    planted = set(reference) | {
        ("ghost", ("<http://ex.org/ind/a0>",)),
    }
    with pytest.raises(ro.FormalCheckFailed):
        ro.check_claimed_answers(fx, planted)
    # The honest claim is accepted (the refusal is not vacuous).
    ro.check_claimed_answers(fx, reference)


def test_planted_non_dyadic_confidence_is_refused() -> None:
    """The numeric boundary: a confidence outside the dyadic fixture
    domain (where the engine's f64 arithmetic is exact) is refused."""
    with pytest.raises(ro.FormalCheckFailed):
        ro.parse_conf("0.1")  # 1/10: not dyadic


def test_fixture_file_is_regeneration_stable() -> None:
    """The committed fixtures are exactly what the generator produces —
    a planted edit is detected before any check runs."""
    assert ro.regeneration_matches()
