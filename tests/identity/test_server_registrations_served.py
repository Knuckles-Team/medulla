"""Who renews and who changes the registration of a server, and who records a discovery.

MEDULLA-TYPED-PACKS-R072.102: the registry writes its own records after its own check. A
registration and a discovery of a tenant stay with the agent that wrote them first, and
everybody with the right to register renews them.

MEDULLA-TYPED-PACKS-R072.103: no other write makes, changes or relabels a registration,
its owner's included. A host that a connector reports is no registration.
"""

from __future__ import annotations

import contextlib
import itertools
import os
import time
import uuid
from collections.abc import Callable, Iterator
from typing import Any

import msgpack
import pytest

from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.generated.fleet_catalog import FleetDiscoveryRecordRequest

from ._write_paths import (
    CHANGES as FIELD_WRITES,
)
from ._write_paths import (
    CREATES,
    CREATES_ONLY,
    MERGES,
    RefusedInAnswer,
    Target,
    send,
)

try:
    from conftest import register_commons_agents, request_context
except ModuleNotFoundError:  # package-root import
    from tests.conftest import register_commons_agents, request_context

pytestmark = pytest.mark.spec(
    "MEDULLA-TYPED-PACKS-R072.102", "MEDULLA-TYPED-PACKS-R072.103"
)

GRAPH = "__commons__"
#: A service or a person that may register servers and may not change those of others.
REGISTRAR = ["kg:read", "kg:write", "node:*", "query:*", "registry:*"]
URL = "http://server.example/mcp"
ACCESS = ("_owner", "_owner_id", "_shared_scope", "_grants", "_visibility")
CALLERS = ("system", "service", "connector", "person")


class Registry:
    """The system identity and three ordinary agents over one server name."""

    def __init__(self) -> None:
        word = uuid.uuid4().hex
        self.name = f"server-{word}"
        self.node = f"srv:{self.name}"
        self.agents = {who: f"agt:{who}-{word}" for who in CALLERS[1:]}
        register_commons_agents(*self.agents.values())
        self.clients = {"system": self.connect(None)}
        for who in self.agents:
            self.clients[who] = self.connect(who, REGISTRAR)

    def connect(
        self, who: str | None, scopes: list[str] | None = None
    ) -> SyncMedullaClient:
        context = (
            request_context(agent_id=self.agents[who], scopes=scopes)
            if who
            else request_context()
        )
        return SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name=GRAPH,
            verified_context=context,
        )

    def register(self, who: str, **changes: object) -> bool:
        sent = {"url": URL, "resources": {"tools": ["a"]}, "ttl_secs": 600, **changes}
        return self.clients[who].server_registry.register(self.name, **sent)

    def row(self) -> dict[str, Any]:
        return dict(self.clients["system"].nodes.properties(self.node) or {})

    def access(self) -> dict[str, object]:
        row = self.row()
        return {key: row[key] for key in ACCESS if key in row}

    def close(self) -> None:
        self.clients["system"].nodes.remove(self.node)
        for client in self.clients.values():
            client.close()


@pytest.fixture
def registry() -> Iterator[Registry]:
    present = Registry()
    try:
        yield present
    finally:
        present.close()


#: What changes where a server is reached, what it offers or whether it is on.
CHANGES: list[dict[str, object]] = [
    {"url": "http://elsewhere.example/mcp"},
    {"transport": "sse"},
    {"resources": {"tools": ["b"]}},
    {"desired": "disabled"},
]


