"""A memory is written with its links, its vector and its author in one commit.

The owner is the person. The author comes from the verified request alone: a request
that acts under an agent-run delegation writes as that agent, every other one as the
person.
"""

from __future__ import annotations

import os
import time
import uuid
from collections.abc import Iterator
from typing import Any

import pytest
from conftest import TEST_TENANT, register_commons_agents, request_context

from medulla.client import EngineResponseError, SyncMedullaClient

GRAPH = "__commons__"
ROW = "MEDULLA-DECISION-ENGINE-R651.13"
AUTHOR = "MEDULLA-DECISION-ENGINE-R651.14"
VECTOR = [1.0, 0.0, 0.0, 0.0]
UNKNOWN = "MEMORY_LINK_TARGET_UNKNOWN"


class Desk:
    """Two persons, and an agent that runs for the first one."""

    def __init__(self) -> None:
        self.word = uuid.uuid4().hex
        self.ada, self.bea = f"usr:ada-{self.word}", f"usr:bea-{self.word}"
        self.agent = f"agent-{self.word}"
        self.host = f"svc:host-{self.word}"
        register_commons_agents(self.ada, self.bea, self.host)
        self.system = self.connect(request_context())
        self.person = self.connect(request_context(agent_id=self.ada))
        self.other = self.connect(request_context(agent_id=self.bea))

    @staticmethod
    def connect(context: dict[str, object]) -> SyncMedullaClient:
        return SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name=GRAPH,
            verified_context=context,
        )

    def run_of_agent(self) -> tuple[SyncMedullaClient, str]:
        """A client that acts for ada inside one run of the agent."""
        run, delegation = f"run-{uuid.uuid4().hex}", f"dlg-{uuid.uuid4().hex}"
        record = {
            "tenant": TEST_TENANT,
            "principal": self.ada,
            "tool": "",
            "kind": "agent_run",
            "run_id": run,
            "agent": self.agent,
            "operations": ["memory:read", "memory:write", "node:read", "node:write"],
            "expires_at": int(time.time() * 1000) + 600_000,
        }
        request = {"work_item_id": delegation, "record": record}
        op = {"family": "delegation", "op": "record", "request": request}
        self.person._send("Identity", {"op": op}, GRAPH)
        host = request_context(agent_id=self.host)
        return self.connect({**host, "delegation_id": delegation}), run

    def row(self, client: SyncMedullaClient, **more: object) -> str:
        node = f"thing-{uuid.uuid4().hex}"
        client.nodes.add(node, {"type": "Service", **more})
        return node


def remember(
    client: SyncMedullaClient, text: str, links: list[tuple[str, str]], **more: Any
) -> str:
    name = more.pop("memory_id", f"m-{uuid.uuid4().hex}")
    record = {
        "memory_id": name,
        "tenant": TEST_TENANT,
        "kind": "fact",
        "tier": "semantic",
        "text": text,
        "timestamp_ms": 1_000,
        "importance": 1.0,
        **more,
    }
    request: dict[str, Any] = {
        "record": record,
        "embedding": VECTOR,
        "links": [{"relation": rel, "target": to} for rel, to in links],
    }
    client._send("MemoryRemember", {"request": request}, GRAPH)
    return name


def node_of(client: SyncMedullaClient, name: str) -> str:
    found = [node for node in client.nodes.ids() if node.endswith(f":{name}")]
    assert len(found) == 1, found
    return found[0]


def recalled(client: SyncMedullaClient) -> dict[str, Any]:
    request = {"query_embedding": VECTOR, "budget": 100_000}
    answer = client._send("MemoryRecall", {"request": request}, GRAPH)
    answer = getattr(answer, "payload", answer)
    hits = answer["hits"] if isinstance(answer, dict) else answer.model_dump()["hits"]
    return {hit["record"]["memory_id"]: hit for hit in hits}


@pytest.fixture
def desk() -> Iterator[Desk]:
    yield Desk()


