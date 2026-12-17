"""Served ontology modelling: MEDULLA-INGEST-WORKER-R002.11 to R002.17.

The engine draws a stratified sample of a document scope, a proposal is revised by typed
edits, and competency questions run over the sample extraction in the proposal's staging
graph, never in the tenant graph.
"""

from __future__ import annotations

import json
import os
import re
import uuid
from typing import Any

import pytest
from conftest import request_context, tenant_request_context

from medulla.client import EngineResponseError, MedullaClient

from .test_ingest_queue_served import _ingest_depth
from .test_lsh_dedup_served import SOURCE_RECORD_ID
from .test_source_stream_versions_served import (
    STREAM,
    _batch,
    _close,
    _connector,
    _ingest_client,
    _submit,
)

XSD_STRING = "http://www.w3.org/2001/XMLSchema#string"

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
                    # The facts extension is a typed header and facts body (MEDULLA-
                    # INGEST-WORKER-R921.1): a bare array of facts is refused. These
                    # are grounded facts, so the header stays at its Grounded default.
                    "facts": {
                        "header": {"admission": "grounded"},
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
                        ],
                    }
                },
                "provider_checkpoint": {"stream": STREAM, "position": {"facts": n + 1}},
                "expected_previous_checkpoint": None,
            },
            f"doc-{n}",
        )
        ids.append(document_id)
    return ids