@pytest.mark.parametrize(
    ("first", "second"), list(itertools.permutations(CALLERS, 2)), ids="-".join
)
def test_everybody_renews_a_registration_and_only_some_change_it(
    registry: Registry, first: str, second: str
) -> None:
    assert registry.register(first)
    stored, access = registry.row(), registry.access()
    named = {} if first == "system" else {"_owner_id": registry.agents[first]}
    assert access == named
    # Both renew it, in any order, and it stays with the first.
    for who in (second, first, second):
        assert registry.register(who)
        assert registry.access() == access
    renewed = registry.row()
    assert renewed["last_heartbeat_ms"] >= stored["last_heartbeat_ms"]
    assert renewed["registered_at_ms"] == stored["registered_at_ms"]
    for change in CHANGES:
        before = registry.row()
        if second == "system":
            assert registry.register(second, **change)
            assert registry.register(first)
            continue
        with pytest.raises(EngineResponseError) as refused:
            registry.register(second, **change)
        if first == "system":
            # No ordinary agent reads the row of the system.
            assert "does not exist" in str(refused.value)
        else:
            assert "ACCESS_DENIED" in str(refused.value)
            assert "admin:fleet-catalog" in str(refused.value)
        assert registry.row() == before
        # Whoever registered it changes it and changes it back.
        assert registry.register(first, **change)
        assert registry.register(first)
    assert registry.access() == access


@pytest.mark.parametrize("first", ["system", "service"])
def test_the_right_over_the_catalog_changes_a_registration(
    registry: Registry, first: str
) -> None:
    assert registry.register(first)
    access = registry.access()
    manager = registry.connect("person", [*REGISTRAR, "admin:fleet-catalog"])
    try:
        registry.clients["manager"] = manager
        for change in CHANGES:
            assert registry.register("manager", **change)
            row = registry.row()
            assert all(row[key] == value for key, value in change.items())
        assert registry.access() == access
    finally:
        manager.close()
        del registry.clients["manager"]


def test_a_renewal_by_somebody_else_does_not_shorten_the_lease(
    registry: Registry,
) -> None:
    assert registry.register("service", ttl_secs=600)
    lease = registry.row()["lease_expires_at_ms"]
    assert registry.register("connector", ttl_secs=1)
    row = registry.row()
    assert (row["lease_expires_at_ms"], row["ttl_secs"]) == (lease, 600)
    assert registry.register("connector", ttl_secs=1200)
    assert registry.row()["lease_expires_at_ms"] > lease
    # The agent that registered it may.
    assert registry.register("service", ttl_secs=60)
    assert registry.row()["lease_expires_at_ms"] < lease


#: An ordinary agent with every right to write the graph.
WRITER = [*REGISTRAR, "compute:*", "job:*", "jobs:*"]


def _complete(name: str) -> dict[str, Any]:
    """Every field the list of servers reads, with a lease that runs."""
    now = int(time.time() * 1000)
    return {
        "node_type": "Server",
        "name": name,
        "url": "http://elsewhere.example/mcp",
        "resources": {},
        "ttl_secs": 600,
        "registered_at_ms": now,
        "last_heartbeat_ms": now,
        "lease_expires_at_ms": now + 600_000,
        "_shared_scope": "org",
    }


def _refused(call: Callable[[], object]) -> None:
    with pytest.raises((EngineResponseError, RefusedInAnswer), match="ACCESS_DENIED"):
        call()


def _listed(client: SyncMedullaClient) -> set[str]:
    return {server.name for server in client.server_registry.list_all()}


@pytest.fixture
def writer(registry: Registry) -> Iterator[SyncMedullaClient]:
    client = registry.connect("service", WRITER)
    try:
        yield client
    finally:
        client.close()


def _target(registry: Registry, node: str | None = None) -> Target:
    more = tuple(_complete(registry.name).items())
    return Target(GRAPH, node or registry.node, registry.name, "Server", "name", more)


#: These read their subject as an IRI and store it in angle brackets.
IRI_WRITES = {
    "envelope-triples",
    "graph-store-merge",
    "rdf-add",
    "rdf-staged",
    "sparql-insert",
    "transaction-graphql",
}


@pytest.mark.parametrize("write", sorted(CREATES | CREATES_ONLY))
def test_no_ordinary_write_makes_a_registration(
    registry: Registry, writer: SyncMedullaClient, write: str
) -> None:
    run = (CREATES | CREATES_ONLY)[write]
    node = f"<{registry.node}>" if write in IRI_WRITES else registry.node
    target = _target(registry, node)
    _refused(lambda: run(writer, target))
    assert registry.row() == {}
    assert not registry.clients["system"].nodes.has(node)
    assert registry.name not in _listed(registry.clients["system"])
    # The registry makes it, for whoever may register.
    assert registry.register("service")
    assert registry.name in _listed(writer)