@pytest.mark.spec(ROW)
def test_record_links_and_vector_are_there_together(desk: Desk) -> None:
    thing = desk.row(desk.system, _shared_scope="org")
    name = remember(desk.person, "ada chose the blue one", [("about", thing)])
    node = node_of(desk.person, name)
    assert desk.person.nodes.neighbors(node) == [thing]
    assert name in recalled(desk.person)
    assert node not in desk.other.nodes.predecessors(thing)
    assert name not in recalled(desk.other)


@pytest.mark.spec(ROW)
def test_a_hidden_target_answers_like_an_absent_one_and_nothing_is_kept(
    desk: Desk,
) -> None:
    open_, hidden = desk.row(desk.system, _shared_scope="org"), desk.row(desk.other)
    said = set()
    for target in (hidden, f"thing-{uuid.uuid4().hex}"):
        name = f"m-{uuid.uuid4().hex}"
        links = [("about", open_), ("about", target)]
        with pytest.raises(EngineResponseError, match=UNKNOWN) as refused:
            remember(desk.person, "a guess", links, memory_id=name)
        said.add(str(refused.value).replace(target, "<target>"))
        assert not [node for node in desk.person.nodes.ids() if name in node]
        assert name not in recalled(desk.person)
    assert len(said) == 1, said
    assert not [n for n in desk.person.nodes.predecessors(open_) if "memory:" in n]


@pytest.mark.spec(ROW)
@pytest.mark.parametrize("relation", ["replaces", "supports", "contradicts"])
def test_a_memory_speaks_of_memories_of_its_owner_only(
    desk: Desk, relation: str
) -> None:
    thing = desk.row(desk.system, _shared_scope="org")
    shared = node_of(desk.other, remember(desk.other, "bea said so", []))
    desk.other.rbac.share_grant(shared, "tenant", [desk.ada])
    for target in (thing, shared):
        with pytest.raises(EngineResponseError, match="MEMORY_LINK_NOT_ALLOWED"):
            remember(desk.person, "mine", [(relation, target)])
    own = node_of(desk.person, remember(desk.person, "first", []))
    remember(desk.person, "second", [(relation, own)])


@pytest.mark.spec(ROW)
def test_what_is_replaced_is_recalled_no_more_and_is_kept(desk: Desk) -> None:
    old = remember(desk.person, "on monday", [])
    node = node_of(desk.person, old)
    new = remember(desk.person, "on tuesday", [("replaces", node)])
    assert set(recalled(desk.person)) >= {new} and old not in recalled(desk.person)
    assert "on monday" in str(desk.person.nodes.properties(node))


@pytest.mark.spec(ROW)
@pytest.mark.parametrize(
    "links",
    [
        [("owns", "x")],
        [("remembered_for", "a"), ("remembered_for", "b")],
        [("asked_by", "a"), ("asked_by", "b")],
        [("about", f"x{n}") for n in range(65)],
    ],
)
def test_other_links_are_refused(desk: Desk, links: list[tuple[str, str]]) -> None:
    with pytest.raises(EngineResponseError):
        remember(desk.person, "mine", links)


@pytest.mark.spec(ROW)
def test_the_same_request_twice_is_one_memory_and_other_links_are_a_conflict(
    desk: Desk,
) -> None:
    one, two = (desk.row(desk.system, _shared_scope="org") for _ in range(2))
    name = remember(desk.person, "same", [("about", one)])
    node = node_of(desk.person, name)
    desk.person.edges.remove(node, one)
    remember(desk.person, "same", [("about", one)], memory_id=name)
    assert desk.person.nodes.neighbors(node) == [], "a cut link comes back"
    with pytest.raises(EngineResponseError, match="PARAMETER_INVALID"):
        remember(desk.person, "same", [("about", two)], memory_id=name)


