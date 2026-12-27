"""MEDULLA-IDENTITY-R760.17 served proof: an operation that keeps one record for several
writers serves each of them, also the second time."""

from __future__ import annotations

import asyncio
import uuid
from collections.abc import Iterator, Mapping

import msgpack
import pytest
from conftest import TEST_TENANT, register_commons_agents, request_context

from medulla.client import EngineResponseError, SyncMedullaClient
from tests.packs.test_domain_pack_run_served import _input, _manifest

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R760.17")
GRAPH = "__commons__"
ACCOUNT = {
    "accountId": '"acct-1"',
    "accountKind": '"taxable"',
    "baseCurrency": '"USD"',
    "recordEffectiveAt": '"2026-10-01T00:00:00Z"^^xsd:dateTime',
    "recordKnownAt": '"2026-10-02T00:00:00Z"^^xsd:dateTime',
    "recordSchemaVersion": '"finance-v1"',
    "recordSource": '"broker-export"',
    "recordTenant": f'"{TEST_TENANT}"',
}


@pytest.fixture
def people(start_medulla_server: object) -> Iterator[list[SyncMedullaClient]]:
    """Two persons without administrator rights, and the System identity."""
    names = [f"usr:{who}-{uuid.uuid4().hex[:8]}" for who in ("first", "second")]
    register_commons_agents(*names)
    contexts = [request_context(agent_id=name) for name in names] + [request_context()]
    clients = [SyncMedullaClient.connect(verified_context=item) for item in contexts]
    yield clients
    for client in clients:
        client.close()


def _send(
    client: SyncMedullaClient, method: str, params: Mapping[str, object]
) -> object:
    call = client._client._send(method, dict(params), GRAPH)
    return asyncio.run_coroutine_threadsafe(call, client._loop).result(timeout=60)


def test_two_persons_keep_one_finance_record(people: list[SyncMedullaClient]) -> None:
    first, second, system = people
    name = f"f{uuid.uuid4().hex[:8]}"
    record = {"record_id": name, "tenant": TEST_TENANT, "fields": ACCOUNT}
    put = {"kind": "Account", "schema_version": "finance-v1", "record": record}
    heads = [
        _send(client, "FinanceRecordPut", {**put, "expected_head": head})
        for client, head in ((first, None), (first, 1), (second, 2), (first, 3))
    ]
    assert heads == [1, 2, 3, 4]

    source = f"doc-{name}"
    first.nodes.add(source, {"type": "Document", "_shared_scope": "org"})
    for client in (first, first, second):
        factor = {
            "factor_ids": [name],
            "signals": [[1.0, 2.0, 3.0, 1.5]],
            "forward_returns": [0.1, 0.2, 0.3, 0.1],
            "provenance_keys": [[source]],
        }
        assert _send(client, "FinanceFactorRecord", factor)

    # Only the finance operations write such a record: a node call finds none, and makes
    # none that decides about an order.
    for kind in ("TradingPolicy", "OrderAdmissionReceipt", "OrderPromotion", "Account"):
        planted = f"finance:{kind}:new-{name}"
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            first.nodes.add(planted, {"type": kind, "fields": {}})
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            first.nodes.create_if_absent(planted, {"type": kind, "fields": {}})
        assert system.nodes.properties(planted) is None
    # The rows a connector brings in have ids of its own.
    position = f"emerald:position:paper:{name}"
    for quantity in (1, 2):
        first.nodes.add(position, {"type": "Position", "quantity": quantity})
    assert first.nodes.properties(position)["quantity"] == 2
    for row in (f"finance:Account:{name}", f"finance:Factor:{name}"):
        assert system.nodes.properties(row) is not None
        assert first.nodes.properties(row) is None
        with pytest.raises(EngineResponseError):
            first.nodes.add(row, {"type": "Account"})


