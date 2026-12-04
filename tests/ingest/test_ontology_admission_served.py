"""Served ontology-validated admission: MEDULLA-INGEST-WORKER-R921.

A `facts` batch whose header names `admission: ontology` enters the graph only when
the admitted ontology validates it. A refused fact is stored as a `RejectedCandidate`
with its reason code, an admitted one carries the span of its source, entailments are
derived with the confidence of the facts they follow from, and `ExplainFact` answers
why a fact holds.
"""

from __future__ import annotations

import os
import sys
import uuid
from pathlib import Path
from typing import Any

import pytest
from conftest import request_context

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "typed_packs"))
from ontology_pack_support import connect, import_entries, ontology_entry

from medulla.client import EngineResponseError, MedullaClient

from .test_source_stream_versions_served import (
    STREAM,
    _close,
    _connector,
    _declaration,
    _submit,
)

NS = "http://example.org/family#"
XSD_INTEGER = "http://www.w3.org/2001/XMLSchema#integer"
PROVENANCE = {
    "extractor": "suite",
    "model_id": "model",
    "model_revision": "1",
    "prompt_digest": "a" * 64,
    "slice_digest": "b" * 64,
}

ONTOLOGY = f"""
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
@prefix ex: <{NS}> .
ex:Person a owl:Class ; rdfs:label "Person" .
ex:Man a owl:Class ; rdfs:label "Man" ; rdfs:subClassOf ex:Person .
ex:Woman a owl:Class ; rdfs:label "Woman" ; rdfs:subClassOf ex:Person .
ex:hasParent a owl:ObjectProperty ; rdfs:domain ex:Person ; rdfs:range ex:Person ;
    owl:inverseOf ex:hasChild .
ex:hasChild a owl:ObjectProperty ; rdfs:domain ex:Person ; rdfs:range ex:Person .
ex:age a owl:DatatypeProperty ; rdfs:domain ex:Person ; rdfs:range xsd:integer .
"""


def _fact(
    subject: str, predicate: str, obj: str, start: int, end: int, **extra: Any
) -> dict[str, Any]:
    return {
        "subject": subject,
        "subject_class": "Man" if subject == "Bob" else "Woman",
        "predicate": predicate,
        "object": obj,
        "evidence": {"source_ref": "doc:family", "start": start, "end": end},
        "confidence": 0.8,
        **extra,
    }


def _batch(
    connector: str, facts: list[dict[str, Any]], *, header: bool = True
) -> dict[str, Any]:
    items: list[dict[str, Any]] = list(facts)
    if header:
        items.insert(0, {"batch": {"admission": "ontology", "provenance": PROVENANCE}})
    return {
        "connector": connector,
        "kind": "facts",
        "mode": "delta",
        "strict_schema": True,
        "records": [],
        "relationships": [],
        "withdrawals": [],
        "extension": {"facts": items},
        "provider_checkpoint": {"stream": STREAM, "position": {"facts": 1}},
        "expected_previous_checkpoint": None,
    }


async def _graph(*, with_ontology: bool = True) -> tuple[MedullaClient, str, str]:
    connector = _connector()
    admin = await connect()
    graph = f"ontology-admission-{uuid.uuid4().hex[:8]}"
    try:
        entries = [_declaration(connector)]
        if with_ontology:
            entries.append(ontology_entry(connector, "family", ONTOLOGY))
        await import_entries(admin, connector, entries)
        await admin.tenants.create(graph)
    finally:
        await admin.close()
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
        graph_name=graph,
    )
    return client, graph, connector


async def _explain(client: MedullaClient, s: str, p: str, o: str) -> dict[str, Any]:
    answer = await client._send(
        "ExplainFact",
        {
            "request": {
                "subject": f"{NS}{s}",
                "predicate": f"{NS}{p}",
                "object": f"{NS}{o}",
            }
        },
    )
    assert isinstance(answer, dict)
    return answer


