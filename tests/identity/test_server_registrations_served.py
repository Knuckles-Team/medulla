"""Who renews and who changes the registration of a server, and who records a discovery.

MEDULLA-TYPED-PACKS-R072.102: the registry writes its own records after its own check. A
registration and a discovery of a tenant stay with the agent that wrote them first, and
everybody with the right to register renews them.
"""

from __future__ import annotations

import itertools
import os
import uuid
from collections.abc import Iterator
from typing import Any

import pytest

from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.generated.fleet_catalog import FleetDiscoveryRecordRequest

try:
    from conftest import register_commons_agents, request_context
except ModuleNotFoundError:  # package-root import
    from tests.conftest import register_commons_agents, request_context

pytestmark = pytest.mark.spec("MEDULLA-TYPED-PACKS-R072.102")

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