async def _sample(
    client: MedullaClient,
    documents: list[str],
    *,
    idempotency_key: str | None = None,
    **extra: Any,
) -> dict[str, Any]:
    answer = await client._send(
        "OntologySample",
        {"request": {"scope": {"document_ids": documents}, **extra}},
        idempotency_key=idempotency_key,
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
        "admission": "ontology",
        "provenance": PROVENANCE,
        "staging": {"sample_id": sample_id, "proposal_id": proposal_id},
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
            "extension": {"facts": {"header": header, "facts": facts}},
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
        # An equal request replays (MEDULLA-INGEST-WORKER-R002.16): the
        # content-derived batch id is bound to the idempotency key of the
        # first commit, so the replay presents the same key — the client's
        # default key is per RPC message, as every other replay test uses.
        replay_key = f"ontology-sample-replay:{uuid.uuid4().hex}"
        sample = await _sample(client, documents, idempotency_key=replay_key)
        assert (
            await _sample(client, documents, idempotency_key=replay_key) == sample
        )  # an equal request replays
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
                            "range": "string",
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


def _markdown(n: int) -> str:
    return f"# Household {n}\n\nAnn{n} works at Acme{n}. Ann{n} married Ben{n}.\n"


async def _markdown_documents(
    client: MedullaClient, connector: str, count: int
) -> list[str]:
    """Ingest `count` Markdown documents through the document path; their node ids."""
    batch = _batch(connector, 2, None, "unused")
    template = batch["records"][0]
    records: list[dict[str, Any]] = []
    for n in range(count):
        digest = await client.blob.store(_markdown(n).encode())
        record = json.loads(json.dumps(template))
        record["record_id"] = f"household-{n}"
        record["provenance"]["source_uri"] = f"demo://household/{n}"
        record["payload"] = {
            "id": n,
            "blob": f"cas:sha256:{digest}",
            "media": "text/markdown",
        }
        records.append(record)
    batch["records"] = records
    await _submit(client, batch, f"households-{uuid.uuid4().hex[:6]}")
    documents: dict[str, str] = {}
    for node_id, _ in await client.nodes.list_by_label("Document", 0):
        properties = await client.nodes.properties(node_id) or {}
        record_id = properties.get(SOURCE_RECORD_ID)
        if record_id and record_id.startswith("household-"):
            documents[record_id] = node_id
    assert len(documents) == count
    return [documents[f"household-{n}"] for n in range(count)]


# The recorded induced proposal: it knows where a person works, not who married.
RECORDED_PROPOSAL = [{"name": "worksAt", "domain": "Person", "datatype": "string"}]


def _recorded_facts(
    units: list[dict[str, Any]], *, married: bool
) -> list[dict[str, Any]]:
    """The recorded extraction of the sampled units: the employer of each household's
    first person, and with `married` who married whom."""
    facts: list[dict[str, Any]] = []
    for unit in units:
        n = int(re.search(r"Ann(\d+)", unit["text"]).group(1))  # type: ignore[union-attr]
        span = {"source_ref": unit["document_id"], "start": 0, "end": len(unit["text"])}
        facts.append(
            {
                "subject": f"Ann{n}",
                "subject_class": "Person",
                "predicate": "worksAt",
                "object": f"Acme{n}",
                "object_kind": {"kind": "literal", "datatype": XSD_STRING},
                "evidence": span,
                "confidence": 0.9,
            }
        )
        if married:
            facts.append(
                {
                    "subject": f"Ann{n}",
                    "subject_class": "Person",
                    "predicate": "marriedTo",
                    "object": f"Ben{n}",
                    "object_class": "Person",
                    "evidence": span,
                    "confidence": 0.9,
                }
            )
    return facts


def _who_married_whom(proposal_id: str) -> dict[str, Any]:
    term = f"proposal:{proposal_id}#marriedTo"
    return _question(f"SELECT ?a ?b WHERE {{ ?a <{term}> ?b }}", qid="who-married-whom")


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R002.17")
@pytest.mark.asyncio
async def test_question_answered_only_after_revision() -> None:
    connector = _connector()
    client, graph = await _ingest_client(connector)
    try:
        documents = await _markdown_documents(client, connector, 20)
        sample = await _sample(client, documents, max_documents=5)
        sampled = {unit["document_id"] for unit in sample["units"]}
        assert len(sampled) == 5 and sampled <= set(documents)

        suffix = uuid.uuid4().hex[:8]
        base_id = f"p-hot-{suffix}"
        await _propose(
            client,
            connector,
            _proposal(base_id, sample["sample_id"], RECORDED_PROPOSAL),
            f"hot-{suffix}",
        )
        await _stage(
            client,
            connector,
            sample["sample_id"],
            base_id,
            _recorded_facts(sample["units"], married=False),
            f"hotbase-{suffix}",
        )
        ask = {"sample_id": sample["sample_id"]}
        before = await client._send(
            "CompetencyCheck",
            {
                "request": {
                    **ask,
                    "proposal_id": base_id,
                    "questions": [_who_married_whom(base_id)],
                }
            },
        )
        verdict = before["results"][0]["verdict"]
        assert verdict["verdict"] == "unanswerable"
        assert any("marriedTo" in term for term in verdict["missing_terms"]), verdict

        revision = await client._send(
            "ProposalRevise",
            {
                "request": {
                    "base_proposal_id": base_id,
                    "edits": [
                        {
                            "edit": "add_property",
                            "name": "marriedTo",
                            "label": "married to",
                            "comment": "The person a person is married to.",
                            "domain": "Person",
                            "range": "Person",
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
            _recorded_facts(sample["units"], married=True),
            f"hotrevised-{suffix}",
        )
        after = await client._send(
            "CompetencyCheck",
            {
                "request": {
                    **ask,
                    "proposal_id": revised_id,
                    "questions": [_who_married_whom(revised_id)],
                }
            },
        )
        answered = after["results"][0]["verdict"]
        assert answered["verdict"] == "answered", answered
        assert answered["evidence"], "an answer cites the spans behind it"
    finally:
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R002.14")
@pytest.mark.asyncio
async def test_staging_follow_up_writes_run_as_the_caller_in_their_tenant() -> None:
    connector = _connector()
    client, graph = await _ingest_client(connector)
    other = None
    staging = None
    try:
        documents = await _markdown_documents(client, connector, 3)
        sample = await _sample(client, documents, max_documents=2)
        suffix = uuid.uuid4().hex[:8]
        proposal_id = f"p-scope-{suffix}"
        await _propose(
            client,
            connector,
            _proposal(proposal_id, sample["sample_id"], RECORDED_PROPOSAL),
            f"scope-{suffix}",
        )
        await _stage(
            client,
            connector,
            sample["sample_id"],
            proposal_id,
            _recorded_facts(sample["units"], married=False),
            f"scopefacts-{suffix}",
        )
        # The staging graph, read as the caller: the proposal node and the sample facts
        # are there, written under the caller's own context.
        name = f"sample:{sample['sample_id'][:16]}:{proposal_id[:16]}"
        staging = await MedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            verified_context=request_context(),
            graph_name=name,
        )
        assert await staging.nodes.properties("staging_ontology") is not None
        provenance = await staging.nodes.list_by_label("FactProvenance", 0)
        assert provenance, "the sample facts committed to the staging graph"
        node = await staging.nodes.properties(provenance[0][0]) or {}
        assert node["tenant"], "every staged fact carries its tenant scope"
        # The staging graph records ICV violations and never refuses them.
        assert isinstance(await staging.rdf.icv_violations(), list)

        # Another tenant reaches neither the sample nor its staging graph.
        other_context = tenant_request_context(f"scope-other-{uuid.uuid4().hex[:8]}")
        other = await MedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            verified_context=other_context,
            graph_name=name,
        )
        with pytest.raises(EngineResponseError, match="AUTH_TENANT_MISMATCH"):
            await other.nodes.list_by_label("FactProvenance", 0)
        with pytest.raises(EngineResponseError, match="AUTH_TENANT_MISMATCH"):
            await other.nodes.add("planted", {"type": "Planted"})
        # Nothing of the sample reached the tenant graph.
        assert not await client.nodes.list_by_label("FactProvenance", 0)
    finally:
        for extra in (other, staging):
            if extra is not None:
                await extra.close()
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R921.4")
@pytest.mark.asyncio
async def test_document_commit_enqueues_no_extraction_while_the_knob_is_off() -> None:
    """`ingest.extract_on_ingest` is false by default: a commit enqueues nothing."""
    connector = _connector()
    client, graph = await _ingest_client(connector)
    try:
        before = (await _ingest_depth(client, "ingest"))["ingest"]["depth"]
        await _markdown_documents(client, connector, 2)
        assert (await _ingest_depth(client, "ingest"))["ingest"]["depth"] == before
    finally:
        await _close(client, graph)
