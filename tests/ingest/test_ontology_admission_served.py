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
from ontology_pack_support import attach_pack, connect, import_entries, ontology_entry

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

FAMILY = (
    Path(__file__).resolve().parents[1] / "fixtures" / "ontology" / "family.ttl"
).read_text()
ONTOLOGY = FAMILY
_PREFIXES = "\n".join(
    line for line in FAMILY.splitlines() if line.startswith("@prefix")
)
SHAPES = _PREFIXES + "\n" + FAMILY[FAMILY.index("ex:SpouseShape") :]
RDFS_LABEL = "http://www.w3.org/2000/01/rdf-schema#label"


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
    body: dict[str, Any] = {"facts": list(facts)}
    if header:
        body["header"] = {"admission": "ontology", "provenance": PROVENANCE}
    return {
        "connector": connector,
        "kind": "facts",
        "mode": "delta",
        "strict_schema": True,
        "records": [],
        "relationships": [],
        "withdrawals": [],
        "extension": {"facts": body},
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
    if with_ontology:
        # The pack's ontology reaches the graph's dynamic schema sources through
        # the reserved pack attachment (R921.9); IcvConfigure installs the
        # tenant shapes on the same graph.
        await attach_pack(client, connector)
        # The tenant shapes: a person has at most one spouse.
        await client.rdf.icv_configure(SHAPES, mode="record")
    return client, graph, connector


def _values(result: Any) -> list[str]:
    """The first column of a SPARQL result, as strings."""
    return [row[0].value for row in result.rows if row[0] is not None]


async def _iri(client: MedullaClient, label: str) -> str:
    """The IRI of the family member labelled `label` (entity IRIs are hashed).

    The default graph also holds the packs of the tenant, so the class of the
    individual tells it from one that another pack labels alike."""
    result = await client.rdf.sparql(
        f'SELECT DISTINCT ?s WHERE {{ ?s <{RDFS_LABEL}> "{label}" ; a ?class '
        f'FILTER(STRSTARTS(STR(?class), "{NS}")) }}'
    )
    assert result.rows, f"no individual labelled {label}"
    return _values(result)[0]


async def _explain(client: MedullaClient, s: str, p: str, o: str) -> dict[str, Any]:
    answer = await client._send(
        "ExplainFact",
        {
            "request": {
                "subject": await _iri(client, s),
                "predicate": f"{NS}{p}",
                "object": await _iri(client, o),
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
                    "extension": {
                        "facts": {"header": {"admission": "ontology"}, "facts": [fact]}
                    }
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
            f"SELECT ?c WHERE {{ <{await _iri(client, 'Dora')}> <{NS}hasChild> ?c }}"
        )
        assert set(_values(result)) == {await _iri(client, "Bob")}
        # The subclass closure types Bob a Person.
        person = await client.rdf.sparql(
            f"SELECT ?p WHERE {{ <{await _iri(client, 'Bob')}> a <{NS}Person> }}"
        )
        assert person.rows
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


XSD_DATE = "http://www.w3.org/2001/XMLSchema#date"
STORY = (
    "Bob's mother is Dora. Ada married Carl. Bob is 36 years old. "
    "Eve was born on 1990-05-17. Bob likes Eve. Ada married Dan. "
    "Bob is a woman whose mother is Fay. Eve was born soon."
)


def _story_fact(
    sentence: str, subject: str, predicate: str, obj: str, **extra: Any
) -> dict:
    start = STORY.index(sentence)
    fact = _fact(subject, predicate, obj, start, start + len(sentence), **extra)
    fact["evidence"]["source_ref"] = "doc:story"
    return fact


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R921")
@pytest.mark.spec("MEDULLA-INGEST-WORKER-R921.9")
@pytest.mark.asyncio
async def test_only_valid_facts_enter_and_entailments_explain() -> None:
    client, graph, connector = await _graph()
    try:
        await client.nodes.add(
            "doc:story",
            {"type": "Document", "text": STORY, "media_type": "text/plain"},
        )
        facts = [
            # Four valid facts.
            _story_fact(
                "Bob's mother is Dora.",
                "Bob",
                "hasParent",
                "Dora",
                object_class="Woman",
            ),
            _story_fact(
                "Ada married Carl.", "Ada", "marriedTo", "Carl", object_class="Man"
            ),
            _story_fact(
                "Bob is 36 years old.",
                "Bob",
                "age",
                "36",
                object_kind={"kind": "literal", "datatype": XSD_INTEGER},
            ),
            _story_fact(
                "Eve was born on 1990-05-17.",
                "Eve",
                "birthDate",
                "1990-05-17",
                object_kind={"kind": "literal", "datatype": XSD_DATE},
            ),
            # `likes` is not in the ontology.
            _story_fact("Bob likes Eve.", "Bob", "likes", "Eve", object_class="Woman"),
            # A second spouse breaks `sh:maxCount 1`.
            _story_fact(
                "Ada married Dan.", "Ada", "marriedTo", "Dan", object_class="Man"
            ),
            # Bob is already a Man; typing him a Woman contradicts `owl:disjointWith`.
            _story_fact(
                "Bob is a woman whose mother is Fay.",
                "Bob",
                "hasParent",
                "Fay",
                subject_class="Woman",
                object_class="Woman",
            ),
            # `soon` is not an `xsd:date`.
            _story_fact(
                "Eve was born soon.",
                "Eve",
                "birthDate",
                "soon",
                object_kind={"kind": "literal", "datatype": XSD_DATE},
            ),
        ]
        assert len(facts) == 8
        receipt = await _submit(client, _batch(connector, facts), "hot")
        admission = receipt.facts.admission
        assert admission.admitted == 4
        assert receipt.facts.rejected == 4
        assert admission.rejected == {
            "OUT_OF_ONTOLOGY": 1,
            "SHAPE_VIOLATION": 1,
            "INCONSISTENT": 1,
            "DATATYPE_INVALID": 1,
        }
        nodes = await client.nodes.list_by_label("RejectedCandidate", 0)
        assert len(nodes) == 4
        codes: set[str] = set()
        for node_id, *_ in nodes:
            properties = await client.nodes.properties(node_id)
            assert properties is not None
            codes.add(properties["reason_code"])
        assert codes == {
            "OUT_OF_ONTOLOGY",
            "SHAPE_VIOLATION",
            "INCONSISTENT",
            "DATATYPE_INVALID",
        }

        # The entailed `hasChild` and the symmetric `marriedTo` answer SPARQL.
        dora, bob = await _iri(client, "Dora"), await _iri(client, "Bob")
        ada, carl = await _iri(client, "Ada"), await _iri(client, "Carl")
        has_child = await client.rdf.sparql(
            f"SELECT ?c WHERE {{ <{dora}> <{NS}hasChild> ?c }}"
        )
        assert set(_values(has_child)) == {bob}
        married = await client.rdf.sparql(
            f"SELECT ?c WHERE {{ <{carl}> <{NS}marriedTo> ?c }}"
        )
        assert set(_values(married)) == {ada}

        # `ExplainFact` on the entailed `hasChild`: Entailed, a proof whose leaf cites
        # the `hasParent` span, and the premise confidence times the rule confidence.
        span = STORY.index("Bob's mother is Dora.")
        cited = f"{span}..{span + len('Bob' + chr(39) + 's mother is Dora.')}"
        entailed = await _explain(client, "Dora", "hasChild", "Bob")
        assert entailed["status"] == "entailed"
        proof = entailed["proof"]
        assert proof is not None and proof["premises"], proof
        leaf = proof
        while leaf["premises"]:
            leaf = leaf["premises"][0]
        assert leaf["predicate"] == f"<{NS}hasParent>", leaf
        assert [source["span"] for source in entailed["sources"]] == [cited]
        premise_confidence = leaf["confidence"]
        assert premise_confidence == pytest.approx(0.8)
        rule_confidence = proof["confidence"] / premise_confidence
        assert rule_confidence == pytest.approx(1.0)
        assert entailed["confidence"] == pytest.approx(
            premise_confidence * rule_confidence
        )

        asserted = await _explain(client, "Bob", "hasParent", "Dora")
        assert asserted["status"] == "asserted"
        assert asserted["sources"][0]["span"] == cited
        # A rejected fact never entered the graph as a triple.
        with pytest.raises(EngineResponseError, match="FACT_NOT_FOUND"):
            await _explain(client, "Bob", "likes", "Eve")
        with pytest.raises(EngineResponseError, match="INVALID_ARGUMENT"):
            await client._send(
                "ExplainFact",
                {"request": {"subject": "", "predicate": "p", "object": "o"}},
            )
    finally:
        await _close(client, graph)
