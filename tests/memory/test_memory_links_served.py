"""A memory is written with its links, its vector and its author in one commit.

The owner is the person. The author comes from the verified request alone: a request
that acts under an agent-run delegation writes as that agent, every other one as the
person.
"""

from __future__ import annotations

import json
import os
import time
import uuid
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import msgpack
import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    bootstrap_context,
    find_server_binary,
    register_commons_agents,
    request_context,
    spawn_server,
    stop_server,
    strict_server_env,
    wait_for_server,
)

from medulla.client import EngineResponseError, SyncMedullaClient

GRAPH = "__commons__"
ROW = "MEDULLA-DECISION-ENGINE-R651.13"
AUTHOR = "MEDULLA-DECISION-ENGINE-R651.14"
VECTOR = [1.0, 0.0, 0.0, 0.0]
pytestmark = pytest.mark.no_engine  # The file has an engine of its own.
SECRET = "synthetic-memory-links-secret"  # nosec B105  # sanitizer:ignore synthetic
# What a person of the desk may do. Nobody of them is an administrator.
RIGHTS = [
    *("kg:read", "graph:read", "edge:read", "edge:write", "identity:self"),
    *(
        "memory:read",
        "memory:write",
        "node:read",
        "node:write",
        "query:read",
        "query:unified",
    ),
]
UNKNOWN = "MEMORY_LINK_TARGET_UNKNOWN"


def connect(socket_path: str, context: dict[str, object]) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret=SECRET,
        graph_name=GRAPH,
        verified_context=context,
    )


def identity(socket_path: str, family: str, op: str, request: dict[str, Any]) -> None:
    """One operation on the identity store, by its administrator."""
    body = {"family": family, "op": op, "request": request}
    with connect(socket_path, request_context(scopes=["identity:admin"])) as admin:
        admin._send("Identity", {"op": body}, None)


class Desk:
    """Two persons, and an agent that runs for the first one."""

    def __init__(self, socket_path: str) -> None:
        self.socket_path = socket_path
        self.word = uuid.uuid4().hex
        self.ada, self.bea = f"usr:ada-{self.word}", f"usr:bea-{self.word}"
        self.agent = f"agent-{self.word}"
        self.host = f"svc:host-{self.word}"
        register_commons_agents(
            self.bea,
            self.host,
            socket_path=socket_path,
            auth_secret=SECRET,
        )
        self.system = self.connect(request_context())
        self._sign_up(self.ada)
        self.person = self.connect(self.claims(self.ada))
        self.other = self.connect(self.claims(self.bea))

    def _sign_up(self, person: str) -> None:
        """Give the person a record in the store that backs what it delegates."""
        role = f"role-{self.word}"
        user = {"principal_id": person, "username": role, "kind": "human"}
        reach = [
            {"resource": {"Graph": GRAPH}, "action": action, "effect": "Allow"}
            for action in ("Read", "Write")
        ]
        held = {"role_id": role, "name": role, "scopes": RIGHTS, "graph_grants": reach}
        identity(self.socket_path, "access", "upsert_role", held)
        identity(self.socket_path, "user", "create", {**user, "roles": [role]})

    @staticmethod
    def claims(who: str, *more: str) -> dict[str, object]:
        return request_context(agent_id=who, scopes=[*RIGHTS, *more])

    def connect(self, context: dict[str, object]) -> SyncMedullaClient:
        return connect(self.socket_path, context)

    def run_of_agent(
        self, *, own: bool = False, named: bool = True
    ) -> tuple[SyncMedullaClient, str]:
        """A client that acts for ada inside one run of the agent. ``own``: ada's own
        session names the delegation, not a host that acts for others. ``named``: the
        delegation says which agent runs."""
        run, delegation = f"run-{uuid.uuid4().hex}", f"dlg-{uuid.uuid4().hex}"
        record = {
            "tenant": TEST_TENANT,
            "principal": self.ada,
            "tool": "",
            "kind": "agent_run",
            "run_id": run,
            **({"agent": self.agent} if named else {}),
            "operations": [
                *("memory:read", "memory:write", "node:read", "node:write"),
                "query:unified",
            ],
            "expires_at": int(time.time() * 1000) + 600_000,
        }
        request = {"work_item_id": delegation, "record": record}
        op = {"family": "delegation", "op": "record", "request": request}
        self.person._send("Identity", {"op": op}, GRAPH)
        host = self.claims(*([self.ada] if own else [self.host, "identity:delegate"]))
        return self.connect({**host, "delegation_id": delegation}), run

    def row(self, client: SyncMedullaClient, **more: object) -> str:
        node = f"thing-{uuid.uuid4().hex}"
        client.nodes.add(node, {"type": "Service", **more})
        return node


def remember(
    client: SyncMedullaClient, text: str, links: list[tuple[str, str]], **more: Any
) -> str:
    name = more.pop("memory_id", f"m-{uuid.uuid4().hex}")
    for_agent = more.pop("for_agent", None)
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
    if for_agent is not None:
        request["for_agent"] = for_agent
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
    hits = (
        answer["hits"]
        if isinstance(answer, dict)
        else answer.model_dump(exclude_defaults=True)["hits"]
    )
    return {hit["record"]["memory_id"]: hit for hit in hits}


