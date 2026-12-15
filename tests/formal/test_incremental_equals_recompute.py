# spec: MEDULLA-INCREMENTAL-VIEWS-R017.1
"""Bound tests for the incremental-view model
(MEDULLA-INCREMENTAL-VIEWS-R017.1).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted drift is rejected with
FORMAL_CHECK_FAILED."

What is bound here:

* the model file declares the row's theorem
  (`incremental_equals_full_recompute` — the incremental view maintenance
  over an input sequence yields the same view as a full recomputation over
  the same sequence) and the lemmas it rests on (`transition_indicator`,
  `maintainAux_indicator`, `maintainAux_map`, `stageFold_indicator`,
  `stageSet_eq_recomputeSetFor`);
* the pinned toolchain and fresh model artifacts — the check runs
  against the CURRENT model content;
* every engine maintenance case (the engine's set-mode membership circuit,
  referenced as data: the signed-row delta derivation of R001.1, the
  per-stage weight fold, the read-time recurrence, the from-scratch
  recompute) agrees: the model's checker accepts it, and the incrementally
  maintained view equals the full-recompute view;
* refusal: the planted maintenance rules — insert-only folding,
  predicate-ignoring folding, and the plain-intersection recurrence
  without the empty-source rule — are rejected with FORMAL_CHECK_FAILED.
  The refusal is honest: each planted rule really drifts from the
  recompute, so the refusal is not a bookkeeping artifact.
"""

from __future__ import annotations

import pytest
import reasoning_oracle as ro

pytestmark = [
    pytest.mark.spec("MEDULLA-INCREMENTAL-VIEWS-R017.1"),
    pytest.mark.no_engine,
]


@pytest.fixture(scope="module")
def ivm_sections() -> dict:
    if not ro.lean_toolchain_available():
        pytest.skip("pinned Lean toolchain unavailable (lake/ELAN_HOME)")
    sections = ro.run_incremental_model(build_if_missing=True)
    stale = ro.model_oleans_fresh()
    assert not stale, f"stale model artifacts: {stale}"
    return sections


def test_toolchain_is_pinned() -> None:
    assert ro.toolchain_pinned(), "formal/lean-toolchain is not the pinned toolchain"


def test_model_declares_the_incremental_view_theorems() -> None:
    missing = ro.theorems_missing(
        "models/incremental_views.lean",
        "incremental_equals_full_recompute",
        "transition_indicator",
        "maintainAux_indicator",
        "maintainAux_map",
        "stageFold_indicator",
        "stageSet_eq_recomputeSetFor",
    )
    assert not missing, f"incremental-view model is missing theorems: {missing}"


def test_incremental_equals_full_recompute(ivm_sections: dict) -> None:
    """The contract test: every engine maintenance case agrees — the
    model's checker accepts it, and the incrementally maintained view
    equals the full-recompute view."""
    engine = ivm_sections["engine"]
    assert engine, "the model declares no engine maintenance cases"
    for case in engine:
        view = ro.check_ivm_case(case)
        assert view == case["maintained"] == case["recompute"], case["name"]


def test_planted_drifts_are_refused(ivm_sections: dict) -> None:
    """The contract refusal: a planted maintenance rule is rejected with
    FORMAL_CHECK_FAILED — the checker refuses rather than pretending
    agreement."""
    planted = ivm_sections["planted"]
    assert planted, "the model declares no planted cases"
    for case in planted:
        with pytest.raises(ro.FormalCheckFailed) as excinfo:
            ro.check_ivm_case(case)
        assert ro.FORMAL_CHECK_FAILED == ro.FormalCheckFailed.code
        assert case["name"] in str(excinfo.value)


def test_planted_refusals_are_honest(ivm_sections: dict) -> None:
    """The refusal is honest: each planted rule really drifts from the
    recompute (the model's own evaluation reports different views for the
    maintained path and the planted path), so the refusal is not a
    bookkeeping artifact."""
    planted = ivm_sections["planted"]
    for case in planted:
        assert not case["verdict"], case["name"]
        assert case["maintained"] != case["recompute"], case["name"]
