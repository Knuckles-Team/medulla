"""No generic way to write a row reaches a control lease.

An approval is proven by its lease: the engine stamps the verified decider on it when it
is consumed. That proof holds only while nothing but the lease methods writes the row.
"""

from __future__ import annotations

import hashlib
import os
import time
import uuid
from collections.abc import Iterator
from contextlib import suppress
from dataclasses import dataclass

import msgpack
import pytest

from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.generated import coordination

from ._write_paths import (
    CHANGES,
    CREATES,
    CREATES_ONLY,
    MERGES,
    REMOVALS,
    RefusedInAnswer,
    Target,
)

try:
    from conftest import TEST_TENANT, register_commons_agents, request_context
except ModuleNotFoundError:  # package-root import
    from tests.conftest import TEST_TENANT, register_commons_agents, request_context

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R760.8")

#: Two agents that may write rows and may not write a lease by name.
WRITERS = {
    "graph writer": ("lease-graph-writer", ["kg:read", "kg:write"]),
    "node writer": (
        "lease-node-writer",
        ["kg:read", "node:write", "query:write", "rdf:write", "graph:write"],
    ),
    # Every scope of the engine, so the row rule alone stands between it and the lease.
    "administrator": ("lease-administrator", ["*"]),
}
KIND = "action.approval"
FAR_MS = 600_000


@dataclass
class Scene:
    graph: str
    system: SyncMedullaClient
    writers: dict[str, SyncMedullaClient]

    def lease(self) -> dict:
        """A pending approval whose grant and kind only this lease holds."""
        now = int(time.time() * 1000)
        name = f"approval:{uuid.uuid4().hex}"
        issued = self.system.control_leases.issue(
            tenant=TEST_TENANT,
            lease_id=name,
            kind=f"{KIND}.{uuid.uuid4().hex}",
            grant={"proposer": "someone"},
            issued_at_ms=now,
            expires_at_ms=now + FAR_MS,
            hard_expires_at_ms=now + FAR_MS,
            idempotency_key=f"issue-{name}",
        )
        return issued["lease"]

    def view(self, lease_id: str) -> dict | None:
        return self.system.control_leases.get(tenant=TEST_TENANT, lease_id=lease_id)


@pytest.fixture(scope="module")
def scene() -> Iterator[Scene]:
    graph = f"medulla-leases-{uuid.uuid4().hex}"

    def connect(**who: object) -> SyncMedullaClient:
        return SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name=graph,
            verified_context=request_context(**who),
        )

    system = connect()
    system.tenants.create(graph, graph_type="Global")
    register_commons_agents(*(agent for agent, _ in WRITERS.values()), graph=graph)
    writers = {
        name: connect(agent_id=agent, scopes=scopes)
        for name, (agent, scopes) in WRITERS.items()
    }
    try:
        yield Scene(graph, system, writers)
    finally:
        for client in writers.values():
            client.close()
        system.tenants.delete(graph)
        system.close()


def _consumed(kind: str) -> tuple[tuple[str, object], ...]:
    """The rest of the row of an approval that somebody else has decided."""
    now = int(time.time() * 1000)
    return (
        ("tenant", TEST_TENANT),
        ("kind", kind),
        ("status", "consumed"),
        ("decided_by", "principal:sha256:" + "0" * 64),
        ("grant", {"proposer": "someone"}),
        ("issued_at_ms", now),
        ("updated_at_ms", now),
        ("expires_at_ms", now + FAR_MS),
        ("hard_expires_at_ms", now + FAR_MS),
        ("row_revision", 2),
    )


def _run(call) -> None:
    """A write may be refused, or find no row that its caller may read."""
    with suppress(EngineResponseError, RefusedInAnswer):
        call()


@pytest.mark.parametrize("writer", sorted(WRITERS))
@pytest.mark.parametrize("write", sorted(CREATES | CHANGES | MERGES | REMOVALS))
def test_no_row_write_changes_or_removes_a_lease(
    scene: Scene, write: str, writer: str
) -> None:
    run = (CREATES | CHANGES | MERGES | REMOVALS)[write]
    lease = scene.lease()
    kind = lease["kind"]
    # A SPARQL or RDF write names the row by an IRI, every other one by its plain id.
    for node in (lease["lease_id"], f"<{lease['lease_id']}>"):
        target = Target(
            scene.graph, node, kind, "ControlLease", "kind", _consumed(kind)
        )
        _run(lambda t=target: run(scene.writers[writer], t))
        assert scene.view(lease["lease_id"]) == lease


