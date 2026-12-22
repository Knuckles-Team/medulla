"""Served source permission sync (MEDULLA-INGEST-WORKER-R902.3, MEDULLA-IDENTITY-R706).

A `groups` batch replaces the member set of one source group without touching any
record. The read gate expands the `group:<id>` references of a record's read roles
through those member sets, so a member removed by a groups batch is denied on the
next read.
"""

from __future__ import annotations

import os
import time
import uuid

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    register_commons_agents,
    request_context,
)

from medulla.client import EngineResponseError, MedullaClient, SyncMedullaClient

from .test_source_governance_served import (
    CLOSED,
    _connect,
    _documents,
    _governed,
    _record,
)
from .test_source_stream_versions_served import (
    STREAM,
    _close,
    _connector,
    _declaration,
    _ingest_client,
    _submit,
    connect,
    import_entries,
)

MEMBER = "usr:carol"
OUTSIDER = "usr:dave"
GROUP = "eng"
CONNECTOR_ROLE = "suite:permission-sync-connector"


def _groups_batch(connector: str, page: int, members: list[str]) -> dict:
    return {
        "connector": connector,
        "kind": "groups",
        "mode": "delta",
        "strict_schema": True,
        "records": [],
        "relationships": [],
        "withdrawals": [],
        "extension": {
            "groups": [
                {
                    "source": connector,
                    "group_id": GROUP,
                    "members": members,
                    "synced_at": int(time.time() * 1000),
                }
            ]
        },
        "provider_checkpoint": {"stream": STREAM, "position": {"permissions": page}},
        "expected_previous_checkpoint": None,
    }


def _reader(principal: str, graph: str) -> SyncMedullaClient:
    context = request_context(agent_id=principal, principal=principal)
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=context,
        graph_name=graph,
    )


