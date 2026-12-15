# spec: MEDULLA-FEDERATED-QUERY-R757.6
"""Bound tests for the shape-validation model (MEDULLA-FEDERATED-QUERY-R757.6).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted invented or missed violation is rejected
with FORMAL_CHECK_FAILED."

What is bound here:

* the model file declares the row's theorem
  (`shacl_shex_validation_semantics` — the SHACL engine pipeline reports
  exactly the declared violations with conforms derived, and the ShEx
  engine report reports exactly the declared per-entry verdicts with
  conforms derived, under the fragment's `predicatesDistinct` condition),
  the report-exactness lemmas it rests on, and the battery theorems;
* the pinned toolchain and fresh model artifacts — the check runs against
  the CURRENT model content;
* every engine case of both validators: the model's checker accepts the
  committed report, the driver's ground truth holds (the engine pipeline
  over the case's shapes and graph equals the committed declared set), and
  the independent reference computation in `reasoning_oracle.py` — the
  standard's component conditions for SHACL (min/max/hasValue set-level,
  in per value node) and the bounds plus the closed-shape gate for ShEx —
  agrees with the declared side. The ShEx reference refuses a shape whose
  constraint predicates are not distinct: without that precondition the
  reference does not claim exactness;
* refusal: the planted cases — an invented violation, a missed violation,
  a conforms flag disagreeing with its results — are rejected with
  FORMAL_CHECK_FAILED, each named in the refusal. The refusal is honest:
  the declared side of every planted case is still exactly what the
  standard defines (the driver's ground truth holds), so the model's
  checker refusing the committed report is a detection, not a
  bookkeeping artifact.
"""

from __future__ import annotations

import pytest
import reasoning_oracle as ro

pytestmark = [
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R757.6"),
    pytest.mark.no_engine,
]


@pytest.fixture(scope="module")
def shape_sections() -> dict:
    if not ro.lean_toolchain_available():
        pytest.skip("pinned Lean toolchain unavailable (lake/ELAN_HOME)")
    sections = ro.run_shape_validation_model(build_if_missing=True)
    stale = ro.model_oleans_fresh()
    assert not stale, f"stale model artifacts: {stale}"
    return sections


def test_toolchain_is_pinned() -> None:
    assert ro.toolchain_pinned(), "formal/lean-toolchain is not the pinned toolchain"


def test_model_declares_the_shape_validation_theorems() -> None:
    missing = ro.theorems_missing(
        "models/shape_validation.lean",
        "shacl_shex_validation_semantics",
        "shacl_shape_results_exact",
        "shacl_reports_exactly_declared",
        "shacl_report_conforms_derived",
        "shexEngineVerdict_eq",
        "shexStdVerdict_eq",
        "eligibleArcs_neutral",
        "disjoint_append_eligible",
        "shex_match_ok_eq",
        "shex_match_consumed_exact",
        "isConsumed_union_eq_anyEligible",
        "shex_verdicts_are_exact",
        "shex_map_conforms",
        "shex_reports_exactly_declared",
        "shacl_engine_cases_are_exact",
        "shacl_planted_cases_are_refused",
        "shex_engine_cases_are_exact",
        "shex_planted_cases_are_refused",
    )
    assert not missing, f"shape-validation model is missing theorems: {missing}"


def test_validators_report_exactly_the_declared_violations(
    shape_sections: dict,
) -> None:
    """The contract test: both validators report exactly the violations the
    standards define — the model's checker accepts every engine case, the
    driver's ground truth holds, and the independent reference computation
    of the declared side agrees."""
    engine = shape_sections["engine"]
    assert engine, "the model declares no engine cases"
    kinds = {case["kind"] for case in engine}
    assert kinds == {"shacl", "shex"}, "the engine battery must cover both validators"
    for case in engine:
        detail = ro.check_shape_validation_case(case)
        assert case["holds"], case["name"]
        assert not case["planted"], case["name"]
        assert detail, case["name"]


def test_planted_violations_are_refused(shape_sections: dict) -> None:
    """The contract refusal: a planted invented or missed violation is
    rejected with FORMAL_CHECK_FAILED — the checker refuses rather than
    pretending agreement."""
    planted = shape_sections["planted"]
    assert planted, "the model declares no planted cases"
    for case in planted:
        with pytest.raises(ro.FormalCheckFailed) as excinfo:
            ro.check_shape_validation_case(case)
        assert ro.FORMAL_CHECK_FAILED == ro.FormalCheckFailed.code
        assert case["name"] in str(excinfo.value)


def test_planted_refusals_are_honest(shape_sections: dict) -> None:
    """The refusal is honest: the model's own checker refuses every planted
    report (verdict 0), while the driver's ground truth holds — the case's
    declared side is still exactly what the standard defines, so the
    refusal detects the planted report instead of doubting the standard."""
    planted = shape_sections["planted"]
    for case in planted:
        assert not case["verdict"], case["name"]
        assert case["holds"], case["name"]