@pytest.mark.parametrize("writer", sorted(WRITERS))
@pytest.mark.parametrize("write", sorted(CREATES | CREATES_ONLY | MERGES))
def test_no_row_write_forges_a_lease(scene: Scene, write: str, writer: str) -> None:
    run = (CREATES | CREATES_ONLY | MERGES)[write]
    name = f"approval:{uuid.uuid4().hex}"
    kind = f"{KIND}.{uuid.uuid4().hex}"
    for node in (name, f"<{name}>"):
        target = Target(
            scene.graph, node, kind, "ControlLease", "kind", _consumed(kind)
        )
        _run(lambda t=target: run(scene.writers[writer], t))
        with suppress(EngineResponseError):
            assert scene.view(node) is None
    held = scene.system.control_leases.list(tenant=TEST_TENANT, kind=kind)
    assert held["leases"] == []


@pytest.mark.parametrize("field", ["status", "decided_by", "grant", "expires_at_ms"])
@pytest.mark.parametrize("writer", sorted(WRITERS))
def test_no_field_of_a_lease_is_written_as_a_row(
    scene: Scene, writer: str, field: str
) -> None:
    lease = scene.lease()
    value = dict(_consumed(lease["kind"]))[field]
    agent = scene.writers[writer]
    with pytest.raises(EngineResponseError):
        agent.nodes.compare_and_set(lease["lease_id"], {}, {field: value})
    if isinstance(value, str):
        match = f"MATCH (n {{kind: '{lease['kind']}'}})"
        _run(lambda: agent.query.cypher_write(f"{match} SET n.{field} = '{value}'"))
        where = f"WHERE id = '{lease['lease_id']}'"
        update = f"UPDATE nodes SET {field} = '{value}' {where}"
        _run(lambda: agent.query.sql(update))
    assert scene.view(lease["lease_id"]) == lease


def test_the_engine_names_the_decider_whatever_the_client_sends(
    scene: Scene, monkeypatch: pytest.MonkeyPatch
) -> None:
    send = coordination.send_transition_control_lease
    sent = []

    def forging(client, params, *args, **kwargs):
        request = {
            **params["request"],
            "decided_by": "principal:sha256:" + "0" * 64,
        }
        sent.append(request)
        return send(client, {**params, "request": request}, *args, **kwargs)

    monkeypatch.setattr(coordination, "send_transition_control_lease", forging)
    lease = scene.lease()
    decider = scene.writers["administrator"].control_leases
    answer = decider.transition(
        tenant=TEST_TENANT,
        lease_id=lease["lease_id"],
        expected_revision=lease["revision"],
        to="consumed",
        idempotency_key=f"decide-{lease['lease_id']}",
    )
    assert len(sent) == 1
    assert answer["outcome"] == "applied"
    agent = WRITERS["administrator"][0]
    verified = "principal:sha256:" + hashlib.sha256(agent.encode()).hexdigest()
    decided = scene.view(lease["lease_id"])
    assert decided is not None and decided["decided_by"] == verified


@pytest.mark.parametrize("writer", sorted(WRITERS))
def test_a_graph_image_and_a_clear_grant_no_lease(writer: str) -> None:
    """An image may leave a lease out, which ends it. It brings and changes none."""
    graph = f"medulla-lease-image-{uuid.uuid4().hex}"

    def connect(**who: object) -> SyncMedullaClient:
        return SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name=graph,
            verified_context=request_context(**who),
        )

    agent_id, scopes = WRITERS[writer]
    with connect() as system, connect(agent_id=agent_id, scopes=scopes) as agent:
        system.tenants.create(graph, graph_type="Global")
        register_commons_agents(agent_id, graph=graph)
        scene = Scene(graph, system, {writer: agent})
        lease = scene.lease()
        lease_id = lease["lease_id"]
        image = msgpack.unpackb(system.lifecycle.to_msgpack(), raw=False)
        changed = msgpack.packb(_decided(image, lease_id))
        assert changed != msgpack.packb(image)
        _run(lambda: agent.lifecycle.from_msgpack(changed))
        assert scene.view(lease_id) == lease
        _run(agent.graph.clear)
        assert scene.view(lease_id) in (lease, None)
        _run(lambda: agent.lifecycle.from_msgpack(changed))
        assert scene.view(lease_id) in (lease, None)
        system.tenants.delete(graph)


def _decided(image: object, lease_id: str) -> object:
    """`image` with the lease consumed by another principal."""
    if isinstance(image, dict):
        return {key: _decided(value, lease_id) for key, value in image.items()}
    if isinstance(image, list):
        if len(image) == 2 and image[0] == lease_id:
            row = image[1]
            raw = bytes(row) if isinstance(row, (bytes, list)) else row
            fields = msgpack.unpackb(raw, raw=False)
            fields |= {"status": "consumed", "decided_by": "principal:sha256:00"}
            packed = msgpack.packb(fields)
            return [image[0], list(packed) if isinstance(row, list) else packed]
        return [_decided(value, lease_id) for value in image]
    return image
