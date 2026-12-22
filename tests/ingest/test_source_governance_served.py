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
    _batch,
    _close,
    _connector,
    _ingest_client,
    _submit,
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
    "classification": "internal",
    "access_public": True,
    "access_markings": ["pii"],
}
#: Closed to everybody by its source; the row itself is shared like any other.
CLOSED = {"classification": "internal", "access_public": False}
OPEN = {"classification": "internal", "access_public": True}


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
@pytest.mark.parametrize("governance", [MARKED, CLOSED], ids=["marked", "closed"])
@pytest.mark.asyncio
async def test_only_who_brought_a_record_in_opens_it(
    governance: dict[str, Any],
) -> None:
    """Another ingesting identity neither takes the marking off nor opens the record."""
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
        assert await _documents(system) == before
        # The same identity may bring in a record of its own.
        own = _governed(connector, 3, 2, [_record(connector, "own", OPEN)])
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
        assert "changed" in found["r"].values()
    finally:
        for each in (source, system):
            await each.close()
        await _close(client, graph)