@pytest.fixture(scope="module")
def engine(tmp_path_factory: pytest.TempPathFactory) -> Iterator[str]:
    """An engine with an identity store: what a person delegates is backed by it."""
    root = tmp_path_factory.mktemp("links")
    (root / "persist").mkdir()
    binary = find_server_binary()
    assert binary, "supply a prebuilt full MEDULLA_TEST_BINARY"
    socket_path, log = str(root / "engine.sock"), root / "engine.log"
    env = strict_server_env(
        str(root / "security"), auth_secret=SECRET, persist_dir=str(root / "persist")
    )
    env["MEDULLA_ENCRYPTION_KEY"] = "synthetic-memory-links-key"
    process = spawn_server(
        [binary, "--socket-path", socket_path], env={**os.environ, **env}, log_path=log
    )
    try:
        wait_for_server(process, socket_path, name="links engine", log_path=log)
        with connect(socket_path, bootstrap_context()) as client:
            client.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        first = {"mode": "local", "admin_username": "admin"}
        password = {"admin_password": "synthetic-links-passphrase-01"}  # nosec B105
        identity(socket_path, "config", "initialize", {**first, **password})
        yield socket_path
    finally:
        stop_server(process, name="links engine", log_path=log)


@pytest.fixture
def desk(engine: str) -> Desk:
    return Desk(engine)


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
    open_, hidden = (
        desk.row(desk.system, _shared_scope="org"),
        desk.row(desk.other, _shared_scope="private"),
    )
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
    # An unknown relation is no valid request, so the client does not sign it.
    refused = ValueError if links[0][0] == "owns" else EngineResponseError
    with pytest.raises(refused):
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
def test_a_session_that_names_its_own_run_writes_as_the_agent(desk: Desk) -> None:
    client, run = desk.run_of_agent(own=True)
    name = remember(client, "she likes tea", [])
    expected = {"kind": "agent", "agent": desk.agent, "run_id": run}
    assert recalled(desk.person)[name]["author"] == expected
    # The run holds the memory and node operations of its delegation and no more, though
    # the session of ada has them.
    desk.person.tenants.list()
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        client.tenants.list()


@pytest.mark.spec(AUTHOR)
def test_without_sign_in_the_author_is_kept_as_stated(tmp_path: Path) -> None:
    import test_native_no_auth_served as native

    states = {"agent": "agent-notes", "run_id": "run-1"}
    with native.server(tmp_path) as sock:

        def client(**more: Any) -> SyncMedullaClient:
            return SyncMedullaClient.connect(
                auth_mode="none", tcp_addr=f"{sock[0]}:{sock[1]}", **more
            )

        owner, run = client(), client(agent_run=states)
        by_owner = remember(owner, "I like tea", [], tenant="local")
        by_run = remember(run, "she likes tea", [], tenant="local")
        hits = recalled(owner)
        assert hits[by_owner]["author"] == {"kind": "person"}
        assert hits[by_run]["author"] == {"kind": "agent", "stated": True, **states}
        # A stated run keeps the bounds of a verified one.
        node = node_of(owner, by_owner)
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            run.nodes.compare_and_set(node, {}, {"text": "I like coffee"})
        with pytest.raises(EngineResponseError, match="MEMORY_LINK_NOT_ALLOWED"):
            remember(run, "coffee", [("replaces", node)], tenant="local")


@pytest.mark.spec(AUTHOR)
def test_an_engine_with_sign_in_takes_no_stated_run(tmp_path: Path) -> None:
    import test_native_no_auth_served as native
    from conftest import strict_server_env

    run = {"agent": "agent-notes", "run_id": "run-1"}
    stated = "anon1." + json.dumps({"idempotency_key": "one", "run": run})
    plain = "anon1." + json.dumps({"idempotency_key": "one"})
    secret = "synthetic-stated-run-secret"  # nosec B105
    with native.server(
        tmp_path,
        mode="authenticated",
        extra_env=strict_server_env(str(tmp_path / "security"), auth_secret=secret),
        extra_args=["--auth-secret", secret],
    ) as sock:
        for method, params in (
            ("GetNodeProperties", {"node_id": "n"}),
            ("AddNode", {"node_id": "n", "properties_msgpack": b"\x80"}),
        ):
            # Without a token nobody is let in, and a statement helps nobody.
            said = [
                native.rpc(sock, method, params, token=token).get("error")
                for token in ("", plain, stated)
            ]
            assert "AUTHENTICATION_REQUIRED" in str(said[0]), said
            assert all(said), said
            assert said[1] == said[2], said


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
        with pytest.raises(ValueError, match="unknown field `author`"):
            remember(writer, "forged", [], author={"kind": "person"})
        made = msgpack.packb(forged)
        for method, params in (
            ("StartTrajectory", {"props_msgpack": made}),
            (
                "CreateSummaryNode",
                {"level": 1, "child_ids": [node], "props_msgpack": made},
            ),
        ):
            with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
                writer._send(method, params, GRAPH)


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
    held = desk.claims(desk.ada, f"marking:{mark}")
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
