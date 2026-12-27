"""Served `SourceIngest` record governance: MEDULLA-INGEST-WORKER-R900.5.

A record may carry the payload member `_governance`. The receipt of the batch
counts governed, refused and marked records; a refused record writes nothing.
"""

from __future__ import annotations

import os
import uuid
from typing import Any

import pytest
from conftest import register_commons_agents, request_context

from medulla.client import EngineResponseError, MedullaClient

from .test_source_stream_versions_served import (
    STREAM,
    _batch,
    _close,
    _connector,
    _declaration,
    _ingest_client,
    _submit,
    connect,
    import_entries,
)

# The core provenance predicate every ingested record carries
# (MEDULLA-INGEST-WORKER-R003.19), under the one ontology IRI base.
SOURCE_RECORD_ID = "https://knuckles-team.github.io/ontology/core#sourceRecordId"


def _governed(connector: str, page: int, previous: int | None, records: list) -> dict:
    batch = _batch(connector, page, previous, "unused")
    batch["records"] = records
    return batch


def _record(connector: str, record_id: str, governance: dict | None) -> dict:
    base = _batch(connector, 1, None, record_id)["records"][0]
    # The class is `Document`, so the record carries the mapped body text too
    # (MEDULLA-INGEST-WORKER-R003.8): a document record without text quarantines.
    payload: dict[str, Any] = {
        "id": record_id,
        "name": record_id,
        "text": f"The record {record_id}.",
    }
    if governance is not None:
        payload["_governance"] = governance
    return {**base, "record_id": record_id, "payload": payload}


HOLDER: dict[str, Any] = {"scopes": ["*", "marking:pii"]}


async def _connect(graph: str, person: dict[str, Any]) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(**person),
        graph_name=graph,
    )


async def _documents(client: MedullaClient) -> dict[str, dict[str, Any]]:
    """The records of the graph the client reads, by their source id."""
    found = {}
    for node_id, _ in await client.nodes.list_by_label("Document", 0):
        props = await client.nodes.properties(node_id)
        if props:
            found[str(props.get(SOURCE_RECORD_ID))] = props
    return found


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R900.5")
@pytest.mark.asyncio
async def test_receipt_counts_governed_refused_marked() -> None:
    connector = _connector()
    client, graph = await _ingest_client(connector)
    try:
        batch = _governed(
            connector,
            2,
            None,
            [
                _record(
                    connector,
                    "marked",
                    {
                        "classification": "restricted",
                        "access_public": False,
                        "access_markings": ["pii"],
                        "access_read_roles": ["audit"],
                    },
                ),
                _record(
                    connector,
                    "internal",
                    {"classification": "internal", "access_public": False},
                ),
                # classification and the public flag disagree: refused.
                _record(
                    connector,
                    "conflict",
                    {"classification": "restricted", "access_public": True},
                ),
                _record(connector, "ungoverned", None),
            ],
        )
        receipt = await _submit(client, batch, "governance")
        assert receipt.governance.governed == 3
        assert receipt.governance.refused == 1
        assert receipt.governance.marked == 1
        # The refused record wrote nothing; the other three are admitted.
        assert receipt.affected_count == 3
        assert len(receipt.raw_admissions) == 3
    finally:
        await _close(client, graph)