def test_a_record_stored_again_keeps_its_owner(people: list[SyncMedullaClient]) -> None:
    first, second, system = people
    name = f"m{uuid.uuid4().hex[:8]}"
    for text in ("one", "two"):
        nodes = [{"nodeID": "1", "type": "I", "text": text}]
        stored = {"map_id": name, "map": {"nodes": nodes, "edges": []}}
        _send(first, "ArgumentMapPut", stored)
    row = system.nodes.properties(f"argument_map:{name}")
    owner = row["_owner_id"]
    assert owner.startswith("usr:first") and '"two"' in row["json"]

    scopes = []
    for title in ("one", "two"):
        scope = {
            "scope_id": name,
            "tenant": TEST_TENANT,
            "name": title,
            "owner_principal": owner,
            "session_ids": [],
            "shared_with": [],
            "schema_version": 1,
        }
        op = {"op": "put_scope", "scope": scope}
        scopes.append(_send(first, "Participant", {"op": op}))
    assert "two" in str(scopes[1])

    for _ in range(2):
        first.timeseries.register_series(name, field_names=["v"])
    # The series is shared for reading, so nobody else writes its row anew.
    with pytest.raises(EngineResponseError, match="shared with you for reading"):
        second.timeseries.register_series(name, field_names=["v"])
    assert system.nodes.properties(f"series:{name}")["_owner_id"] == owner


def test_two_persons_keep_a_workflow_and_a_pack(
    people: list[SyncMedullaClient],
) -> None:
    first, second, system = people
    name = f"w{uuid.uuid4().hex[:8]}"
    for client, lifecycle in (
        (first, "active"),
        (first, "active"),
        (second, "stale"),
        (first, None),
        (second, "withdrawn"),
    ):
        registration = {
            "identity": {
                "workflow_id": name,
                "version": "1.0.0",
                "content_digest": "sha256:" + "a" * 64,
            },
            "owner_scope": "",
            "lifecycle": lifecycle or "active",
        }
        op = {"op": "register", "registration": registration}
        if lifecycle is None:
            # A stale registration never becomes active again (MEDULLA-ORCH-
            # VOCAB-R815.9).
            with pytest.raises(EngineResponseError, match="TRANSITION_REFUSED"):
                _send(client, "WorkflowRegistry", {"op": op})
            continue
        assert lifecycle in str(_send(client, "WorkflowRegistry", {"op": op}))

    for client in (first, first, second):
        run = {"op": "run", "input": _input(_manifest(name))}
        assert "1" in str(_send(client, "DomainPack", {"op": run}))
    row = f"{name}:Person:r1"
    assert system.nodes.properties(row)["name"] == "Ada"
    # Only the pack writes its rows, and it changes no other row of the engine.
    with pytest.raises(EngineResponseError):
        first.nodes.add(row, {"type": "Person", "name": "Eve"})
    taken = f"{name}x:Person:r1"
    system.nodes.add(taken, {"type": "Note", "name": "Eve"})
    with pytest.raises(EngineResponseError):
        run = {"op": "run", "input": _input(_manifest(f"{name}x"))}
        _send(first, "DomainPack", {"op": run})
    assert system.nodes.properties(taken)["name"] == "Eve"


def test_two_persons_move_one_harness_edit(people: list[SyncMedullaClient]) -> None:
    first, second, system = people
    name = uuid.uuid4().hex[:8]
    edit, dimension = f"edit-{name}", f"dimension-{name}"
    first.nodes.add(dimension, {"type": "HarnessDimension", "_shared_scope": "org"})
    create = {"op": "create", "edit_id": edit, "dimension_iri": dimension, "round": 1}
    assert "proposed" in str(_send(first, "HarnessEdit", {"op": create}))
    for client, event, status in (
        (second, "ship", "shipped"),
        (first, "revert", "reverted"),
    ):
        move = {"op": "transition", "edit_id": edit, "event": event}
        assert status in str(_send(client, "HarnessEdit", {"op": move}))
    row = system.nodes.properties(edit)
    assert row["editStatus"] == "reverted" and "_owner_id" not in row


