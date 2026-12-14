# spec: MEDULLA-FORMAL-VERIFICATION-R001.3
"""Bound test for the proof registry
(MEDULLA-FORMAL-VERIFICATION-R001.3).

The row's test-spec contract, verbatim: "it records a passing proof, changes
the covered content, asserts the state reads stale and the row reads not
verified, and asserts verified returns after a clean re-check of the current
content."

What is bound here:

* the registry is one table of model path, content hash, toolchain digest and
  verdict (no second registry exists); every record names the pinned
  toolchain and the current content of its model;
* staleness is one pure function of the recorded hash and the current hash;
* a stale proof reports FORMAL_PROOF_STALE and is never reported verified;
* verified returns after a clean re-check of the current content.
"""

from __future__ import annotations

from pathlib import Path

import durable_kernel_formal as fb
import pytest

ROW = "MEDULLA-FORMAL-VERIFICATION-R001.3"

#: The rows the registry records one check per.
RECORDED_ROWS = {
    "MEDULLA-DURABLE-KERNEL-R881.1",
    "MEDULLA-DURABLE-KERNEL-R881.2",
    "MEDULLA-DURABLE-KERNEL-R881.3",
    "MEDULLA-DURABLE-KERNEL-R881.4",
    "MEDULLA-DURABLE-KERNEL-R881.5",
    "MEDULLA-DURABLE-KERNEL-R881.6",
    "MEDULLA-DURABLE-KERNEL-R881.7",
    "MEDULLA-FORMAL-VERIFICATION-R001.4",
}

pytestmark = [
    pytest.mark.spec(ROW),
    pytest.mark.no_engine,
]


def test_registry_is_one_table_of_the_pinned_shape() -> None:
    registry = fb.load_registry()
    assert registry["row"] == ROW
    assert registry["formal"] == "fv/stale_proof_is_not_verified"
    assert registry["toolchain"] == fb.TOOLCHAIN_PIN
    assert registry["toolchain_digest"] == fb.toolchain_digest()
    rows = {record["row"] for record in registry["records"]}
    assert rows == RECORDED_ROWS


def test_recorded_hashes_are_the_current_content() -> None:
    """The recorded state: every record's hash is the current content of its
    model and the row reads VERIFIED."""
    for record in fb.load_registry()["records"]:
        model = fb.ROOT / record["model"]
        assert model.is_file(), record["row"]
        assert fb.row_verdict(record, fb.content_hash(model)) == "VERIFIED", record[
            "row"
        ]


def test_stale_proof_reports_stale(tmp_path: Path) -> None:
    """The row's contract: record a passing proof, change the covered
    content, the state reads stale and the row reads not verified; verified
    returns after a clean re-check of the current content."""
    registry = fb.load_registry()
    record = registry["records"][0]

    # The passing proof: the current content matches the record.
    model = fb.ROOT / record["model"]
    current = fb.content_hash(model)
    assert fb.row_verdict(record, current) == "VERIFIED"

    # Change the covered content: one byte added to a copy of the model.
    changed = tmp_path / Path(record["model"]).name
    changed.write_bytes(model.read_bytes() + b"\n-- planted content change\n")
    changed_hash = fb.content_hash(changed)

    # The stale state: staleness is the pure function of the two hashes, and
    # the row reads not verified — it is never reported verified.
    assert fb.stale(record["content_hash"], changed_hash)
    assert fb.row_verdict(record, changed_hash) == fb.FORMAL_PROOF_STALE

    # A clean re-check of the current content: verified returns.
    assert fb.row_verdict(record, fb.content_hash(model)) == "VERIFIED"