def _too_many(entries: int) -> dict[str, Any]:
    return {
        "classification": "internal",
        "access_public": False,
        "access_read_roles": [f"role:{n:04}" for n in range(entries)],
    }


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R900.7")
@pytest.mark.asyncio
async def test_a_batch_with_a_refused_record_says_so_and_lists_it() -> None:
    connector = _connector()
    client, graph = await _ingest_client(connector)
    try:
        batch = _governed(
            connector,
            2,
            None,
            [
                _record(connector, "good", OPEN),
                _record(connector, "over", _too_many(257)),
            ],
        )
        for disposition in ("committed_with_refusals", "replayed"):
            receipt = await _submit(client, batch, "over")
            assert receipt.disposition.value == disposition
            [refused] = receipt.refused_records
            assert (refused.stream, refused.record_id) == (STREAM, "over")
            assert refused.code == "SOURCE_GOVERNANCE_INVALID"
            assert refused.limit is not None
            assert refused.limit.model_dump() == {
                "field": "access_read_roles",
                "sent": 257,
                "allowed": 256,
                "setting": "ingest.governance_set_entries",
            }
        assert set(await _documents(client)) == {"good"}
    finally:
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R900.7")
@pytest.mark.asyncio
async def test_a_waiting_writer_is_refused_with_the_record_and_the_limit() -> None:
    connector = _connector()
    client, graph = await _ingest_client(connector)
    try:
        batch = _governed(
            connector,
            2,
            None,
            [
                _record(connector, "good", OPEN),
                _record(connector, "over", _too_many(257)),
            ],
        )
        batch["on_refused_record"] = "refuse_batch"
        with pytest.raises((EngineResponseError, AssertionError)) as refused:
            await _submit(client, batch, "waiting")
        for part in (
            "SOURCE_GOVERNANCE_INVALID",
            "over",
            "access_read_roles",
            "257",
            "ingest.governance_set_entries allows 256",
        ):
            assert part in str(refused.value)
        assert await _documents(client) == {}
        # The stream stands where it was: the corrected batch lands as its first.
        batch["records"][1] = _record(connector, "over", _too_many(256))
        receipt = await _submit(client, batch, "corrected")
        assert receipt.disposition.value == "committed"
        assert receipt.refused_records == []
        assert len(receipt.raw_admissions) == 2
    finally:
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R900.3")
@pytest.mark.asyncio
async def test_policy_and_access_exist_with_the_node() -> None:
    """The governance member is parsed before the node is built, so the node
    exists with its access properties in the committed batch: a reader sees the
    node and its policy together or neither."""
    connector = _connector()
    client, graph = await _ingest_client(connector)
    try:
        record = _record(
            connector,
            "governed",
            {
                "classification": "restricted",
                "access_public": False,
                "access_markings": ["pii"],
                "access_read_roles": ["audit"],
            },
        )
        conflict = _record(
            connector,
            "conflict",
            {"classification": "restricted", "access_public": True},
        )
        receipt = await _submit(
            client, _governed(connector, 3, None, [record, conflict]), "gov-node"
        )
        assert receipt.committed_graph_version > 0
        assert receipt.governance.refused == 1
        # The record is marked, so its content needs the marking.
        holder = await _connect(graph, HOLDER)
        try:
            found = await _documents(holder)
        finally:
            await holder.close()
        # The governed record is readable with its access properties; the
        # record whose governance was refused left no node at all.
        assert "conflict" not in found
        props = found["governed"]
        assert props["source_access_public"] is False
        assert props["source_access_read_roles"] == ["audit"]
        assert props["source_access_markings"] == ["pii"]
    finally:
        await _close(client, graph)