@pytest.mark.spec("MEDULLA-IDENTITY-R760.18")
def test_whatever_a_person_writes_names_that_person(
    people: list[SyncMedullaClient],
) -> None:
    """Also a row that names the tenant, which the engine writes into its own."""
    first, second, system = people
    name = uuid.uuid4().hex[:8]
    first.nodes.add(f"probe-{name}", {"type": "Note"})
    probe = system.nodes.properties(f"probe-{name}")
    owner, tenant = probe["_owner_id"], probe["tenant"]
    # A row that says nothing about readers is read by everybody who reads the graph.
    row = {"type": "Note", "tenant": tenant, "_shared_scope": "private"}

    def packed(row_id: str) -> bytes:
        return msgpack.packb({**row, "id": row_id}, use_bin_type=True)

    ways = {
        "add": lambda row_id: first.nodes.add(row_id, row),
        "create": lambda row_id: first.nodes.create_if_absent(row_id, row),
        "batch": lambda row_id: first.nodes.batch(
            [{"op": "CreateNodeIfAbsent", "node_id": row_id, "properties": row}]
        ),
        "trajectory": lambda row_id: _send(
            first, "StartTrajectory", {"props_msgpack": packed(row_id)}
        ),
        "cypher": lambda row_id: first.query.cypher_write(
            f"CREATE (n:Note {{id: '{row_id}', tenant: '{tenant}', "
            "_shared_scope: 'private'})"
        ),
    }
    before = {node for node, _ in system.nodes.list()}
    for way, write in ways.items():
        write(f"{way}-{name}")
        new = {node: row for node, row in system.nodes.list() if node not in before}
        assert new, way
        for node, stored in new.items():
            assert stored.get("_owner_id") == owner, (way, node, stored)
            assert second.nodes.properties(node) is None, (way, node)
        before |= set(new)

    # Nobody gives a row the mark by which the engine knows its own records.
    for node in (f"probe-{name}", f"new-{name}"):
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            first.nodes.add(node, {"type": "Note", "_engine_record": True})
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        first.query.cypher_write(
            f"MATCH (n) WHERE n.id = 'probe-{name}' SET n._engine_record = true"
        )
    for relation in ("KNOWS {_engine_record: true}", "KNOWS"):
        statement = (
            f"CREATE (a:Note {{id: 'from-{name}'}})-[:{relation}]->"
            f"(b:Note {{id: 'to-{name}'}})"
        )
        rows = {node for node, _ in system.nodes.list()}
        if "_engine" not in relation:
            first.query.cypher_write(statement)
            assert len({node for node, _ in system.nodes.list()} - rows) == 2
            continue
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            first.query.cypher_write(statement)
        assert {node for node, _ in system.nodes.list()} == rows
    # The same between two rows that are there, which one MATCH finds by their link.
    source, target = f"from-{name}", f"to-{name}"
    links = len(system.edges.list())
    for relation in ("LIKES {_engine_record: true}", "LIKES"):
        statement = (
            f"MATCH (a {{id: '{source}'}})-[:KNOWS]->(b {{id: '{target}'}}) "
            f"CREATE (a)-[:{relation}]->(b)"
        )
        if "_engine" in relation:
            with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
                first.query.cypher_write(statement)
            assert len(system.edges.list()) == links
        else:
            first.query.cypher_write(statement)
            assert len(system.edges.list()) == links + 1
    for node in (source, target):
        assert "_engine_record" not in system.nodes.properties(node)


@pytest.mark.spec("MEDULLA-IDENTITY-R760.18")
def test_the_pieces_of_a_private_document_stay_closed(
    people: list[SyncMedullaClient],
) -> None:
    """The engine cuts the text into rows of its own; they open to nobody else."""
    first, second, system = people
    document = f"doc-{uuid.uuid4().hex[:8]}"
    text = " ".join(f"Entry {n} mentions a lantern." for n in range(120))
    row = {"type": "Document", "text": text, "_shared_scope": "private"}
    first.nodes.add(document, row)
    before = {node for node, _ in system.nodes.list()}
    _send(first, "EnrichDocument", {"request": {"document_id": document}})
    pieces = {node for node, _ in system.nodes.list()} - before
    # This engine has no embedder, so the pieces are the sections and the read document.
    for kind in ("section", "processed-document", "enrichment"):
        assert any(node.startswith(f"{kind}:{document}:") for node in pieces), kind
    assert not pieces & {node for node, _ in second.nodes.list()}
    for piece in pieces:
        assert second.nodes.properties(piece) is None, piece
