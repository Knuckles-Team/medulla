"""Contracts form the seam graph (MEDULLA-SDLC-R014.4).

L4: each hand-written `contracts/<seam>.md` becomes one Contract record that
names the provider and consumer repositories and rows, lists the wire shape and
the refusal codes and links the authoritative types and test vectors. Each row
a contract names gets a `crossesSeam` edge to it, so a requirement resolves to
the owning contract and both repositories. A contract row that no spec holds
refuses `CONTRACT_ROW_UNRESOLVED`. The projection is `project_contracts` in
`crates/medulla-handler-ingest/src/source_ingestion/spec_projection.rs`; this test
drives it through the scoped crate test.
"""

from __future__ import annotations

import re
from pathlib import Path

import pytest
from _suite_executables import crate_unit_test

pytestmark = (
    pytest.mark.no_engine
)  # The projection runs in the scoped crate test, not the shared engine.

ROOT = Path(__file__).resolve().parents[2]
PROJECTION_RS = (
    ROOT
    / "crates"
    / "medulla-handler-ingest"
    / "src"
    / "source_ingestion"
    / "spec_projection.rs"
)
GRAPH_TEST = (
    "source_ingestion::spec_projection::tests::contract_files_form_the_seam_graph"
)
REFUSAL_TEST = (
    "source_ingestion::spec_projection::tests::contract_with_unknown_row_refuses"
)


@pytest.mark.spec("MEDULLA-SDLC-R014.4")
def test_concept_resolves_to_owning_contract_and_both_repositories() -> None:
    source = PROJECTION_RS.read_text(encoding="utf-8")
    assert "pub fn project_contracts" in source
    assert "CONTRACT_ROW_UNRESOLVED" in source

    out = crate_unit_test("medulla-handler-ingest", GRAPH_TEST)
    contract = re.search(r"^CONTRACT\t(\S+)\t(\S+)\t(\S+)$", out, flags=re.MULTILINE)
    assert contract is not None
    providers, consumers, codes = contract.groups()
    sources = set(re.findall(r"^SEAM_EDGE\t(\S+)$", out, flags=re.MULTILINE))

    # spec: MEDULLA-SDLC-R014.4
    assert providers == "demo"
    assert consumers == "other"
    assert codes == "DEMO_REFUSED"
    assert sources == {
        "requirement:demo:DEMO-R001",
        "requirement:demo:DEMO-R002",
        "requirement:other:OTHER-R009",
    }


def test_contract_with_unresolved_row_refuses() -> None:
    # spec: MEDULLA-SDLC-R014.4
    crate_unit_test("medulla-handler-ingest", REFUSAL_TEST)
