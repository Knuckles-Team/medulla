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

import msgpack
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
    UPDATE,
    RefusedInAnswer,
    Target,
    labelled,
    send,
)
from .test_share_restart_served import AUTH_SECRET
from .test_share_restart_served import _engine as engine_on

try:
    from conftest import (
        TEST_AGENT_ID,
        TEST_SIGNER_KEY,
        bootstrap_context,
        register_commons_agents,
        request_context,
    )
except ModuleNotFoundError:  # package-root import
    from tests.conftest import (
        TEST_AGENT_ID,
        TEST_SIGNER_KEY,
        bootstrap_context,
        register_commons_agents,
        request_context,
    )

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


#: What a record needs to be one. A query policy nobody can read refuses every caller before the
#: rule of this file speaks, so the policies here are valid and exempt the agent.
VALID: dict[str, dict[str, object]] = {
    "QueryPolicy": {
        "kind": "mask",
        "tag": "records.none",
        "method": "redact",
        "principals_exempt": [AGENT],
    }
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
                **labelled(label),
                **VALID.get(label, {}),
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
    system.nodes.add("marking:records.none", {"type": "Marking"})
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


#: An agent reads no record, and these writes do nothing to a row their caller does not read.
ANSWER_LIKE_AN_ABSENT_ROW = frozenset(
    {"evict-below", "reinforce", "served-batch-reinforce"}
)


def _told(answer: object) -> str:
    """What the caller learns, without digests, versions and receipts of the call."""
    return re.sub(r"[0-9a-f]{16,}|b'[^']*'|\d+", "#", str(answer))


@pytest.mark.parametrize("label", sorted(KINDS))
@pytest.mark.parametrize("write", sorted(CREATES | CHANGES | MERGES | REMOVALS))
def test_an_agent_changes_and_removes_no_record(
    scene: Scene, write: str, label: str
) -> None:
    run = (CREATES | CHANGES | MERGES | REMOVALS)[write]
    target = scene.record(label)
    before = scene.system.nodes.properties(target.node)
    if write in ANSWER_LIKE_AN_ABSENT_ROW:
        absent = Target(
            target.graph, f"<urn:absent:{uuid.uuid4().hex}>", uuid.uuid4().hex
        )
        assert _told(run(scene.agent, target)) == _told(run(scene.agent, absent))
        assert scene.system.nodes.has(target.node)
        assert scene.system.nodes.properties(target.node) == before
        return
    refusal = _refusal(lambda: run(scene.agent, target))
    # The System owns a record, so the access key rule (R760.4) may speak first.
    assert "POLICY_DENIED" in refusal or (
        "ACCESS_DENIED" in refusal and "only its owner" in refusal
    )
    assert scene.system.nodes.properties(target.node) == before


def _claim(label: str, **updates: str) -> dict[str, object]:
    return {"label": label, "updates_msgpack": msgpack.packb(updates)}


CLAIMS = {
    "claim": lambda client, claim: send(client, "ClaimNext", claim),
    "served-batch-claim": lambda client, claim: send(
        client, "Batch", {"operations": [{"op": "ClaimNext", **claim}]}
    ),
}


@pytest.mark.parametrize("label", sorted(KINDS))
@pytest.mark.parametrize("way", sorted(CLAIMS))
def test_an_agent_claims_no_record_and_makes_none_by_a_claim(
    scene: Scene, way: str, label: str
) -> None:
    record = scene.record(label)
    scene.system.nodes.compare_and_set(record.node, {}, {"status": "pending"})
    task = scene.named(f"Task{uuid.uuid4().hex}", None)
    scene.agent.nodes.add(task.node, {**task.row(), "status": "pending"})
    for claim, row in (
        (_claim(label, status="claimed"), record),
        (_claim(task.label, status="claimed", type=label), task),
    ):
        before = scene.system.nodes.properties(row.node)
        refusal = _refusal(lambda c=claim: CLAIMS[way](scene.agent, c))
        assert "POLICY_DENIED" in refusal
        assert scene.system.nodes.properties(row.node) == before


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


LABEL_FORMS = {
    "type": lambda label: {"type": label},
    "node_type": lambda label: {"node_type": label},
    "label": lambda label: {"label": label},
    "labels": lambda label: {"labels": [label]},
    "labels and a type": lambda label: {"type": "Note", "labels": ["x", label]},
    "node_type and a type": lambda label: {"type": "Note", "node_type": label},
    "an IRI": lambda label: {"type": f"http://example.org/{label}"},
    "another case": lambda label: {"type": label.upper()},
}


@pytest.mark.parametrize("form", sorted(LABEL_FORMS))
@pytest.mark.parametrize("label", sorted(KINDS))
def test_no_second_row_answers_a_lookup_of_a_record_by_its_label_and_name(
    scene: Scene, label: str, form: str
) -> None:
    """A reader may take the first row of a label and a name, whatever its id."""
    name = uuid.uuid4().hex
    record = scene.named(label, KINDS[label])
    shared = {"name": name, "_shared_scope": "commons"}
    row = {**labelled(label), **VALID.get(label, {}), "body": "true", **shared}
    scene.system.nodes.add(record.node, row)
    forged = {**LABEL_FORMS[form](label), "body": "forged", **shared}
    other = f"other-{name}"
    refusal = _refusal(lambda: scene.agent.nodes.add(other, forged))
    assert "POLICY_DENIED" in refusal
    # Neither does an ordinary row of that name that is changed into one.
    scene.agent.nodes.add(other, {"type": "Note", "body": "forged", **shared})
    change = LABEL_FORMS[form](label)
    refusal = _refusal(lambda: scene.agent.nodes.compare_and_set(other, {}, change))
    assert "POLICY_DENIED" in refusal
    query = f"MATCH (n:{label} {{name: '{name}'}}) RETURN n.body AS body"
    assert scene.agent.query.cypher_read(query) == [{"body": "true"}]


def test_the_system_identity_writes_and_removes_a_record(scene: Scene) -> None:
    for label in KINDS:
        target = scene.record(label)
        assert scene.system.nodes.compare_and_set(target.node, {}, {"text": "new"})
        scene.system.nodes.remove(target.node)
        assert not scene.system.nodes.has(target.node)


def test_only_the_system_removes_a_graph_that_holds_a_record() -> None:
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
        record = "approval-receipt:one"
        system.nodes.add("note", {"type": "Note", "_shared_scope": "commons"})
        without_the_record = system.lifecycle.to_msgpack()
        system.nodes.add(record, {"type": "ApprovalReceipt"})
        removals = {
            "delete": lambda: agent.tenants.delete(graph),
            "the same delete again": lambda: agent.tenants.delete(graph),
            "clear": agent.graph.clear,
            "SPARQL drop": lambda: agent.apply_mutation(UPDATE, "DROP ALL"),
            "SPARQL clear": lambda: agent.apply_mutation(UPDATE, "CLEAR DEFAULT"),
        }
        for name, remove in removals.items():
            # A SPARQL clear by nobody who owns the graph is refused before (R760.9).
            refusal = _refusal(remove)
            assert "POLICY_DENIED" in refusal or "holds rows of others" in refusal, name
            assert system.nodes.has(record), name
            assert agent.nodes.has("note"), name
        # An import replaces the rows its caller reads and leaves every other one
        # (R760.9).
        kept = system.nodes.properties(record)
        agent.lifecycle.from_msgpack(without_the_record)
        assert system.nodes.properties(record) == kept
        assert agent.nodes.has("note")
        # Without a record the graph is the administrator's to delete.
        system.nodes.remove(record)
        agent.tenants.delete(graph)
        # The System deletes a graph with its records.
        system.tenants.create(graph, graph_type="Global")
        system.nodes.add(record, {"type": "ApprovalReceipt"})
        system.tenants.delete(graph)
        system.tenants.create(graph, graph_type="Global")
        assert not system.nodes.has(record)
        system.tenants.delete(graph)


def test_a_refused_delete_of_a_graph_leaves_it_whole_after_a_restart(
    tmp_path: Path,
) -> None:
    graph, record = "record-restart", "approval-receipt:one"

    def connect(socket: str, agent: str | None = None) -> SyncMedullaClient:
        who = {} if agent is None else {"agent_id": agent}
        return SyncMedullaClient.connect(
            socket_path=socket,
            auth_secret=AUTH_SECRET,
            graph_name=graph,
            verified_context=request_context(**who),
        )

    with engine_on(tmp_path) as socket:
        with SyncMedullaClient.connect(
            socket_path=socket,
            auth_secret=AUTH_SECRET,
            verified_context=bootstrap_context(),
        ) as first:
            first.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        with connect(socket) as system, connect(socket, AGENT) as agent:
            system.tenants.create(graph, graph_type="Global")
            register_commons_agents(
                AGENT, graph=graph, socket_path=socket, auth_secret=AUTH_SECRET
            )
            system.nodes.add(record, {"type": "ApprovalReceipt"})
            assert "POLICY_DENIED" in _refusal(lambda: agent.tenants.delete(graph))
    with engine_on(tmp_path) as socket:
        with connect(socket) as system, connect(socket, AGENT) as agent:
            assert system.nodes.has(record)
            assert "POLICY_DENIED" in _refusal(lambda: agent.tenants.delete(graph))
            system.tenants.delete(graph)
    with engine_on(tmp_path) as socket, connect(socket) as system:
        system.tenants.create(graph, graph_type="Global")
        assert not system.nodes.has(record)