def _grant_graph_read(graph: str) -> None:
    """Give both readers graph-level Read, so only the record's read gate decides."""
    admin = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    # A role the test signer may assign (conftest TEST_SIGNER_ALLOWED_ROLES).
    role = "commons-access"
    try:
        try:
            admin.rbac.add_role(role)
        except EngineResponseError:
            pass  # another case on this engine already created it
        admin.rbac.add_grant(role, {"Graph": graph}, "Read")
        for principal in (MEMBER, OUTSIDER):
            admin.consensus.register_identity(
                principal,
                "Agent",
                ["team:test"],
                [role],
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
    finally:
        admin.close()


async def _connector_client(connector: str, graph: str) -> MedullaClient:
    """A client acting as the connector itself: its writes are its own, not System's."""
    principal = f"connector:{connector}"
    admin = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        try:
            admin.rbac.add_role(CONNECTOR_ROLE)
        except EngineResponseError:
            pass  # another case on this engine already created it
        admin.rbac.add_grant(CONNECTOR_ROLE, {"Graph": graph}, "Read")
        admin.rbac.add_grant(CONNECTOR_ROLE, {"Graph": graph}, "Write")
        admin.consensus.register_identity(
            principal,
            "Agent",
            ["team:test"],
            [CONNECTOR_ROLE],
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
    finally:
        admin.close()
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(agent_id=principal, principal=principal),
        graph_name=graph,
    )


def _visible_source_ids(principal: str, graph: str) -> list[str]:
    client = _reader(principal, graph)
    try:
        rows = client.query.uql("MATCH (:Document)").get("rows", [])
        return [row["id"] for row in rows if str(row["id"]).startswith("source:")]
    finally:
        client.close()


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R902.3")
@pytest.mark.spec("MEDULLA-IDENTITY-R706")
@pytest.mark.asyncio
async def test_group_change_applies_without_rewrite() -> None:
    connector = _connector()
    owner, graph = await _ingest_client(connector)
    client = await _connector_client(connector, graph)
    try:
        records = _governed(
            connector,
            2,
            None,
            [
                _record(
                    connector,
                    "guarded",
                    {
                        "classification": "internal",
                        "access_public": False,
                        "access_read_roles": [f"group:{GROUP}"],
                    },
                )
            ],
        )
        await _submit(client, records, "records")
        _grant_graph_read(graph)

        # A groups batch writes the member set and nothing else.
        added = await _submit(client, _groups_batch(connector, 1, [MEMBER]), "groups")
        assert added.affected_count == 1
        assert len(added.raw_admissions) == 0
        assert _visible_source_ids(MEMBER, graph), "a group member reads the record"
        assert not _visible_source_ids(OUTSIDER, graph), "a non-member is denied"

        # Deleting the member through a groups batch denies the next read; the
        # record node is never rewritten.
        removed = await _submit(client, _groups_batch(connector, 2, []), "groups")
        assert removed.affected_count == 1
        assert len(removed.raw_admissions) == 0
        assert not _visible_source_ids(MEMBER, graph), "the removed member is denied"
    finally:
        await client.close()
        await _close(owner, graph)


def _access_batch(connector: str, page: int, record_id: str, synced_at: int) -> dict:
    return {
        "connector": connector,
        "kind": "access",
        "mode": "delta",
        "strict_schema": True,
        "records": [],
        "relationships": [],
        "withdrawals": [],
        "extension": {
            "access": [
                {
                    "source": connector,
                    "record_ref": record_id,
                    "access_public": False,
                    "read_principals": [MEMBER],
                    "read_groups": [],
                    "synced_at": synced_at,
                }
            ]
        },
        "provider_checkpoint": {"stream": STREAM, "position": {"permissions": page}},
        "expected_previous_checkpoint": None,
    }


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R902.5")
@pytest.mark.spec("MEDULLA-IDENTITY-R706")
@pytest.mark.asyncio
async def test_stale_restricted_record_fails_closed() -> None:
    connector = _connector()
    owner, graph = await _ingest_client(connector)
    client = await _connector_client(connector, graph)
    try:
        records = _governed(
            connector,
            2,
            None,
            [
                _record(
                    connector,
                    "guarded",
                    {
                        "classification": "restricted",
                        "access_public": False,
                        "access_read_roles": [MEMBER],
                    },
                )
            ],
        )
        await _submit(client, records, "records")
        _grant_graph_read(graph)

        now_ms = int(time.time() * 1000)
        two_hours_ms = 2 * 3_600 * 1_000
        fresh = await _submit(
            client, _access_batch(connector, 1, "guarded", now_ms), "fresh"
        )
        assert fresh.access is not None
        assert (fresh.access.updated, fresh.access.refused, fresh.access.stale) == (
            1,
            0,
            0,
        )
        assert _visible_source_ids(MEMBER, graph), "a freshly synced record is read"

        # The same record synced past the bound (knob `ingest.acl_stale_after_s`,
        # default one hour) is restricted and stale: the read gate fails closed.
        aged = await _submit(
            client,
            _access_batch(connector, 2, "guarded", now_ms - two_hours_ms),
            "aged",
        )
        assert aged.access is not None and aged.access.stale == 0
        assert not _visible_source_ids(MEMBER, graph), (
            "a stale restricted record is denied"
        )

        # The next batch counts the record as stale, and a fresh sync restores the read.
        renewed = await _submit(
            client, _access_batch(connector, 3, "guarded", now_ms), "renewed"
        )
        assert renewed.access is not None and renewed.access.stale == 1
        assert _visible_source_ids(MEMBER, graph), "a renewed sync reads again"
    finally:
        await client.close()
        await _close(owner, graph)


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R901.2")
@pytest.mark.asyncio
async def test_a_row_sent_again_does_not_undo_an_access_batch() -> None:
    connector = _connector()
    owner, graph = await _ingest_client(connector)
    client = await _connector_client(connector, graph)
    row = _record(
        connector,
        "guarded",
        {
            "classification": "internal",
            "access_public": False,
            "access_read_roles": [MEMBER, OUTSIDER],
        },
    )
    row["payload"]["_row_version"] = {"table": "orders", "version": 5}
    try:
        await _submit(client, _governed(connector, 2, None, [row]), "first")
        _grant_graph_read(graph)
        assert _visible_source_ids(OUTSIDER, graph)
        taken = _access_batch(connector, 1, "guarded", int(time.time() * 1000))
        await _submit(client, taken, "taken")
        assert not _visible_source_ids(OUTSIDER, graph)

        again = await _submit(client, _governed(connector, 3, 2, [row]), "again")
        assert again.affected_count == 0
        assert not _visible_source_ids(OUTSIDER, graph)
        assert _visible_source_ids(MEMBER, graph)
    finally:
        await client.close()
        await _close(owner, graph)


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.asyncio
async def test_a_group_opens_only_the_records_of_who_sent_it() -> None:
    """Another ingesting identity sends the same group id and reads nothing by it."""
    connector, second = _connector(), _connector()
    system, graph = await _ingest_client(connector)
    admin = await connect()
    try:
        await import_entries(admin, second, [_declaration(second)])
    finally:
        await admin.close()
    word = uuid.uuid4().hex
    source, intruder, member, late = (
        f"usr:{name}-{word}" for name in ("source", "intruder", "member", "late")
    )
    register_commons_agents(source, intruder, member, late, graph=graph)
    clients = [
        await _connect(graph, {"agent_id": agent, "scopes": ["*"]})
        for agent in (source, intruder, member, late)
    ]
    sender, other, reader, added = clients
    closed = {**CLOSED, "access_read_roles": [f"group:{GROUP}"]}
    try:
        page = _governed(connector, 2, None, [_record(connector, "r", closed)])
        await _submit(sender, page, "records")
        await _submit(sender, _groups_batch(connector, 1, [member]), "groups")
        assert "r" in await _documents(reader)

        # Under a connector of its own, and under this one with another source.
        await _submit(other, _groups_batch(second, 1, [intruder]), "own")
        elsewhere = _groups_batch(connector, 2, [intruder])
        elsewhere["extension"]["groups"][0]["source"] = "elsewhere"
        await _submit(other, elsewhere, "elsewhere")
        assert "r" not in await _documents(other)
        assert "r" in await _documents(reader)

        # A group the engine's own identity sent counts for every record.
        assert "r" not in await _documents(added)
        await _submit(system, _groups_batch(second, 2, [late]), "system")
        assert "r" not in await _documents(added), "the group keeps its first sender"
        whole = _groups_batch(connector, 3, [late])
        whole["extension"]["groups"][0]["source"] = "everywhere"
        await _submit(system, whole, "whole")
        assert "r" in await _documents(added)
        assert "r" not in await _documents(other)
    finally:
        for each in clients:
            await each.close()
        await _close(system, graph)
