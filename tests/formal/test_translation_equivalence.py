# spec: MEDULLA-FEDERATED-QUERY-R757.2
"""Bound tests for the query-translation model
(MEDULLA-FEDERATED-QUERY-R757.2).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted translation error is rejected with
FORMAL_CHECK_FAILED."

What is bound here:

* the model file declares the row's theorem
  (`translation_equivalence` — translating a query between the
  supported query languages and executing the translation returns the
  same answer set as executing the original) and the lemmas it rests
  on (`hop_agree`, `bridge`, `compileRels_length`) plus the witness
  battery (`witness_view_distinguishes`,
  `witness_engine_agrees`, `witness_planted_flip_refused`,
  `witness_planted_wrong_class_refused`,
  `witness_planted_bad_projection_refused`);
* the pinned toolchain and fresh model artifacts — the check runs
  against the CURRENT model content;
* every engine translation case (the engine's openCypher → SPARQL
  SELECT compile, referenced as data) preserves the answer set: the
  model's checker accepts it, and the compiled plan's answer set equals
  the original query's answer set;
* refusal: the planted translation errors — the flipped orientation,
  the wrong class in the compiled predicate, and the wrong projection —
  are rejected with FORMAL_CHECK_FAILED. The refusal is honest: each
  planted error really changes the answer set, so the refusal is not a
  bookkeeping artifact.
"""

from __future__ import annotations

import pytest
import reasoning_oracle as ro

pytestmark = [
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R757.2"),
    pytest.mark.no_engine,
]


@pytest.fixture(scope="module")
def translation_sections() -> dict:
    if not ro.lean_toolchain_available():
        pytest.skip("pinned Lean toolchain unavailable (lake/ELAN_HOME)")
    sections = ro.run_translation_model(build_if_missing=True)
    stale = ro.model_oleans_fresh()
    assert not stale, f"stale model artifacts: {stale}"
    return sections


def test_toolchain_is_pinned() -> None:
    assert ro.toolchain_pinned(), "formal/lean-toolchain is not the pinned toolchain"


def test_model_declares_the_translation_theorems() -> None:
    missing = ro.theorems_missing(
        "models/query_translation.lean",
        "translation_equivalence",
        "hop_agree",
        "bridge",
        "compileRels_length",
        "witness_view_distinguishes",
        "witness_engine_agrees",
        "witness_planted_flip_refused",
        "witness_planted_wrong_class_refused",
        "witness_planted_bad_projection_refused",
    )
    assert not missing, f"translation model is missing theorems: {missing}"


def test_translated_queries_agree(translation_sections: dict) -> None:
    """The contract test: every engine translation case preserves the
    answer set — the model's checker accepts it, and the compiled
    translation's answer set equals the original query's answer set."""
    engine = translation_sections["engine"]
    assert engine, "the model declares no engine translation cases"
    for case in engine:
        answers = ro.check_translation_case(case)
        assert answers == case["engine"] == case["translated"], case["name"]


def test_planted_translation_errors_are_refused(translation_sections: dict) -> None:
    """The contract refusal: a planted translation error is rejected
    with FORMAL_CHECK_FAILED — the checker refuses rather than pretending
    preservation."""
    planted = translation_sections["planted"]
    assert planted, "the model declares no planted cases"
    for case in planted:
        with pytest.raises(ro.FormalCheckFailed) as excinfo:
            ro.check_translation_case(case)
        assert ro.FORMAL_CHECK_FAILED == ro.FormalCheckFailed.code
        assert case["name"] in str(excinfo.value)


def test_planted_refusals_are_honest(translation_sections: dict) -> None:
    """The refusal is honest: each planted error really changes the
    answer set (the model's own evaluation reports different answer sets
    for the original and the planted translation), so the refusal is not
    a bookkeeping artifact."""
    planted = translation_sections["planted"]
    for case in planted:
        assert not case["verdict"], case["name"]
        assert case["engine"] != case["translated"], case["name"]
