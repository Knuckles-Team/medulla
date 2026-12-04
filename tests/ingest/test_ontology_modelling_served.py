"""Served ontology modelling: MEDULLA-INGEST-WORKER-R002.11 to R002.17.

The engine draws a stratified sample of a document scope, a proposal is revised by typed
edits, and competency questions run over the sample extraction in the proposal's staging
graph, never in the tenant graph.
"""

from __future__ import annotations

import uuid
from typing import Any

import pytest

from medulla.client import EngineResponseError, MedullaClient

from .test_source_stream_versions_served import (
    STREAM,
    _close,
    _connector,
    _ingest_client,
    _submit,
)

PROVENANCE = {
    "extractor": "suite",
    "model_id": "model",
    "model_revision": "1",
    "prompt_digest": "a" * 64,
    "slice_digest": "b" * 64,
}
TEXT = "Ada works at Acme. Bob lives in Paris."


async def _documents(client: MedullaClient, connector: str, count: int) -> list[str]:
    """`count` documents, each holding one atom (a grounded fact over its span)."""
    ids: list[str] = []
    for n in range(count):
        document_id = f"doc:model-{uuid.uuid4().hex[:8]}-{n}"
        await client.nodes.add(
            document_id,
            {"type": "Document", "text": TEXT, "media_type": "text/plain"},
        )
        await _submit(
            client,
            {
                "connector": connector,
                "kind": "facts",
                "mode": "delta",
                "strict_schema": True,
                "records": [],
                "relationships": [],
                "withdrawals": [],
                "extension": {
                    "facts": [
                        {
                            "subject": "Ada",
                            "predicate": "worksAt",
                            "object": "Acme",
                            "evidence": {
                                "source_ref": document_id,
                                "start": 0,
                                "end": 18,
                            },
                            "confidence": 0.9,
                        }
                    ]
                },
                "provider_checkpoint": {"stream": STREAM, "position": {"facts": n + 1}},
                "expected_previous_checkpoint": None,
            },
            f"doc-{n}",
        )
        ids.append(document_id)
    return ids


async def _sample(
    client: MedullaClient, documents: list[str], **extra: Any
) -> dict[str, Any]:
    answer = await client._send(
        "OntologySample",
        {"request": {"scope": {"document_ids": documents}, **extra}},
    )
    assert isinstance(answer, dict)
    return answer


def _proposal(proposal_id: str, sample_id: str | None, properties: list[dict]) -> dict:
    submission: dict[str, Any] = {
        "proposal": {
            "proposal_id": proposal_id,
            "classes": [
                {"name": "Person", "properties": [p["name"] for p in properties]}
            ],
            "properties": properties,
            "provenance": {"source_ref": "worker", "induced_by": "model"},
        },
        "observed_terms": [p["name"] for p in properties],
    }
    if sample_id is not None:
        submission["sample_id"] = sample_id
    return submission


async def _propose(
    client: MedullaClient, connector: str, submission: dict, key: str
) -> None:
    await _submit(
        client,
        {
            "connector": connector,
            "kind": "proposals",
            "mode": "delta",
            "strict_schema": True,
            "records": [],
            "provider_checkpoint": {"stream": STREAM, "position": {"page": key}},
            "extension": {"proposals": [submission]},
        },
        key,
    )


async def _stage(
    client: MedullaClient,
    connector: str,
    sample_id: str,
    proposal_id: str,
    facts: list[dict[str, Any]],
    key: str,
) -> None:
    header = {
        "batch": {
            "admission": "ontology",
            "provenance": PROVENANCE,
            "staging": {"sample_id": sample_id, "proposal_id": proposal_id},
        }
    }
    await _submit(
        client,
        {
            "connector": connector,
            "kind": "facts",
            "mode": "delta",
            "strict_schema": True,
            "records": [],
            "relationships": [],
            "withdrawals": [],
            "extension": {"facts": [header, *facts]},
            "provider_checkpoint": {"stream": STREAM, "position": {"stage": key}},
            "expected_previous_checkpoint": None,
        },
        key,
    )


def _works_at(source: str) -> dict[str, Any]:
    return {
        "subject": "Ada",
        "subject_class": "Person",
        "predicate": "worksAt",
        "object": "Acme",
        "object_kind": {
            "kind": "literal",
            "datatype": "http://www.w3.org/2001/XMLSchema#string",
        },
        "evidence": {"source_ref": source, "start": 0, "end": 18},
        "confidence": 0.9,
    }


