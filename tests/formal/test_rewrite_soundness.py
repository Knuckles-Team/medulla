# spec: MEDULLA-FEDERATED-QUERY-R757.1
"""Bound tests for the query-rewrite model
(MEDULLA-FEDERATED-QUERY-R757.1).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted answer-changing rule is rejected with
FORMAL_CHECK_FAILED."

What is bound here:

* the model file declares the row's theorem
  (`rewrite_rules_are_sound` — every rewrite rule of the query rewriter
  preserves the answer set over the source schemas) and the preservation
  lemmas it rests on (`filter_absorb`, `filter_join_of_subset`,
  `filter_of_covers`, `filter_take_of_covers`, `take_take_same`) plus the
  battery theorems (`engine_cases_are_sound`,
  `planted_cases_are_refused`);
* the pinned toolchain and fresh model artifacts — the check runs against
  the CURRENT model content;
* every engine rewrite case (the bind-join key pushdown and the limit
  pushdown, referenced as data) preserves the answer set: the model's
  checker accepts it, and the model's own answer sets equal the
  independent reference computation's;
* refusal: the planted answer-changing rules — a proper-subset key
  pushdown and an uncovered limit pushdown — are rejected with
  FORMAL_CHECK_FAILED. The refusal is honest: each planted case really
  changes the answer set, so the refusal is not a bookkeeping artifact.
"""

from __future__ import annotations

import pytest
import reasoning_oracle as ro

pytestmark = [
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R757.1"),
    pytest.mark.no_engine,
]


@pytest.fixture(scope="module")
def rewrite_sections() -> dict:
    if not ro.lean_toolchain_available():
        pytest.skip("pinned Lean toolchain unavailable (lake/ELAN_HOME)")
    sections = ro.run_rewrite_model(build_if_missing=True)
    stale = ro.model_oleans_fresh()
    assert not stale, f"stale model artifacts: {stale}"
    return sections


def test_toolchain_is_pinned() -> None:
    assert ro.toolchain_pinned(), "formal/lean-toolchain is not the pinned toolchain"


def test_model_declares_the_rewrite_theorems() -> None:
    missing = ro.theorems_missing(
        "models/query_rewrites.lean",
        "rewrite_rules_are_sound",
        "engine_cases_are_sound",
        "planted_cases_are_refused",
        "filter_absorb",
        "filter_join_of_subset",
        "filter_of_covers",
        "filter_take_of_covers",
        "take_take_same",
    )
    assert not missing, f"rewrite model is missing theorems: {missing}"


def test_rewrites_preserve_answer_sets(rewrite_sections: dict) -> None:
    """The contract test: every engine rewrite case preserves the answer
    set — the model's checker accepts it, the model's reported answer sets
    equal the independent reference computation's, and the rewritten plan
    returns exactly the answers the original returns."""
    engine = rewrite_sections["engine"]
    assert engine, "the model declares no engine rewrite cases"
    for case in engine:
        answers = ro.check_rewrite_case(case)
        assert answers == case["before"] == case["after"], case["name"]


def test_planted_answer_changing_rule_is_refused(rewrite_sections: dict) -> None:
    """The contract refusal: a planted answer-changing rule is rejected
    with FORMAL_CHECK_FAILED — the checker refuses rather than pretending
    preservation."""
    planted = rewrite_sections["planted"]
    assert planted, "the model declares no planted cases"
    for case in planted:
        with pytest.raises(ro.FormalCheckFailed) as excinfo:
            ro.check_rewrite_case(case)
        assert ro.FORMAL_CHECK_FAILED == ro.FormalCheckFailed.code
        assert case["name"] in str(excinfo.value)


def test_planted_refusals_are_honest(rewrite_sections: dict) -> None:
    """The refusal is honest: each planted case really changes the answer
    set (the model's own evaluation reports different answer sets before
    and after the rewrite, and the reference computation agrees), so the
    refusal is not a bookkeeping artifact."""
    planted = rewrite_sections["planted"]
    for case in planted:
        assert not case["sound"], case["name"]
        assert case["before"] != case["after"], case["name"]
        before = ro._ref_answers(
            case["source"],
            case["fetch"],
            case["source_limit"],
            case["join"],
            case["limit"],
        )
        # recompute the rewritten plan's answers independently:
        if case["rule"] == "keyPushdown":
            after_fetch, after_source_limit = case["rule_arg"], case["source_limit"]
        else:
            after_fetch, after_source_limit = case["fetch"], case["limit"]
        after = ro._ref_answers(
            case["source"],
            after_fetch,
            after_source_limit,
            case["join"],
            case["limit"],
        )
        assert before != after, case["name"]
