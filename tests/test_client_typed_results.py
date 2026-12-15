"""MEDULLA-CONTRACT-R071.1: the three reads return the generated typed models."""

from __future__ import annotations

import asyncio
from types import SimpleNamespace
from typing import Any, cast

import pytest
from _client_send_stub import CapturingEngine

from medulla import (
    EvidenceBundle,
    MaterializationStatusResult,
    MedullaClient,
    MedullaContractError,
    ShaclValidationReport,
)
from medulla.client import QueryClient, RdfClient

pytestmark = pytest.mark.no_engine

BUNDLE: dict[str, Any] = {
    "schema_version": "1",
    "bundle_id": "bundle-1",
    "resolved": True,
    "answer_ref": None,
    "claims": [],
    "policy_exclusions": [],
    "next_action_refs": [],
}


def _client(answer: object) -> tuple[Any, CapturingEngine]:
    engine = CapturingEngine(answer)
    host = cast(MedullaClient, engine)
    return SimpleNamespace(query=QueryClient(host), rdf=RdfClient(host)), engine


@pytest.mark.spec("MEDULLA-CONTRACT-R071.1")
def test_the_three_methods_return_documented_models() -> None:
    client, _ = _client({"status": "Stale", "source_graph_version": 7})
    status = asyncio.run(client.query.materialization_status("m-1"))
    assert isinstance(status, MaterializationStatusResult)
    assert status.outcome == "Stale" and status.source_graph_version == 7

    client, engine = _client(BUNDLE)
    bundle = asyncio.run(client.query.explain_provenance_by_ids(["a"]))
    assert isinstance(bundle, EvidenceBundle)
    assert bundle.bundle_id == "bundle-1" and bundle.resolved is True
    assert engine.sent == [("ExplainProvenanceByIds", {"ids": ["a"]})]

    client, _ = _client(
        {"conforms": True, "results": [], "schema_digests": [], "composed_digest": None}
    )
    report = asyncio.run(client.rdf.validate_shacl("shapes", "data"))
    assert isinstance(report, ShaclValidationReport)
    assert report.conforms is True and report.results == []

    for method, args, answer in (
        ("materialization_status", ("m-1",), {"status": "Stale"}),
        ("explain_provenance_by_ids", (["a"],), {"bundle_id": "x"}),
        ("validate_shacl", ("s", "d"), {"conforms": "maybe"}),
    ):
        client, _ = _client(answer)
        owner = client.rdf if method == "validate_shacl" else client.query
        with pytest.raises(MedullaContractError):
            asyncio.run(getattr(owner, method)(*args))
