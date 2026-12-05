"""MEDULLA-CONTRACT-R074.9: the recorded build footprint and the test-id parity."""

from __future__ import annotations

import json
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

EVIDENCE = (
    Path(__file__).resolve().parents[1]
    / "specs"
    / "public-engine-contract-and-release"
    / "evidence"
    / "build-footprint"
)


def _load(name: str) -> dict:
    return json.loads((EVIDENCE / name).read_text(encoding="utf-8"))


@pytest.mark.spec("MEDULLA-CONTRACT-R074.9")
def test_the_recorded_footprint_meets_the_budget_and_keeps_every_test() -> None:
    before, after = _load("before.json"), _load("after.json")
    assert after["test_executables"] < before["test_executables"]
    assert after["target_debug_size_gib"] < before["target_debug_size_gib"]
    assert after["test_executables_total_gib"] < before["test_executables_total_gib"]
    assert after["nextest_list"]["test_ids"] >= before["nextest_list"]["test_ids"]
    assert _load("memory-14gib.json")["status"] == "NOT MEASURED"


@pytest.mark.spec("MEDULLA-CONTRACT-R074.9")
def test_every_former_test_id_maps_to_one_new_id() -> None:
    parity = _load("test-id-parity.json")
    assert parity["unmapped_old_ids"] == []
    assert parity["duplicates_after"] == 0
    assert parity["after_count"] >= parity["before_count"]
