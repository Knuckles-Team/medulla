# spec: MEDULLA-CONTRACT-R081.1
"""Bound tests for the wire round-trip model (MEDULLA-CONTRACT-R081.1).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted decode drift is rejected with
FORMAL_CHECK_FAILED."

What is bound here:

* the model file declares the row's theorem (`wire_round_trip` — every
  served method, request envelope, and result in the modelled fragment
  survives the encode/decode round-trip unchanged) and the lemmas it rests
  on (`decodeMethod_encodeMethod`, `decodeReqEnv_encodeReqEnv`,
  `decodeRes_encodeRes`) plus the planted-drift refutations
  (`planted_cursor_drifts`, `planted_swap_drifts`,
  `planted_drifts_on_empty_map`);
* the pinned toolchain and fresh model artifacts — the check runs
  against the CURRENT model content;
* every engine case (served methods, request envelopes, results — closed
  instances of the engine's wire contract referenced as data: the value
  shapes `rmp_serde` writes, the adjacent-tagged method fragment, the
  flattened `Request` envelope, the served result shapes) survives the
  round-trip: the model's checker accepts it;
* refusal: the malformed wires (empty map, non-map, unknown tag, non-text
  tag, wrong params type, missing field) are refused by the honest decoder
  and never accepted as round-trips; the planted decoders — drop the
  cursor, swap the tag and params keys, accept an empty map as a default
  method — are rejected with FORMAL_CHECK_FAILED. The refusal is honest:
  each planted decoder really drifts from the honest one on a concrete
  witness, so the refusal is not a bookkeeping artifact.
"""

from __future__ import annotations

import pytest
import reasoning_oracle as ro

pytestmark = [
    pytest.mark.spec("MEDULLA-CONTRACT-R081.1"),
    pytest.mark.no_engine,
]


@pytest.fixture(scope="module")
def wire_sections() -> dict:
    if not ro.lean_toolchain_available():
        pytest.skip("pinned Lean toolchain unavailable (lake/ELAN_HOME)")
    sections = ro.run_wire_model(build_if_missing=True)
    stale = ro.model_oleans_fresh()
    assert not stale, f"stale model artifacts: {stale}"
    return sections


def test_toolchain_is_pinned() -> None:
    assert ro.toolchain_pinned(), "formal/lean-toolchain is not the pinned toolchain"


def test_model_declares_the_wire_theorems() -> None:
    missing = ro.theorems_missing(
        "models/wire_round_trip.lean",
        "wire_round_trip",
        "decodeMethod_encodeMethod",
        "decodeReqEnv_encodeReqEnv",
        "decodeRes_encodeRes",
        "planted_cursor_drifts",
        "planted_swap_drifts",
        "planted_drifts_on_empty_map",
    )
    assert not missing, f"wire model is missing theorems: {missing}"


def test_round_trip_is_the_identity(wire_sections: dict) -> None:
    """The contract test: every engine case survives the encode/decode
    round-trip — the model's checker accepts it, and the decoded value is
    the original."""
    engine = wire_sections["engine"]
    assert engine, "the model declares no engine cases"
    for case in engine:
        detail = ro.check_wire_case(case)
        assert case["holds"], case["name"]
        assert detail, case["name"]


def test_planted_drifts_are_refused(wire_sections: dict) -> None:
    """The contract refusal: a planted decode drift is rejected with
    FORMAL_CHECK_FAILED — the checker refuses rather than pretending
    agreement."""
    planted = wire_sections["planted"]
    assert planted, "the model declares no planted cases"
    for case in planted:
        with pytest.raises(ro.FormalCheckFailed) as excinfo:
            ro.check_wire_case(case)
        assert ro.FORMAL_CHECK_FAILED == ro.FormalCheckFailed.code
        assert case["name"] in str(excinfo.value)


def test_planted_refusals_are_honest(wire_sections: dict) -> None:
    """The refusal is honest: each planted decoder really drifts from the
    honest one on its concrete witness (the model's own evaluation reports
    disagreement), so the refusal is not a bookkeeping artifact."""
    planted = wire_sections["planted"]
    for case in planted:
        assert not case["verdict"], case["name"]
        assert not case["holds"], case["name"]


def test_malformed_wires_are_refused(wire_sections: dict) -> None:
    """The honest decoder refuses every malformed wire — the verdict is 0
    (rejected) — and the checker never accepts one as a round-trip."""
    malformed = wire_sections["malformed"]
    assert malformed, "the model declares no malformed cases"
    for case in malformed:
        assert not case["verdict"], case["name"]
        with pytest.raises(ro.FormalCheckFailed):
            ro.check_wire_case(case)