MARKED = {
    "classification": "public",
    "access_public": True,
    "access_markings": ["pii"],
}
#: Closed to everybody by its source; the row itself is shared like any other.
CLOSED = {"classification": "internal", "access_public": False}
OPEN = {"classification": "public", "access_public": True}


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.asyncio
async def test_a_source_takes_back_the_marking_it_sent() -> None:
    """The record sent again without the marking is read without it."""
    connector = _connector()
    client, graph = await _ingest_client(connector)
    try:
        first = _governed(connector, 2, None, [_record(connector, "r", MARKED)])
        await _submit(client, first, "marked")
        assert "r" not in await _documents(client)
        again = _governed(connector, 3, 2, [_record(connector, "r", OPEN)])
        await _submit(client, again, "open")
        assert (await _documents(client))["r"]["source_access_markings"] == []
    finally:
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.parametrize(
    "governance", [None, MARKED, CLOSED], ids=["plain", "marked", "closed"]
)
@pytest.mark.asyncio
async def test_only_who_brought_a_record_in_opens_it(
    governance: dict[str, Any] | None,
) -> None:
    """Another ingesting identity neither replaces, opens nor withdraws the record."""
    connector = _connector()
    client, graph = await _ingest_client(connector)
    word = uuid.uuid4().hex
    first, other = f"usr:first-{word}", f"usr:other-{word}"
    register_commons_agents(first, other, graph=graph)
    keeper = await _connect(graph, {"agent_id": first, **HOLDER})
    intruder = await _connect(graph, {"agent_id": other, **HOLDER})
    system = await _connect(graph, HOLDER)
    try:
        batch = _governed(connector, 2, None, [_record(connector, "r", governance)])
        await _submit(keeper, batch, "keeper")
        before = await _documents(system)
        assert "r" in before
        opened = _governed(connector, 3, 2, [_record(connector, "r", OPEN)])
        with pytest.raises((EngineResponseError, AssertionError)):
            await _submit(intruder, opened, "intruder")
        withdrawn = _governed(connector, 3, 2, [])
        withdrawn["withdrawals"] = [
            {"entity": {"stream": STREAM, "record_id": "r"}, "reason": "deleted"}
        ]
        with pytest.raises((EngineResponseError, AssertionError)):
            await _submit(intruder, withdrawn, "withdrawal")
        assert await _documents(system) == before
        # The same identity brings in a record of its own, by a source of its own: the
        # position of a stream is moved by the identity that began it.
        second = _connector()
        admin = await connect()
        try:
            await import_entries(admin, second, [_declaration(second)])
        finally:
            await admin.close()
        own = _governed(second, 2, None, [_record(second, "own", OPEN)])
        await _submit(intruder, own, "own")
        assert "own" in await _documents(system)
    finally:
        for each in (keeper, intruder, system):
            await each.close()
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.parametrize("governance", [None, OPEN, MARKED, CLOSED])
@pytest.mark.asyncio
async def test_an_ordinary_identity_sends_its_records_again(
    governance: dict[str, Any] | None,
) -> None:
    """A connector is seldom the system identity; its next page must still land."""
    connector = _connector()
    client, graph = await _ingest_client(connector)
    agent = f"usr:connector-{uuid.uuid4().hex}"
    register_commons_agents(agent, graph=graph)
    source = await _connect(graph, {"agent_id": agent, "scopes": ["*"]})
    system = await _connect(graph, HOLDER)
    try:
        first = _governed(connector, 2, None, [_record(connector, "r", governance)])
        await _submit(source, first, "first")
        changed = _record(connector, "r", governance)
        changed["payload"]["name"] = "changed"
        page = [changed, _record(connector, "new", governance)]
        await _submit(source, _governed(connector, 3, 2, page), "second")
        found = await _documents(system)
        assert {"r", "new"} <= set(found)
        assert "changed" in (found["r"] or {}).values()
    finally:
        for each in (source, system):
            await each.close()
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.asyncio
async def test_two_connectors_may_use_the_same_record_id() -> None:
    """A record belongs to its connector, so the id of another one is no conflict."""
    one, two = _connector(), _connector()
    client, graph = await _ingest_client(one)
    other, other_graph = await _ingest_client(two)
    word = uuid.uuid4().hex
    agents = [f"usr:one-{word}", f"usr:two-{word}"]
    register_commons_agents(*agents, graph=graph)
    sources = [
        await _connect(graph, {"agent_id": agent, "scopes": ["*"]}) for agent in agents
    ]
    try:
        for page, previous in ((2, None), (3, 2)):
            for connector, source in zip((one, two), sources, strict=True):
                record = _record(connector, "same", CLOSED)
                record["payload"]["name"] = f"{connector} {page}"
                batch = _governed(connector, page, previous, [record])
                await _submit(source, batch, f"{connector}-{page}")
        stored = []
        for node_id, _ in await client.nodes.list_by_label("Document", 0):
            stored.append(await client.nodes.properties(node_id))
        assert len(stored) == 2
        for connector in (one, two):
            assert any(f"{connector} 3" in (row or {}).values() for row in stored)
    finally:
        for source in sources:
            await source.close()
        await _close(other, other_graph)
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.asyncio
async def test_no_ordinary_write_names_who_brought_a_record_in() -> None:
    """The name is the right to send the record again, so only an ingest gives it."""
    connector = _connector()
    client, graph = await _ingest_client(connector)
    agent = f"usr:writer-{uuid.uuid4().hex}"
    register_commons_agents(agent, graph=graph)
    writer = await _connect(graph, {"agent_id": agent, "scopes": ["*"]})
    named = {"type": "Note", "_brought_in_by": agent}
    try:
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            await writer.nodes.add("planted", named)
        await writer.nodes.add("note", {"type": "Note"})
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            await writer.nodes.add("note", named)
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            await writer.nodes.compare_and_set("note", {}, {"_brought_in_by": agent})
        assert not await client.nodes.has("planted")
        assert "_brought_in_by" not in (await client.nodes.properties("note") or {})
        # What a source sends under that name is refused: the mapping selects no such
        # field.
        record = _record(connector, "r", CLOSED)
        record["payload"]["_brought_in_by"] = "usr:somebody"
        with pytest.raises(EngineResponseError, match="SOURCE_SCHEMA_FIELD_UNKNOWN"):
            await _submit(writer, _governed(connector, 2, None, [record]), "named")
        assert await _documents(client) == {}
        del record["payload"]["_brought_in_by"]
        await _submit(writer, _governed(connector, 2, None, [record]), "plain")
        assert (await _documents(client))["r"]["_brought_in_by"] == agent
    finally:
        await writer.close()
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.asyncio
async def test_nobody_puts_himself_into_a_source_group() -> None:
    """A group opens what a source closed, so only an ingest names its members."""
    connector = _connector()
    client, graph = await _ingest_client(connector)
    group, person = f"team-{uuid.uuid4().hex}", f"usr:member-{uuid.uuid4().hex}"
    register_commons_agents(person, graph=graph)
    reader = await _connect(graph, {"agent_id": person, "scopes": ["*"]})
    closed = {**CLOSED, "access_read_roles": [f"group:{group}"]}
    planted = {"type": "SourceGroup", "group_id": group, "members": [person]}
    try:
        batch = _governed(connector, 2, None, [_record(connector, "r", closed)])
        await _submit(client, batch, "closed")
        assert "r" in await _documents(client)
        assert "r" not in await _documents(reader)
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            await reader.nodes.add("source_group:planted", planted)
        assert "r" not in await _documents(reader)
    finally:
        await reader.close()
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.asyncio
async def test_a_shared_record_stays_shared_when_its_source_sends_it_again() -> None:
    connector = _connector()
    client, graph = await _ingest_client(connector)
    word = uuid.uuid4().hex
    agent, person = f"usr:source-{word}", f"usr:reader-{word}"
    register_commons_agents(agent, person, graph=graph)
    source = await _connect(graph, {"agent_id": agent, "scopes": ["*"]})
    reader = await _connect(graph, {"agent_id": person, "scopes": ["*"]})
    record = _record(connector, "r", None)
    try:
        await _submit(source, _governed(connector, 2, None, [record]), "first")
        assert "r" not in await _documents(reader)
        [(node_id, _)] = await client.nodes.list_by_label("Document", 0)
        await client.nodes.compare_and_set(node_id, {}, {"_shared_scope": "org"})
        assert "r" in await _documents(reader)
        await _submit(source, _governed(connector, 3, 2, [record]), "again")
        assert "r" in await _documents(reader)
    finally:
        for each in (source, reader):
            await each.close()
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.asyncio
async def test_the_same_record_with_other_readers_changes_who_reads_it() -> None:
    """The content is the same; the list that came last alone decides."""
    connector = _connector()
    client, graph = await _ingest_client(connector)
    word = uuid.uuid4().hex
    people = [f"usr:one-{word}", f"usr:two-{word}"]
    register_commons_agents(*people, graph=graph)
    one, two = [
        await _connect(graph, {"agent_id": who, "scopes": ["*"]}) for who in people
    ]
    pages = [([people[0]], (True, False)), ([people[1]], (False, True))]
    pages += [(people, (True, True)), ([], (False, False))]
    try:
        for page, (readers, seen) in enumerate(pages, start=2):
            record = _record(connector, "r", {**CLOSED, "access_read_roles": readers})
            previous = None if page == 2 else page - 1
            batch = _governed(connector, page, previous, [record])
            await _submit(client, batch, f"page-{page}")
            found = tuple(["r" in await _documents(each) for each in (one, two)])
            assert found == seen, readers
    finally:
        for each in (one, two):
            await each.close()
        await _close(client, graph)
