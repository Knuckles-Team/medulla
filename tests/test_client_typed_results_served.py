"""MEDULLA-CONTRACT-R071.2 served proof: staleness, provenance and SHACL answer as typed
models over a loopback engine."""

from __future__ import annotations

import time

import pytest

from medulla import EvidenceBundle, MaterializationStatusResult, ShaclValidationReport

OWNER = {"_owner": "test", "_visibility": "public"}
SHAPES = """
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <http://example.org/> .
ex:PersonShape a sh:NodeShape ;
  sh:targetClass ex:Person ;
  sh:property [ sh:path ex:name ; sh:minCount 1 ] .
"""
DATA = """
@prefix ex: <http://example.org/> .
ex:nobody a ex:Person .
"""


def _wait_for_status(
    client, node_id: str, expected: str
) -> MaterializationStatusResult:
    deadline = time.monotonic() + 60
    last = None
    while time.monotonic() < deadline:
        last = client.query.materialization_status(node_id)
        if last.outcome == expected:
            return last
        time.sleep(0.5)
    raise AssertionError(f"materialization never reached {expected}: {last}")


@pytest.mark.spec("MEDULLA-CONTRACT-R071")
@pytest.mark.spec("MEDULLA-CONTRACT-R071.2")
def test_stale_provenance_and_shacl_results_are_typed_over_the_wire(
    clean_graph,
) -> None:
    client = clean_graph
    client.nodes.add("base-input", {**OWNER, "type": "Fact", "revision": 0})
    client.nodes.add("model-activity", {**OWNER, "type": "Model"})
    client.nodes.add(
        "derived-result",
        {
            **OWNER,
            "type": "Claim",
            "confidence": 0.8,
            "invalidation_deps": ["base-input"],
            "generating_activity": "model-activity",
        },
    )
    fresh = _wait_for_status(client, "derived-result", "Fresh")
    assert isinstance(fresh, MaterializationStatusResult)

    assert client.nodes.compare_and_set("base-input", {"revision": 0}, {"revision": 1})
    stale = _wait_for_status(client, "derived-result", "Stale")
    assert isinstance(stale, MaterializationStatusResult)
    assert stale.outcome == "Stale"
    assert stale.source_graph_version > fresh.source_graph_version

    bundle = client.query.explain_provenance_by_ids(["derived-result"])
    assert isinstance(bundle, EvidenceBundle)
    assert bundle.bundle_id
    assert bundle.schema_version == "1"

    report = client.rdf.validate_shacl(SHAPES, DATA)
    assert isinstance(report, ShaclValidationReport)
    assert report.conforms is False
    assert len(report.results) == 1
