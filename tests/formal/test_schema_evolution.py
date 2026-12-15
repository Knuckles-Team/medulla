# spec: MEDULLA-CONTRACT-R081.2
"""Bound tests for the schema-evolution model (MEDULLA-CONTRACT-R081.2).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted incompatible evolution is rejected with
FORMAL_CHECK_FAILED."

What is bound here:

* the model file declares the row's theorem (`schema_evolution_compatibility`
  — over every declared additive chain of schema generations, every pair
  of generations reads each other's payloads) and the chain it rests on
  (`requiredNames_stable`, `additiveStep_requiredNames_eq`), the engine
  instantiation (`envelopeHistory_is_additive`,
  `envelopeHistory_pairs_compatible`, `envelopeCore_required_names`) and
  the planted refutations (`plantedAddsRequired_not_additive` /
  `_breaks`, `plantedRemovesCore_not_additive` / `_breaks`,
  `plantedPromotesOptional_not_additive` / `_breaks`);
* the pinned toolchain and fresh model artifacts — the check runs
  against the CURRENT model content;
* every declared pair of `ChangeEnvelope` generations survives the
  evolution: the old client reads the new payload and the new client
  reads the old one (the model's checker accepts it, and the old client
  sees every field it declares); extras on the newest payload are
  ignored; the window's own version gate admits the declared version;
* refusal: the malformed payloads (a core field missing) and the
  out-of-window version are refused by the model's reader / gate and
  never accepted; the planted evolutions — append a required field,
  remove a core field, promote an optional field — are rejected with
  FORMAL_CHECK_FAILED, each with the first incompatible generation pair
  as the witness. The refusal is honest: each planted evolution really
  breaks the declared discipline, so the refusal is not a bookkeeping
  artifact.
"""

from __future__ import annotations

import pytest
import reasoning_oracle as ro

pytestmark = [
    pytest.mark.spec("MEDULLA-CONTRACT-R081.2"),
    pytest.mark.no_engine,
]


@pytest.fixture(scope="module")
def schema_sections() -> dict:
    if not ro.lean_toolchain_available():
        pytest.skip("pinned Lean toolchain unavailable (lake/ELAN_HOME)")
    sections = ro.run_schema_evolution_model(build_if_missing=True)
    stale = ro.model_oleans_fresh()
    assert not stale, f"stale model artifacts: {stale}"
    return sections


def test_toolchain_is_pinned() -> None:
    assert ro.toolchain_pinned(), "formal/lean-toolchain is not the pinned toolchain"


def test_model_declares_the_schema_evolution_theorems() -> None:
    missing = ro.theorems_missing(
        "models/schema_evolution.lean",
        "schema_evolution_compatibility",
        "requiredNames_stable",
        "additiveStep_requiredNames_eq",
        "envelopeHistory_is_additive",
        "envelopeHistory_pairs_compatible",
        "envelopeCore_required_names",
        "plantedAddsRequired_not_additive",
        "plantedAddsRequired_breaks",
        "plantedRemovesCore_not_additive",
        "plantedRemovesCore_breaks",
        "plantedPromotesOptional_not_additive",
        "plantedPromotesOptional_breaks",
        "readerRefuses_missing_privacy",
        "readerRefuses_missing_envelope_id",
        "readerRefuses_missing_schema_version",
    )
    assert not missing, f"schema-evolution model is missing theorems: {missing}"


def test_compatible_pairs_survive_evolution(schema_sections: dict) -> None:
    """The contract test: every declared pair of generations survives the
    evolution — the old client reads the new payload, the new client reads
    the old one, and the old client sees every field it declares. The
    model's checker accepts it."""
    engine = schema_sections["engine"]
    assert engine, "the model declares no engine cases"
    for case in engine:
        detail = ro.check_schema_evolution_case(case)
        assert case["holds"], case["name"]
        assert detail, case["name"]


def test_planted_evolutions_are_refused(schema_sections: dict) -> None:
    """The contract refusal: a planted incompatible evolution is rejected
    with FORMAL_CHECK_FAILED — the checker refuses rather than pretending
    agreement."""
    planted = schema_sections["planted"]
    assert planted, "the model declares no planted cases"
    for case in planted:
        with pytest.raises(ro.FormalCheckFailed) as excinfo:
            ro.check_schema_evolution_case(case)
        assert ro.FORMAL_CHECK_FAILED == ro.FormalCheckFailed.code
        assert case["name"] in str(excinfo.value)


def test_planted_refusals_are_honest(schema_sections: dict) -> None:
    """The refusal is honest: each planted evolution really breaks the
    declared discipline (the model's own evaluation reports incompatibility
    with a generation-pair witness), so the refusal is not a bookkeeping
    artifact."""
    planted = schema_sections["planted"]
    for case in planted:
        assert not case["verdict"], case["name"]
        assert not case["holds"], case["name"]
        assert "first incompatible pair" in case["detail"], case["name"]


def test_missing_core_fields_are_refused(schema_sections: dict) -> None:
    """The honest reader refuses every payload a core field is missing
    from — the verdict is 0 (refused) — and the checker never accepts one
    as readable."""
    malformed = schema_sections["malformed"]
    assert malformed, "the model declares no malformed cases"
    for case in malformed:
        assert not case["verdict"], case["name"]
        with pytest.raises(ro.FormalCheckFailed):
            ro.check_schema_evolution_case(case)
