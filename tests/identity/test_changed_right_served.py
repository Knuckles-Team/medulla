"""A changed right acts on the next read (MEDULLA-IDENTITY-R943).

The person keeps one session open. A right is given and taken away while nothing is
written to the graph, so no kept view, projection or answer is retired by a write, and
every read way must follow the right at once.
"""

from __future__ import annotations

import os
import uuid
from collections.abc import Awaitable, Callable
from typing import Any

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    register_commons_agents,
    request_context,
)

from identity.row_sight_setup import register_marking
from medulla.client import (
    EngineResponseError,
    KnowledgeGraphQuery,
    MedullaClient,
    SyncMedullaClient,
)

AUTHOR = "usr:right-author"
VECTOR = [0.25, 0.5, 0.75, 1.0]
PLAIN = ("uql", "uql_text", "cypher", "sql", "sparql", "node", "vector", "stream")
# A call of a stored query writes its result, so it is tried apart from the plain reads:
# the write would retire what they keep.
STORED = ("stored",)


async def _connect(principal: str, **claims: Any) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(agent_id=principal, **claims),
    )


def _system() -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )


def _register(
    person: str,
    role: str | dict[str, Any] = "Agent",
    teams: tuple[str, ...] = (),
    roles: tuple[str, ...] = (),
) -> None:
    system = _system()
    try:
        system.consensus.register_identity(
            person,
            role,
            list(teams),
            ["commons-access", *roles],
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
    finally:
        system.close()


async def _stored_query(client: MedullaClient, op: str, params: dict[str, Any]) -> Any:
    return await client._send(
        f"StoredQuery{op}", params, None, idempotency_key=uuid.uuid4().hex
    )


async def _sees(
    client: MedullaClient, node: str, word: str, tried: tuple[str, ...]
) -> dict[str, bool]:
    """Which read ways answer with the node."""

    async def stream(label: str) -> int:
        """The size of the batch: its rows carry digests, not the ids of the graph."""
        query: KnowledgeGraphQuery = {
            "family": "graph",
            "label": label,
            "limit": 10,
        }
        return len((await client.knowledge.pull(query, batch_size=10))["payload"])

    ways: dict[str, Callable[[], Awaitable[Any]]] = {
        "uql": lambda: client.query.uql(f"MATCH (:Right_{word})"),
        "uql_text": lambda: client.query.uql(f"MATCH () |> TEXT '{word}' |> LIMIT 5"),
        "cypher": lambda: client.query.cypher_read(
            f"MATCH (n) WHERE n.word = '{word}' RETURN n.id AS id"
        ),
        "sql": lambda: client.query.sql(f"SELECT id FROM nodes WHERE id = '{node}'"),
        "sparql": lambda: client.rdf.sparql(f"SELECT ?s WHERE {{ ?s ?p '{word}' }}"),
        "node": lambda: client.nodes.properties(node),
        "vector": lambda: client.graph.semantic_search(VECTOR, 1000),
        "stream": lambda: stream(f"Right_{word}"),
        "stored": lambda: _stored_query(
            client, "Call", {"name": f"q_{word}", "version": None, "args": {}}
        ),
    }
    assert set(ways) == {*PLAIN, *STORED}
    seen: dict[str, bool] = {}
    for way in tried:
        answer = await ways[way]()
        if way == "stream":
            seen[way] = answer != await stream(f"Never{word}")
        else:
            seen[way] = (word if way == "node" else node) in str(answer)
    return seen


# How each right is given and taken: the properties that hang the row on the right, and
# the registration of the person who holds it.
RIGHTS: dict[str, tuple[dict[str, Any], dict[str, Any]]] = {
    "team": ({"_grants": "team:right-blue"}, {"teams": ("right-blue",)}),
    "role": (
        {
            "source_access_public": False,
            "source_access_read_roles": ["suite:right-reader"],
        },
        {"roles": ("suite:right-reader",)},
    ),
    "manager": ({}, {"role": {"Manager": {"subordinates": [AUTHOR]}}}),
}


@pytest.mark.spec("MEDULLA-IDENTITY-R943")
@pytest.mark.parametrize("tried", [PLAIN, STORED], ids=["reads", "stored"])
@pytest.mark.parametrize("right", RIGHTS)
@pytest.mark.asyncio
async def test_a_changed_right_acts_on_the_next_read(
    right: str, tried: tuple[str, ...]
) -> None:
    properties, registration = RIGHTS[right]
    word = f"w{uuid.uuid4().hex}"
    node, person = f"right-{word}", f"usr:right-{word}"
    register_commons_agents(AUTHOR, person)
    author = await _connect(AUTHOR)
    session = await _connect(person)
    try:
        await author.nodes.add(
            node,
            {
                "type": f"Right_{word}",
                "word": word,
                "name": word,
                "_shared_scope": "private",
                **properties,
            },
        )
        await author.graph.add_embedding(node, VECTOR)
        query = {
            "name": f"q_{word}",
            "version": 1,
            "language": "uql",
            "text": f"MATCH (:Right_{word})",
            "params": {},
            "materialize": True,
            "refresh": {"kind": "period", "seconds": 3600},
            "share": "tenant",
        }
        await _stored_query(author, "Put", {"query": query})
        nobody = dict.fromkeys(tried, False)
        assert await _sees(session, node, word, tried) == nobody, "before"
        for turn in ("first", "second"):
            _register(person, **registration)
            given = await _sees(session, node, word, tried)
            assert given == dict.fromkeys(tried, True), f"{turn} time given"
            _register(person)
            assert await _sees(session, node, word, tried) == nobody, (
                f"{turn} time taken"
            )
    finally:
        await author.close()
        await session.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R943")
@pytest.mark.asyncio
async def test_a_grant_on_the_graph_taken_away_refuses_the_next_read() -> None:
    """The person keeps the role by its name, and the role loses its grant."""
    word = f"w{uuid.uuid4().hex}"
    node, person, role = f"right-{word}", f"usr:right-{word}", f"suite:right-{word}"
    graph = {"Graph": "__commons__"}
    register_commons_agents(AUTHOR)
    system = _system()
    author = await _connect(AUTHOR)
    session = await _connect(person)
    try:
        await author.nodes.add(
            node, {"type": "RightNote", "word": word, "_shared_scope": "org"}
        )
        system.rbac.add_role(role)
        system.consensus.register_identity(
            person,
            "Agent",
            [],
            [role],
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
        reads: dict[str, Callable[[], Awaitable[Any]]] = {
            "uql": lambda: session.query.uql(
                f"MATCH (:RightNote) WHERE word = '{word}'"
            ),
            "cypher": lambda: session.query.cypher_read(
                f"MATCH (n) WHERE n.word = '{word}' RETURN n.id AS id"
            ),
            "sql": lambda: session.query.sql(
                f"SELECT id FROM nodes WHERE id = '{node}'"
            ),
            "node": lambda: session.nodes.properties(node),
        }
        for _ in range(2):
            system.rbac.add_grant(role, graph, "Read")
            for way, read in reads.items():
                assert word in str(await read()), way
            assert system.rbac.remove_grant(role, graph, "Read")["removed"] is True
            for way, read in reads.items():
                with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
                    pytest.fail(f"{way} answered {await read()}")
    finally:
        await author.close()
        await session.close()
        system.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R943")
@pytest.mark.asyncio
async def test_a_tenant_that_stops_sharing_is_not_read_from_a_kept_answer() -> None:
    word = f"w{uuid.uuid4().hex}"
    node, person, link = f"right-{word}", f"usr:right-{word}", f"link-{word}"
    parent = f"tenant-{word}"
    register_commons_agents(person)
    system = _system()
    session = await _connect(person)
    query = f"MATCH (:RightNote) WHERE word = '{word}'"
    shared = {
        "node_type": "TenantParent",
        "type": "TenantParent",
        "tenant": TEST_TENANT,
        "parent": parent,
        "shared": True,
        "_owner_id": "usr:elsewhere",
        "_shared_scope": "org",
    }
    try:
        system.nodes.add(
            node,
            {
                "type": "RightNote",
                "word": word,
                "tenant": parent,
                "_owner_id": "usr:elsewhere",
                "_shared_scope": "org",
            },
        )
        system.nodes.add(link, shared)
        assert node in str(await session.query.uql(query))
        assert node in str(await session.query.uql(query)), "from the kept answer"
        system.nodes.add(link, {**shared, "shared": False})
        assert node not in str(await session.query.uql(query))
        assert word not in str(await session.nodes.properties(node))
    finally:
        system.nodes.remove(link)
        await session.close()
        system.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R943")
@pytest.mark.parametrize("way", ["uql", "unified", "cypher", "graphql"])
@pytest.mark.asyncio
async def test_a_marking_that_is_not_held_any_more_hides_the_row(way: str) -> None:
    """The answer kept for the request with the marking is not given to the other."""
    word = f"w{uuid.uuid4().hex}"
    node, person = f"right-{word}", f"usr:right-{word}"
    register_commons_agents(person)
    system = _system()
    held = await _connect(person, scopes=["*", "marking:right-secret"])
    lost = await _connect(person)
    ways: dict[str, Callable[[MedullaClient], Awaitable[Any]]] = {
        "uql": lambda client: client.query.uql(f"MATCH (:Right_{word})"),
        "unified": lambda client: client.query.unified(
            [{"Scan": {"label": f"Right_{word}"}}]
        ),
        "cypher": lambda client: client.query.cypher_read(
            f"MATCH (n) WHERE n.word = '{word}' RETURN n.id AS id"
        ),
        "graphql": lambda client: client.query.graphql(f"{{ Right_{word} {{ id }} }}"),
    }
    read = ways[way]
    try:
        register_marking(system, "right-secret")
        system.nodes.add(
            node,
            {
                "type": f"Right_{word}",
                "word": word,
                "_owner_id": "usr:elsewhere",
                "_shared_scope": "org",
                "_markings": ["right-secret"],
            },
        )
        assert node in str(await read(held))
        try:
            answer = str(await read(lost))
        except EngineResponseError as refused:
            answer = str(refused)
        assert node not in answer
        assert node in str(await read(held))
    finally:
        await held.close()
        await lost.close()
        system.close()