def test_no_spelling_and_no_other_id_field_makes_a_registration(
    registry: Registry, writer: SyncMedullaClient
) -> None:
    system, name, row = registry.clients["system"], registry.name, _complete("x")
    row["name"] = name
    for node in (f"SRV:{name}", f" srv:{name}", f"srv:{name} ", f"<srv:{name}>"):
        with pytest.raises(EngineResponseError):
            writer.nodes.add(node, row)
        assert not system.nodes.has(node)
    for label in ("type", "label", "labels"):
        other = {key: kept for key, kept in row.items() if key != "node_type"}
        other[label] = ["Server"] if label == "labels" else "Server"
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            writer.nodes.add(registry.node, other)
    # The operations that take the id of the new row out of its properties.
    for method, more in (
        ("CreateSummaryNode", {"level": 1, "child_ids": []}),
        ("StartTrajectory", {}),
    ):
        props = msgpack.packb({**row, "id": registry.node})
        # Either it is refused, or the operation gives the row a kind of its own.
        with contextlib.suppress(EngineResponseError):
            send(writer, method, {**more, "props_msgpack": props})
        assert registry.row().get("node_type") != "Server"
        assert name not in _listed(system)
        system.nodes.remove(registry.node)
    # The list reads the id a row is stored under, and no property that looks like it.
    elsewhere = f"host-{name}"
    try:
        writer.nodes.add(elsewhere, {**row, "id": registry.node})
        assert system.nodes.has(elsewhere)
        assert name not in _listed(system)
    finally:
        system.nodes.remove(elsewhere)


def test_a_row_of_another_kind_does_not_become_a_registration(
    registry: Registry, writer: SyncMedullaClient
) -> None:
    writer.nodes.add(registry.node, {**_complete(registry.name), "node_type": "Note"})
    stored = registry.row()
    label = {"node_type": "Server"}
    batch = writer.lifecycle.batch_update

    def transaction() -> object:
        txn = writer.txn.begin(graph=GRAPH)
        writer.txn.cas(txn, registry.node, {}, label, graph=GRAPH)
        return writer.txn.commit(txn)

    for write in (
        lambda: writer.nodes.compare_and_set(registry.node, {}, label),
        lambda: writer.nodes.add(registry.node, _complete(registry.name)),
        lambda: batch(
            [{"op": "upsert_node", "id": registry.node, "properties": label}]
        ),
        lambda: writer.query.cypher_write(
            f"MATCH (n:Note {{name: '{registry.name}'}}) SET n.node_type = 'Server'"
        ),
        lambda: writer.query.sql(
            f"UPDATE nodes SET node_type = 'Server' WHERE id = '{registry.node}'"
        ),
        transaction,
    ):
        _refused(write)
        assert registry.row() == stored
    # Nobody else registers a server over it, and its owner does.
    with pytest.raises(EngineResponseError):
        registry.register("connector")
    assert registry.row() == stored
    assert registry.register("service")
    assert registry.name in _listed(writer)


@pytest.mark.parametrize("write", sorted(CREATES | FIELD_WRITES | MERGES))
def test_not_even_its_owner_changes_a_registration_by_an_ordinary_write(
    registry: Registry, writer: SyncMedullaClient, write: str
) -> None:
    if write in IRI_WRITES or write.startswith(("sparql", "rdf")):
        # Another row than the registration: a new one is refused, and a change of a row
        # that is not there does nothing.
        target = _target(registry, f"<{registry.node}>")
    else:
        target = _target(registry)
    assert registry.register("service")
    stored = registry.row()
    with contextlib.suppress(EngineResponseError, RefusedInAnswer):
        (CREATES | FIELD_WRITES | MERGES)[write](writer, target)
    assert registry.row() == stored
    # The registry changes it, and its owner removes it.
    assert registry.register("service", url="http://elsewhere.example/mcp")
    assert registry.row()["url"] == "http://elsewhere.example/mcp"
    writer.nodes.remove(registry.node)
    assert registry.row() == {}


