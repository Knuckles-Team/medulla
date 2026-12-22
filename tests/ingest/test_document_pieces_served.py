"""The text pieces of a document are read with the document, and only with it.

An ingest cuts the text of a document into pieces for the retrieval by meaning and by
words. Whoever reads the current document in full reads its pieces
(MEDULLA-IDENTITY-R944).
"""

from __future__ import annotations

import uuid
from typing import Any

import pytest
from conftest import register_commons_agents

from medulla.client import MedullaClient

from .test_source_governance_served import HOLDER, _connect, _governed, _record
from .test_source_stream_versions_served import (
    STREAM,
    _close,
    _connector,
    _ingest_client,
    _submit,
)


def _text(connector: str, text: str, **governance: Any) -> dict[str, Any]:
    record = _record(connector, "r", {"classification": "internal", **governance})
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