async def _count(client: MedullaClient, label: str) -> int:
    return len(await client.nodes.list_by_label(label, 0))


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R921.5")
@pytest.mark.asyncio
async def test_batch_refusals_write_nothing() -> None:
    client, graph, connector = await _graph()
    bare, bare_graph, bare_connector = await _graph(with_ontology=False)
    try:
        fact = _fact("Bob", "hasParent", "Dora", 0, 12, object_class="Woman")
        with pytest.raises(EngineResponseError, match="EXTRACTION_PROVENANCE_MISSING"):
            await _submit(
                client,
                _batch(connector, [fact], header=False)
                | {
                    "extension": {"facts": [{"batch": {"admission": "ontology"}}, fact]}
                },
                "noprov",
            )
        with pytest.raises(EngineResponseError, match="ONTOLOGY_NOT_ADMITTED"):
            await _submit(bare, _batch(bare_connector, [fact]), "noonto")
        for target in (client, bare):
            assert await _count(target, "CandidateClaim") == 0
            assert await _count(target, "RejectedCandidate") == 0
    finally:
        await _close(client, graph)
        await _close(bare, bare_graph)


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R921.6")
@pytest.mark.asyncio
async def test_inverse_and_subclass_entailments_answer_sparql() -> None:
    client, graph, connector = await _graph()
    try:
        receipt = await _submit(
            client,
            _batch(
                connector,
                [_fact("Bob", "hasParent", "Dora", 0, 12, object_class="Woman")],
            ),
            "entail",
        )
        assert receipt.facts.admission.admitted == 1
        assert receipt.facts.admission.entailed >= 1 or (
            receipt.facts.admission.entailments_pending
        )
        # The inverse of the asserted fact is entailed, with the asserted confidence.
        explanation = await _explain(client, "Dora", "hasChild", "Bob")
        assert explanation["status"] == "entailed"
        assert explanation["confidence"] == pytest.approx(0.8)
        result = await client.rdf.sparql(
            f"SELECT ?c WHERE {{ <{NS}Dora> <{NS}hasChild> ?c }}"
        )
        assert f"{NS}Bob" in str(result)
        # The subclass closure types Bob a Person.
        person = await client.rdf.sparql(f"ASK {{ <{NS}Bob> a <{NS}Person> }}")
        assert "true" in str(person).lower()
    finally:
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R921.8")
@pytest.mark.asyncio
async def test_receipt_counts_by_reason_and_rejections_read_back() -> None:
    client, graph, connector = await _graph()
    try:
        receipt = await _submit(
            client,
            _batch(
                connector,
                [
                    _fact("Bob", "hasParent", "Dora", 0, 12, object_class="Woman"),
                    _fact("Bob", "worksAt", "Acme", 13, 25),
                    _fact(
                        "Bob",
                        "age",
                        "old",
                        26,
                        30,
                        object_kind={"kind": "literal", "datatype": XSD_INTEGER},
                    ),
                ],
            ),
            "reasons",
        )
        admission = receipt.facts.admission
        assert admission.admitted == 1
        assert admission.rejected == {"OUT_OF_ONTOLOGY": 1, "DATATYPE_INVALID": 1}
        assert receipt.facts.rejected == 2
        nodes = await client.nodes.list_by_label("RejectedCandidate", 0)
        assert len(nodes) == 2
        codes = set()
        for node_id, *_ in nodes:
            properties = await client.nodes.properties(node_id)
            assert properties is not None
            assert properties["provenance_key"].startswith("doc:family#")
            codes.add(properties["reason_code"])
        assert codes == {"OUT_OF_ONTOLOGY", "DATATYPE_INVALID"}
    finally:
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R921")
@pytest.mark.spec("MEDULLA-INGEST-WORKER-R921.9")
@pytest.mark.asyncio
async def test_only_valid_facts_enter_and_entailments_explain() -> None:
    client, graph, connector = await _graph()
    try:
        await _submit(
            client,
            _batch(
                connector,
                [
                    _fact("Bob", "hasParent", "Dora", 0, 12, object_class="Woman"),
                    _fact("Bob", "worksAt", "Acme", 13, 25),
                ],
            ),
            "hot",
        )
        asserted = await _explain(client, "Bob", "hasParent", "Dora")
        assert asserted["status"] == "asserted"
        assert asserted["sources"][0]["span"] == "0..12"
        entailed = await _explain(client, "Dora", "hasChild", "Bob")
        assert entailed["status"] == "entailed"
        assert entailed["proof"] is not None
        assert entailed["sources"][0]["span"] == "0..12"
        # The out-of-ontology fact never entered the graph as a triple.
        with pytest.raises(EngineResponseError, match="FACT_NOT_FOUND"):
            await _explain(client, "Bob", "worksAt", "Acme")
        with pytest.raises(EngineResponseError, match="INVALID_ARGUMENT"):
            await client._send(
                "ExplainFact",
                {"request": {"subject": "", "predicate": "p", "object": "o"}},
            )
    finally:
        await _close(client, graph)
