"""The text pieces of a document are read with the document, and only with it.

An ingest cuts the text of a document into pieces for the retrieval by meaning and by
words. Whoever reads the current document in full reads its pieces
(MEDULLA-IDENTITY-R944).
"""

from __future__ import annotations

import asyncio
import contextlib
import http.server
import json
import threading
import uuid
from collections.abc import Iterator
from typing import Any

import pytest
from conftest import register_commons_agents
from test_native_no_auth_uds_served import uds_server

from medulla.client import EngineResponseError, MedullaClient

from .test_fact_grounding_served import _batch as _facts_batch
from .test_fact_grounding_served import _fact
from .test_no_auth_readers_served import bring_in_the_pack
from .test_source_governance_served import (
    HOLDER,
    SOURCE_RECORD_ID,
    _connect,
    _governed,
    _record,
)
from .test_source_stream_versions_served import (
    STREAM,
    _close,
    _connector,
    _ingest_client,
    _submit,
)


def _text(
    connector: str, text: str, *, name: str = "r", **governance: Any
) -> dict[str, Any]:
    record = _record(connector, name, {"classification": "internal", **governance})
    record["payload"]["text"] = text
    return record


def _for(*readers: str) -> dict[str, Any]:
    return {"access_public": False, "access_read_roles": list(readers)}


async def _told(client: MedullaClient) -> str:
    """The texts of the pieces the client finds and reads."""
    found = await client.graph.atom_context("lighthouse", 2000)
    rows = [
        await client.nodes.properties(node_id)
        for node_id, _ in await client.nodes.list_by_label("KnowledgeAtom", 0)
    ]
    listed = {str(row["text"]) for row in rows if row and "text" in row}
    context = {str(atom["text"]) for atom in found["atoms"]}
    assert context <= listed
    # The text index gives the same pieces, and no row the client does not read.
    ranked = await client.query.uql(
        "MATCH () |> TEXT 'lighthouse' |> LIMIT 50 |> RETURN text"
    )
    # The document is a hit of its own, by the body its record maps.
    pieces = [r for r in ranked["rows"] if r["id"].startswith("knowledge_atom:")]
    for row in ranked["rows"]:
        read = await client.nodes.properties(row["id"])
        assert read and "_redacted" not in read, row["id"]
    texts = {row["texts"]["text"] for row in pieces}
    assert texts == {text for text in listed if "lighthouse" in text.lower()}
    return " ".join(sorted(listed))


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.asyncio
async def test_the_pieces_follow_the_readers_and_the_text_of_the_document() -> None:
    connector = _connector()
    client, graph = await _ingest_client(connector)
    word = uuid.uuid4().hex
    people = [f"usr:first-{word}", f"usr:second-{word}"]
    register_commons_agents(*people, graph=graph)
    first, second = [
        await _connect(graph, {"agent_id": person, "scopes": ["*"]})
        for person in people
    ]
    pages = (
        ("The lighthouse opens at nine.", people[0], (True, False)),
        ("The lighthouse opens at nine.", people[1], (False, True)),
        ("The lighthouse is closed.", people[1], (False, True)),
    )
    try:
        for page, (text, reader, reads) in enumerate(pages, start=2):
            record = _text(connector, text, **_for(reader))
            previous = None if page == 2 else page - 1
            batch = _governed(connector, page, previous, [record])
            await _submit(client, batch, f"page-{page}")
            for one, sees in zip((first, second), reads, strict=True):
                assert await _told(one) == (text if sees else "")
            assert await _told(client) == text
            # The pieces of the version before are gone, not only closed.
            assert len(await client.nodes.list_by_label("KnowledgeAtom", 0)) == 1
        withdrawn = _governed(connector, 5, 4, [])
        withdrawn["withdrawals"] = [
            {"entity": {"stream": STREAM, "record_id": "r"}, "reason": "deleted"}
        ]
        await _submit(client, withdrawn, "withdrawn")
        for one in (first, second, client):
            assert await _told(one) == ""
    finally:
        for one in (first, second):
            await one.close()
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.asyncio
async def test_the_pieces_of_a_marked_document_need_its_marking() -> None:
    """The engine's own identity needs it like everybody else."""
    connector = _connector()
    client, graph = await _ingest_client(connector)
    holder = await _connect(graph, HOLDER)
    text = "The lighthouse keeps a secret."
    marked = _text(connector, text, access_public=False, access_markings=["pii"])
    opened = _text(connector, text, access_public=False)
    try:
        await _submit(client, _governed(connector, 2, None, [opened]), "open")
        assert await _told(client) == text
        await _submit(client, _governed(connector, 3, 2, [marked]), "marked")
        assert await _told(client) == ""
        assert await _told(holder) == text
    finally:
        await holder.close()
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.asyncio
async def test_no_facts_are_kept_of_a_marked_document() -> None:
    connector = _connector()
    client, graph = await _ingest_client(connector)
    holder = await _connect(graph, HOLDER)
    text = "Ada wrote Note G in the lighthouse."

    async def derived() -> set[str]:
        labels = ("DocumentChunk", "DocumentSection", "CandidateClaim", "ChunkFacts")
        return {
            node_id
            for label in (*labels, "DocumentEnrichment", "KnowledgeAtom")
            for node_id, _ in await holder.nodes.list_by_label(label, 0)
            if "chunk" not in (await holder.nodes.properties(node_id) or {})
        }

    def facts(page: int, source: str, **more: Any) -> dict[str, Any]:
        fact = _fact("Ada", "wrote", "Note G", 0, 16)
        fact["evidence"]["source_ref"] = source
        return {**_facts_batch(connector, page, [fact]), **more}

    async def enrich(caller: MedullaClient, document_id: str) -> Any:
        request = {"document_id": document_id, "max_chunk_bytes": 600}
        return await caller._send("EnrichDocument", {"request": request})

    try:
        opened = _text(connector, text, access_public=False)
        await _submit(client, _governed(connector, 2, None, [opened]), "open")
        ((document_id, _),) = await client.nodes.list_by_label("Document", 0)
        assert await derived() == set()
        (chunk_id, *_) = (await enrich(client, document_id))["chunk_ids"]
        before = facts(1, document_id, source_chunk=chunk_id)
        first = await _submit(client, before, "facts")
        assert (first.facts.created, first.facts.marked_document) == (1, 0)
        assert len(await derived()) >= 5

        # The marking takes away what was derived before it.
        marked = _text(connector, text, access_public=False, access_markings=["pii"])
        await _submit(client, _governed(connector, 3, 2, [marked]), "marked")
        assert await derived() == set()

        # Nothing is derived afterwards, and the answer counts it.
        ((piece_id, _),) = await holder.nodes.list_by_label("KnowledgeAtom", 0)
        atom_id = (await holder.nodes.properties(piece_id) or {})["atom_id"]
        sources = (document_id, f"{document_id}#0-16", piece_id, atom_id)
        for page, source in enumerate(sources, start=2):
            later = await _submit(client, facts(page, source), f"later-{page}")
            assert (later.facts.created, later.facts.marked_document) == (0, 1)
        with pytest.raises(EngineResponseError, match="ENRICHMENT_UNAVAILABLE"):
            await enrich(holder, document_id)
        assert await derived() == set()
    finally:
        await holder.close()
        await _close(client, graph)