@pytest.mark.spec(AUTHOR)
def test_the_author_is_who_the_request_was_verified_for(desk: Desk) -> None:
    by_person = remember(desk.person, "I like tea", [])
    client, run = desk.run_of_agent()
    by_agent = remember(client, "she likes tea", [])
    hits = recalled(desk.person)
    assert hits[by_person]["author"] == {"kind": "person"}
    expected = {"kind": "agent", "agent": desk.agent, "run_id": run}
    assert hits[by_agent]["author"] == expected
    row = desk.person.nodes.properties(node_of(desk.person, by_agent))
    assert row["_owner_id"] == desk.ada


@pytest.mark.spec(AUTHOR)
def test_no_other_write_sets_or_changes_an_author(desk: Desk) -> None:
    client, _run = desk.run_of_agent()
    node = node_of(desk.person, remember(client, "she likes tea", []))
    forged = {"_author_kind": "person"}
    for writer in (client, desk.person):
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            writer.nodes.compare_and_set(node, {}, forged)
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            writer.nodes.add(f"memory:{uuid.uuid4().hex}", {"type": "Memory", **forged})
        with pytest.raises(EngineResponseError):
            remember(writer, "forged", [], author={"kind": "person"})


@pytest.mark.spec(AUTHOR)
def test_an_agent_changes_nothing_the_person_wrote(desk: Desk) -> None:
    client, _run = desk.run_of_agent()
    node = node_of(desk.person, remember(desk.person, "I like tea", []))
    before = desk.person.nodes.properties(node)
    with pytest.raises(EngineResponseError, match="MEMORY_LINK_NOT_ALLOWED"):
        remember(client, "she likes coffee", [("replaces", node)])
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        client.nodes.compare_and_set(node, {}, {"text": "I like coffee"})
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        client.nodes.remove(node)
    assert desk.person.nodes.properties(node) == before
    remember(client, "she may like coffee", [("contradicts", node)])


@pytest.mark.spec(AUTHOR)
def test_what_the_person_supports_is_as_firm_as_their_own(desk: Desk) -> None:
    client, _run = desk.run_of_agent()
    node = node_of(desk.person, remember(client, "she likes tea", []))
    remember(client, "she likes green tea", [("supports", node)])
    remember(desk.person, "yes, tea", [("supports", node)])
    with pytest.raises(EngineResponseError, match="MEMORY_LINK_NOT_ALLOWED"):
        remember(client, "she likes coffee", [("replaces", node)])
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        client.nodes.remove(node)


@pytest.mark.spec(AUTHOR)
def test_only_an_agent_says_who_asked(desk: Desk) -> None:
    said = node_of(desk.person, remember(desk.person, "remember tea", []))
    client, _run = desk.run_of_agent()
    remember(client, "she likes tea", [("asked_by", said)])
    with pytest.raises(EngineResponseError, match="PARAMETER_INVALID"):
        remember(desk.person, "I like tea", [("asked_by", said)])


@pytest.mark.spec(ROW)
def test_a_mark_is_set_in_the_same_commit(desk: Desk) -> None:
    mark = f"agent-{uuid.uuid4().hex}"
    desk.system.nodes.add(
        f"marking:{mark}", {"type": "Marking", "_shared_scope": "org"}
    )
    held = request_context(agent_id=desk.ada, scopes=["*", f"marking:{mark}"])
    holder = desk.connect(held)
    record: dict[str, Any] = {
        "memory_id": f"m-{uuid.uuid4().hex}",
        "tenant": TEST_TENANT,
        "kind": "fact",
        "tier": "semantic",
        "text": "for one agent",
        "timestamp_ms": 1_000,
        "importance": 1.0,
    }
    request: dict[str, Any] = {
        "record": record,
        "embedding": VECTOR,
        "markings": [mark],
    }
    holder._send("MemoryRemember", {"request": request}, GRAPH)
    assert record["memory_id"] in recalled(holder)
    assert record["memory_id"] not in recalled(desk.person)
    with pytest.raises(EngineResponseError):
        request = {"record": {**record, "memory_id": "other"}, "markings": [mark]}
        desk.person._send("MemoryRemember", {"request": request}, GRAPH)