def _question(sparql: str, qid: str = "q1") -> dict[str, Any]:
    return {"id": qid, "text": qid, "sparql": sparql, "expect": {"expect": "non_empty"}}


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R002.14")
@pytest.mark.asyncio
async def test_staging_facts_never_reach_the_tenant_graph() -> None:
    connector = _connector()
    client, graph = await _ingest_client(connector)
    try:
        documents = await _documents(client, connector, 2)
        sample = await _sample(client, documents)
        suffix = uuid.uuid4().hex[:8]
        proposal_id = f"p-stage-{suffix}"
        await _propose(
            client,
            connector,
            _proposal(
                proposal_id,
                sample["sample_id"],
                [{"name": "worksAt", "domain": "Person", "datatype": "string"}],
            ),
            f"stage-{suffix}",
        )
        before = len(await client.nodes.list_by_label("FactProvenance", 0))
        await _stage(
            client,
            connector,
            sample["sample_id"],
            proposal_id,
            [_works_at(documents[0])],
            f"stagefacts-{suffix}",
        )
        assert len(await client.nodes.list_by_label("FactProvenance", 0)) == before
        stored = await client.nodes.properties(f"ontology_proposal:{proposal_id}")
        assert stored is not None and stored["sample_id"] == sample["sample_id"]
    finally:
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R002.15")
@pytest.mark.asyncio
async def test_each_modelling_refusal_names_its_code() -> None:
    connector = _connector()
    client, graph = await _ingest_client(connector)
    try:
        with pytest.raises(EngineResponseError, match="INVALID_ARGUMENT"):
            await client._send(
                "OntologySample", {"request": {"scope": {"document_ids": []}}}
            )
        with pytest.raises(EngineResponseError, match="SAMPLE_SCOPE_EMPTY"):
            await _sample(client, ["doc:does-not-exist"])
        with pytest.raises(EngineResponseError, match="PROPOSAL_UNKNOWN"):
            await client._send(
                "ProposalRevise",
                {
                    "request": {
                        "base_proposal_id": "nope",
                        "edits": [{"edit": "remove", "name": "x"}],
                    }
                },
            )
        with pytest.raises(EngineResponseError, match="PROPOSAL_UNKNOWN"):
            await client._send(
                "CompetencyCheck",
                {
                    "request": {
                        "proposal_id": "nope",
                        "sample_id": "nope",
                        "questions": [_question("SELECT ?s WHERE { ?s ?p ?o }")],
                    }
                },
            )
        with pytest.raises(EngineResponseError, match="SAMPLE_UNKNOWN"):
            await _propose(
                client,
                connector,
                _proposal("p-nosample", "no-such-sample", []),
                "nosample",
            )
    finally:
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R002.16")
@pytest.mark.asyncio
async def test_verdicts_replay_and_revision_chain_reads() -> None:
    connector = _connector()
    client, graph = await _ingest_client(connector)
    try:
        documents = await _documents(client, connector, 1)
        sample = await _sample(client, documents)
        assert await _sample(client, documents) == sample  # an equal request replays
        suffix = uuid.uuid4().hex[:8]
        base_id = f"p-base-{suffix}"
        await _propose(
            client,
            connector,
            _proposal(
                base_id,
                sample["sample_id"],
                [{"name": "worksAt", "domain": "Person", "datatype": "string"}],
            ),
            f"base-{suffix}",
        )
        revision = await client._send(
            "ProposalRevise",
            {
                "request": {
                    "base_proposal_id": base_id,
                    "edits": [
                        {
                            "edit": "add_property",
                            "name": "livesIn",
                            "label": "lives in",
                            "comment": "Where a person lives.",
                            "domain": "Person",
                            "datatype": "string",
                        }
                    ],
                    "rationale": "the sample mentions residences",
                }
            },
        )
        assert revision["base_proposal_id"] == base_id
        assert revision["state"] in {"draft", "admitted"}
        node = await client.nodes.properties(
            f"ontology_proposal:{revision['proposal_id']}"
        )
        assert node is not None
        assert node["revises"] == base_id
        assert node["rationale"] == "the sample mentions residences"
        # The base is never edited.
        base = await client.nodes.properties(f"ontology_proposal:{base_id}")
        assert base is not None and base["state"] == "admitted"

        question = _question("SELECT ?s WHERE { ?s ?p ?o }")
        request = {
            "proposal_id": base_id,
            "sample_id": sample["sample_id"],
            "questions": [question],
        }
        first = await client._send("CompetencyCheck", {"request": request})
        again = await client._send("CompetencyCheck", {"request": request})
        assert first == again
        stored = await client.nodes.properties(f"ontology_proposal:{base_id}")
        assert stored is not None
        assert sample["sample_id"] in stored["cq_results"]
    finally:
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R002.17")
@pytest.mark.asyncio
async def test_question_answered_only_after_revision() -> None:
    connector = _connector()
    client, graph = await _ingest_client(connector)
    try:
        documents = await _documents(client, connector, 1)
        sample = await _sample(client, documents)
        suffix = uuid.uuid4().hex[:8]
        base_id = f"p-hot-{suffix}"
        await _propose(
            client,
            connector,
            _proposal(
                base_id,
                sample["sample_id"],
                [{"name": "livesIn", "domain": "Person", "datatype": "string"}],
            ),
            f"hot-{suffix}",
        )
        sparql = "SELECT ?s WHERE { ?s ?p ?o . FILTER(CONTAINS(STR(?p), 'worksAt')) }"
        ask = {
            "proposal_id": base_id,
            "sample_id": sample["sample_id"],
            "questions": [_question(sparql)],
        }
        before = await client._send("CompetencyCheck", {"request": ask})
        assert before["results"][0]["verdict"]["verdict"] == "unanswerable"

        revision = await client._send(
            "ProposalRevise",
            {
                "request": {
                    "base_proposal_id": base_id,
                    "edits": [
                        {
                            "edit": "add_property",
                            "name": "worksAt",
                            "label": "works at",
                            "comment": "The employer of a person.",
                            "domain": "Person",
                            "datatype": "string",
                        }
                    ],
                }
            },
        )
        revised_id = revision["proposal_id"]
        await _stage(
            client,
            connector,
            sample["sample_id"],
            revised_id,
            [_works_at(documents[0])],
            f"hotfacts-{suffix}",
        )
        after = await client._send(
            "CompetencyCheck", {"request": {**ask, "proposal_id": revised_id}}
        )
        verdict = after["results"][0]["verdict"]
        assert verdict["verdict"] == "answered"
        assert verdict["evidence"], "an answer cites the spans behind it"
    finally:
        await _close(client, graph)