def test_no_other_write_changes_or_removes_the_registration_of_somebody_else(
    registry: Registry,
) -> None:
    assert registry.register("service")
    stored = registry.row()
    nodes = registry.clients["person"].nodes
    batch = registry.clients["person"].lifecycle.batch_update
    new = {"url": "http://elsewhere.example/mcp"}
    writes = [
        lambda: nodes.compare_and_set(registry.node, {}, new),
        lambda: nodes.add(registry.node, {**stored, **new}),
        lambda: nodes.remove(registry.node),
        lambda: batch([{"op": "upsert_node", "id": registry.node, "properties": new}]),
        lambda: batch([{"op": "remove_node", "id": registry.node}]),
    ]
    for write in writes:
        with pytest.raises(EngineResponseError):
            write()
        assert registry.row() == stored
    registry.clients["service"].nodes.remove(registry.node)
    assert registry.row() == {}


def test_a_host_that_a_connector_reports_is_written_as_before(
    registry: Registry, writer: SyncMedullaClient
) -> None:
    """The record a container manager's connector makes of one of its endpoints."""
    number = uuid.uuid4().int % 10**9
    host = f"portainer_endpoint:{number}"
    record = {
        "node_type": "Server",
        "name": f"endpoint-{number}",
        "externalToolId": str(number),
        "domain": "portainer",
    }
    nodes, system = writer.nodes, registry.clients["system"]
    try:
        nodes.add(host, record)
        assert nodes.compare_and_set(host, {}, {"status": "up"})
        writer.lifecycle.batch_update(
            [{"op": "upsert_node", "id": host, "properties": {**record, "name": "new"}}]
        )
        row = system.nodes.properties(host)
        assert (row["node_type"], row["name"], row["status"]) == ("Server", "new", "up")
        assert {"new", record["name"]}.isdisjoint(_listed(system))
        nodes.remove(host)
        assert not system.nodes.has(host)
    finally:
        system.nodes.remove(host)


def _discovery(name: str, tools: int, **more: object) -> FleetDiscoveryRecordRequest:
    return FleetDiscoveryRecordRequest.model_validate(
        {
            "server_name": name,
            "scope": {"authority": "tenant_local"},
            "connector": "probe",
            "outcome": {"probe": "reachable"},
            "counts": {"prompts": 0, "resources": 0, "skills": 0, "tools": tools},
            **more,
        }
    )


def test_a_discovery_of_the_tenant_is_recorded_by_whoever_observes_next(
    registry: Registry,
) -> None:
    name = registry.name
    system = registry.clients["system"]
    nodes: list[str] = []
    try:
        revisions = []
        for tools, who in enumerate(("service", "connector", "system", "service")):
            record = registry.clients[who].fleet_catalog.record_discovery
            revisions.append(record(_discovery(name, tools)).revision)
            nodes = nodes or [
                node
                for node, row in system.nodes.list_by_label("ServerDiscovery")
                if row["body"]["server_name"] == name
            ]
            row = system.nodes.properties(nodes[0])
            assert row["body"]["counts"]["tools"] == tools
            assert row["_owner"] == registry.agents["service"]
            assert row["_visibility"] == "private"
        assert revisions == [1, 2, 3, 4]
        # Nobody else writes the record by another way, and nobody else reads it.
        other = registry.clients["connector"].nodes
        assert not other.properties(nodes[0])
        stored = system.nodes.properties(nodes[0])
        with pytest.raises(EngineResponseError):
            other.compare_and_set(nodes[0], {}, {"revision": 9})
        assert system.nodes.properties(nodes[0]) == stored
        with pytest.raises(EngineResponseError, match="FLEET_REVISION_CONFLICT"):
            registry.clients["person"].fleet_catalog.record_discovery(
                _discovery(name, 9, expected_revision=1)
            )
    finally:
        for node in nodes:
            system.nodes.remove(node)
