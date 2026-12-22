"""Every way to write a row refuses a governance record unless the System writes it.

MEDULLA-IDENTITY-R760.8. The kinds are read from the one list the engine uses, so a kind
that is added there is tested here.
"""

from __future__ import annotations

import os
import re
import uuid
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path

import pytest

from medulla.client import EngineResponseError, SyncMedullaClient

from ._write_paths import (
    CHANGES,
    CREATES,
    CREATES_ONLY,
    EDGE_ADDS,
    EDGES,
    KNOWS,
    MERGES,
    REMOVALS,
    TEXT,
    RefusedInAnswer,
    Target,
)

try:
    from conftest import register_commons_agents, request_context
except ModuleNotFoundError:  # package-root import
    from tests.conftest import register_commons_agents, request_context

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R760.8")

AGENT = "record-agent"
_LIST = Path(__file__).parents[2] / (
    "crates/medulla-mutation-types/src/governance_record.rs"
)
KINDS: dict[str, str | None] = {
    label: prefix or None
    for label, prefix in re.findall(
        r'label: "(\w+)",\s*id_prefix: (?:Some\("([^"]+)"\)|None)', _LIST.read_text()
    )
}


def test_the_list_of_kinds_is_read() -> None:
    assert len(KINDS) == _LIST.read_text().count("    GovernanceKind {\n")
    assert "ApprovalReceipt" in KINDS


@dataclass
class Scene:
    graph: str
    system: SyncMedullaClient
    agent: SyncMedullaClient

    def named(self, label: str, prefix: str | None) -> Target:
        key = uuid.uuid4().hex
        return Target(self.graph, f"<{prefix or 'urn:record:'}{key}>", key, label)

    def record(self, label: str) -> Target:
        """A stored record of `label` that every agent may read."""
        target = self.named(label, KINDS[label])
        self.system.nodes.add(
            target.node,
            {
                "type": label,
                "key": target.key,
                "text": "original",
                TEXT: "original",
                "_shared_scope": "commons",
            },
        )
        return target

    def rows(self) -> int:
        return self.system.nodes.count()


@pytest.fixture(scope="module")
def scene() -> Iterator[Scene]:
    graph = f"medulla-records-{uuid.uuid4().hex}"

    def connect(**who: str) -> SyncMedullaClient:
        return SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name=graph,
            verified_context=request_context(**who),
        )

    system = connect()
    system.tenants.create(graph, graph_type="Global")
    register_commons_agents(AGENT, graph=graph)
    agent = connect(agent_id=AGENT)
    try:
        yield Scene(graph, system, agent)
    finally:
        agent.close()
        system.tenants.delete(graph)
        system.close()


def _refusal(call) -> str:
    with pytest.raises((EngineResponseError, RefusedInAnswer)) as refused:
        call()
    return str(refused.value)


@pytest.mark.parametrize("label", sorted(KINDS))
@pytest.mark.parametrize("write", sorted(CREATES | CREATES_ONLY | MERGES))
def test_an_agent_creates_no_record(scene: Scene, write: str, label: str) -> None:
    run = (CREATES | CREATES_ONLY | MERGES)[write]
    prefix = KINDS[label]
    shapes = [scene.named(label, prefix), scene.named(label, None)]
    if prefix is not None and write not in ("cypher-create", *MERGES):
        shapes.append(scene.named("Note", prefix))
    for target in shapes:
        before = scene.rows()
        assert "POLICY_DENIED" in _refusal(lambda t=target: run(scene.agent, t))
        assert scene.rows() == before
        assert not scene.system.nodes.has(target.node)


@pytest.mark.parametrize("label", sorted(KINDS))
@pytest.mark.parametrize("write", sorted(CREATES | CHANGES | MERGES | REMOVALS))
def test_an_agent_changes_and_removes_no_record(
    scene: Scene, write: str, label: str
) -> None:
    run = (CREATES | CHANGES | MERGES | REMOVALS)[write]
    target = scene.record(label)
    before = scene.system.nodes.properties(target.node)
    assert "POLICY_DENIED" in _refusal(lambda: run(scene.agent, target))
    assert scene.system.nodes.properties(target.node) == before


@pytest.mark.parametrize("label", sorted(KINDS))
@pytest.mark.parametrize("write", sorted(EDGES))
def test_an_agent_ties_no_edge_to_a_record(
    scene: Scene, write: str, label: str
) -> None:
    open_a, open_b = scene.named("Note", None), scene.named("Note", None)
    for row in (open_a, open_b):
        scene.agent.nodes.add(row.node, row.row())
    record = scene.record(label)
    if write not in EDGE_ADDS:
        scene.system.edges.add(record.node, open_a.node, {"relationship": KNOWS})
    scene.system.edges.add(open_a.node, open_b.node, {"relationship": KNOWS})
    before = sorted(map(str, scene.system.edges.list()))
    refusal = _refusal(
        lambda: EDGES[write](
            scene.agent, scene.graph, record.node, open_a.node, open_a.node, open_b.node
        )
    )
    assert "POLICY_DENIED" in refusal
    assert sorted(map(str, scene.system.edges.list())) == before


def test_the_system_identity_writes_and_removes_a_record(scene: Scene) -> None:
    for label in KINDS:
        target = scene.record(label)
        assert scene.system.nodes.compare_and_set(target.node, {}, {"text": "new"})
        scene.system.nodes.remove(target.node)
        assert not scene.system.nodes.has(target.node)


def test_an_agent_deletes_no_graph_that_holds_a_record() -> None:
    graph = f"medulla-record-graph-{uuid.uuid4().hex}"

    def connect(**who: str) -> SyncMedullaClient:
        return SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name=graph,
            verified_context=request_context(**who),
        )

    with connect() as system, connect(agent_id=AGENT) as agent:
        system.tenants.create(graph, graph_type="Global")
        register_commons_agents(AGENT, graph=graph)
        system.nodes.add("approval-receipt:one", {"type": "ApprovalReceipt"})
        assert "POLICY_DENIED" in _refusal(lambda: agent.tenants.delete(graph))
        assert system.nodes.has("approval-receipt:one")
        system.nodes.remove("approval-receipt:one")
        agent.tenants.delete(graph)
