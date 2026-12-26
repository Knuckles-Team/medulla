"""Spec history ingest (MEDULLA-SDLC-R014.12).

The job is `link_history_to_rows` in
`crates/medulla-handler-ingest/src/source_ingestion/spec_projection.rs`; like the other
spec artifact jobs of this directory it is driven through the scoped crate
tests, which also assert the budget of a delta pass.
"""

from __future__ import annotations

import re
from pathlib import Path

import pytest
from _suite_executables import crate_unit_test

pytestmark = (
    pytest.mark.no_engine
)  # The job runs in the scoped crate test, not the shared engine.

ROOT = Path(__file__).resolve().parents[2]
PROJECTION_RS = (
    ROOT
    / "crates"
    / "medulla-handler-ingest"
    / "src"
    / "source_ingestion"
    / "spec_projection.rs"
)
PREFIX = "source_ingestion::spec_projection::tests::"


@pytest.mark.spec("MEDULLA-SDLC-R014.12")
def test_row_commit_test_and_depends_on_are_queryable() -> None:
    assert "pub fn link_history_to_rows" in PROJECTION_RS.read_text(encoding="utf-8")
    out = crate_unit_test(
        "medulla-handler-ingest",
        PREFIX + "history_links_rows_to_commits_tests_and_dependencies",
    )

    # spec: MEDULLA-SDLC-R014.12
    assert re.search(r"^HISTORY\t\d+\t\d+$", out, flags=re.MULTILINE)


@pytest.mark.spec("MEDULLA-SDLC-R014.12")
def test_delta_reads_only_new_commits_within_budget() -> None:
    out = crate_unit_test(
        "medulla-handler-ingest", PREFIX + "history_delta_emits_only_new_commits"
    )

    # spec: MEDULLA-SDLC-R014.12
    assert re.search(r"^HISTORY_DELTA\t1\t\d+$", out, flags=re.MULTILINE)