@contextlib.contextmanager
def _slow_embedder(
    asked: threading.Event, answer: threading.Event
) -> Iterator[dict[str, str]]:
    """An embedding service that answers when told to; yields the engine settings."""

    class Service(http.server.BaseHTTPRequestHandler):
        def do_POST(self) -> None:
            sent = json.loads(self.rfile.read(int(self.headers["content-length"])))
            asked.set()
            answer.wait(20)
            data = [
                {"index": i, "embedding": [1.0, 0.0]} for i in range(len(sent["input"]))
            ]
            body = json.dumps({"data": data}).encode()
            self.send_response(200)
            self.send_header("content-length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_: Any) -> None:
            pass

    service = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Service)
    thread = threading.Thread(target=service.serve_forever, daemon=True)
    thread.start()
    try:
        yield {
            "MEDULLA_EMBEDDING_URL": f"http://127.0.0.1:{service.server_port}",
            "MEDULLA_EMBEDDING_DIMS": "2",
        }
    finally:
        answer.set()
        service.shutdown()
        service.server_close()
        thread.join()


@pytest.mark.no_engine
@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.asyncio
async def test_a_marking_that_comes_while_the_text_is_embedded_wins(tmp_path) -> None:
    connector = _connector()
    text = "Ada wrote Note G in the lighthouse."
    asked, answer = threading.Event(), threading.Event()
    with (
        _slow_embedder(asked, answer) as settings,
        uds_server(tmp_path, extra_env=settings) as path,
    ):
        client = await MedullaClient.connect(auth_mode="none", socket_path=path)
        other = await MedullaClient.connect(auth_mode="none", socket_path=path)
        try:
            await bring_in_the_pack(client, connector)

            async def put(page: int, name: str, **governance: Any) -> str:
                shut = {"access_public": False, **governance}
                record = _text(connector, text, name=name, **shut)
                known = {i for i, _ in await client.nodes.list_by_label("Document", 0)}
                before = None if page == 2 else page - 1
                batch = _governed(connector, page, before, [record])
                await _submit(client, batch, f"page-{page}")
                stored = {i for i, _ in await client.nodes.list_by_label("Document", 0)}
                if "access_markings" in governance:
                    # The row is closed to its sender too, so it is no hit of its label.
                    assert stored < known and len(known - stored) == 1
                    return (known - stored).pop()
                (document_id,) = stored - known
                row = await client.nodes.properties(document_id)
                assert row[SOURCE_RECORD_ID] == name
                return document_id

            async def enrich(document_id: str) -> Any:
                request = {"document_id": document_id, "max_chunk_bytes": 600}
                return await other._send("EnrichDocument", {"request": request})

            async def near() -> set[str]:
                found = await client.graph.semantic_search([1.0, 0.0], 10)
                return {node_id for node_id, _ in found}

            # A marking that comes after the enrichment takes the vector away too.
            answer.set()
            chunks = set((await enrich(await put(2, "first")))["chunk_ids"])
            assert chunks and chunks <= await near()
            await put(3, "first", access_markings=["pii"])
            assert not chunks & await near()

            # A marking that comes during the enrichment refuses it.
            asked.clear()
            answer.clear()
            enriching = asyncio.create_task(enrich(await put(4, "second")))
            assert await asyncio.to_thread(asked.wait, 20)
            await put(5, "second", access_markings=["pii"])
            answer.set()
            with pytest.raises(EngineResponseError, match="ENRICHMENT_UNAVAILABLE"):
                await enriching
            assert await near() == set()
            for label in ("DocumentChunk", "DocumentSection", "DocumentEnrichment"):
                assert await client.nodes.list_by_label(label, 0) == [], label
        finally:
            await other.close()
            await client.close()
