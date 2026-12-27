"""What the engine keeps of an answer is kept for one reader, one version and one time.

Every read way is asked twice, so the second answer may come from what the first left.
Then exactly one thing changes, without a write to the graph, and the next answer must
be the one a fresh reader would get (MEDULLA-IDENTITY-R943).
"""

from __future__ import annotations

import json
import os
import time
import uuid
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from dataclasses import dataclass
from typing import Any

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    register_commons_agents,
    request_context,
)

from identity.row_sight_setup import _text, register_marking
from medulla.client import EngineResponseError, SyncMedullaClient

MARKING = "kept-answers"
#: The bound of `ingest.acl_stale_after_s` the test engine runs with (the default).
STALE_AFTER_MS = 3_600_000
SECOND_NS = 1_000_000_000


def _connect(
    agent: str = TEST_AGENT_ID, *scopes: str, principal: str | None = None
) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(
            agent_id=agent, principal=principal, scopes=["*", *scopes]
        ),
    )


@dataclass
class Kept:
    """One row with a secret in its name, and the people who read it."""

    word: str
    person: str
    system: SyncMedullaClient
    clients: list[SyncMedullaClient]

    def reader(self, *scopes: str) -> SyncMedullaClient:
        client = _connect(self.person, *scopes)
        self.clients.append(client)
        return client

    def register(
        self, teams: tuple[str, ...] = (), roles: tuple[str, ...] = ()
    ) -> None:
        self.system.consensus.register_identity(
            self.person,
            "Agent",
            list(teams),
            ["commons-access", *roles],
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )

    def write(self, **sharing: Any) -> None:
        """The row, and a glossary term, both shared the same way."""
        term = {
            "scheme": "urn:scheme:kept",
            "pref_label": self.word,
            "definition": "A term with a secret name.",
            "status": "approved",
        }
        rows = {
            f"row-{self.word}": {"type": "KeptNote"},
            f"term-{self.word}": {
                "type": "https://knuckles-team.github.io/ontology/catalog#CatalogGlossaryTerm",
                "record": json.dumps(term),
            },
        }
        for node, properties in rows.items():
            self.system.nodes.add(
                node,
                {
                    "word": self.word,
                    "name": self.word,
                    "_owner_id": "usr:elsewhere",
                    "_shared_scope": "org",
                    **properties,
                    **sharing,
                },
            )

    def told(
        self,
        client: SyncMedullaClient,
        ways: dict[str, Callable[[SyncMedullaClient, str], Any]] | None = None,
    ) -> set[str]:
        """The read ways that tell the row, each asked twice."""
        told = set()
        for way, read in (ways or WAYS).items():
            first, second = (self._ask(read, client) for _ in range(2))
            assert first == second, f"{way} changed its answer"
            if first:
                told.add(way)
        return told

    def _ask(
        self, read: Callable[[SyncMedullaClient, str], Any], client: SyncMedullaClient
    ) -> bool:
        try:
            answer = read(client, self.word)
        except EngineResponseError as refused:
            answer = str(refused)
        return f"row-{self.word}" in _text(answer) or f"term-{self.word}" in _text(
            answer
        )


def _glossary(client: SyncMedullaClient, word: str) -> Any:
    op = {"op": "search", "text": word, "kinds": ["CatalogGlossaryTerm"]}
    return client._send("CatalogRead", {"op": op}, None)


#: Every read way whose answer, copy or index the engine keeps.
WAYS: dict[str, Callable[[SyncMedullaClient, str], Any]] = {
    "uql": lambda c, w: c.query.uql(f"MATCH (:KeptNote) WHERE word = '{w}'"),
    "uql_text": lambda c, w: c.query.uql(f"MATCH () |> TEXT '{w}' |> LIMIT 5"),
    "unified": lambda c, _: c.query.unified([{"Scan": {"label": "KeptNote"}}]),
    "cypher": lambda c, w: c.query.cypher_read(
        f"MATCH (n) WHERE n.word = '{w}' RETURN n.id AS id"
    ),
    "graphql": lambda c, _: c.query.graphql("{ KeptNote { id } }"),
    "sql": lambda c, w: c.query.sql(f"SELECT id FROM nodes WHERE word = '{w}'"),
    "sparql": lambda c, w: c.rdf.sparql(f"SELECT ?s WHERE {{ ?s ?p '{w}' }}"),
    "glossary": _glossary,
}


@contextmanager
def _kept() -> Iterator[Kept]:
    word = f"w{uuid.uuid4().hex}"
    person = f"usr:kept-{word}"
    register_commons_agents(person)
    system = _connect(TEST_AGENT_ID, f"marking:{MARKING}")
    kept = Kept(word, person, system, [system])
    try:
        yield kept
    finally:
        for node in (f"row-{word}", f"term-{word}"):
            system.nodes.remove(node)
        for client in kept.clients:
            client.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R943")
def test_no_way_gives_the_answer_kept_for_a_request_with_the_marking() -> None:
    with _kept() as kept:
        register_marking(kept.system, MARKING)
        kept.write(_markings=[MARKING])
        held, lost = kept.reader(f"marking:{MARKING}"), kept.reader()
        assert kept.told(held) == set(WAYS)
        assert kept.told(lost) == set()
        assert kept.told(held) == set(WAYS)


@pytest.mark.spec("MEDULLA-IDENTITY-R943")
def test_no_way_gives_the_answer_kept_under_other_rights() -> None:
    with _kept() as kept:
        kept.write(_shared_scope="private", _grants="team:kept-blue")
        session = kept.reader()
        for _ in range(2):
            kept.register(teams=("kept-blue",))
            assert kept.told(session) == set(WAYS)
            kept.register()
            assert kept.told(session) == set()


def _stored(refresh: dict[str, Any]) -> Callable[[SyncMedullaClient, str], Any]:
    """The call of a query with a stored result; its first call stores the query."""

    def read(client: SyncMedullaClient, word: str) -> Any:
        name = f"{refresh['kind']}_{word}"
        query = {
            "name": name,
            "version": 1,
            "language": "uql",
            "text": f"MATCH (:KeptNote) WHERE word = '{word}'",
            "params": {},
            "materialize": True,
            "refresh": refresh,
        }
        client._send("StoredQueryPut", {"query": query}, None)
        call = {"name": name, "version": 1, "args": {}}
        return client._send("StoredQueryCall", call, None)

    return read


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R770.9")
def test_a_withdrawn_share_ends_every_kept_answer() -> None:
    """Share, ask, withdraw, ask again: also a result kept for a period ends at once."""
    ways = {
        **WAYS,
        "stored": _stored({"kind": "on_change"}),
        "stored_for_a_period": _stored({"kind": "period", "seconds": 3600}),
    }
    with _kept() as kept:
        kept.write(_shared_scope="private")
        session = kept.reader()
        rows = (f"row-{kept.word}", f"term-{kept.word}")
        for _ in range(2):
            for row in rows:
                kept.system.rbac.share_grant(row, "tenant", [kept.person])
            assert kept.told(session, ways) == set(ways)
            for row in rows:
                kept.system.rbac.share_revoke(row)
            assert kept.told(session, ways) == set()


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
def test_no_way_tells_a_record_its_source_closes_to_the_reader() -> None:
    """The keys of the source decide, whatever scope the row names beside them."""
    with _kept() as kept:
        kept.register(roles=("suite:kept-reader",))
        closed = {"source_access_public": False, "source_classification": "internal"}
        session = kept.reader()
        kept.write(**closed, source_access_read_roles=["suite:somebody-else"])
        assert kept.told(session) == set()
        kept.write(**closed, source_access_read_roles=["suite:kept-reader"])
        assert kept.told(session) == set(WAYS)


@pytest.mark.spec("MEDULLA-IDENTITY-R943")
def test_a_record_that_closes_by_time_is_not_told_from_a_kept_answer() -> None:
    """A confidential record closes when its last synchronization is too old.

    Nothing is written in between, so only the time retires what is kept.
    """
    with _kept() as kept:
        kept.register(roles=("suite:kept-reader",))
        closes_at = int(time.time() * 1000) + 15_000
        kept.write(
            source_access_public=False,
            source_access_read_roles=["suite:kept-reader"],
            source_classification="confidential",
            acl_synced_at_ms=closes_at - STALE_AFTER_MS,
        )
        # An open row made from the record: a bundle names the record as its proof.
        kept.system.nodes.add(
            f"made-{kept.word}",
            {"type": "document", "name": f"beacon{kept.word}", "_shared_scope": "org"},
        )
        kept.system.edges.add(
            f"made-{kept.word}",
            f"row-{kept.word}",
            {"relationship": "DERIVED_FROM"},
        )
        session = kept.reader()
        assert kept.told(session) == set(WAYS)
        proof = [_bundle(session, kept.word) for _ in range(2)]
        assert all(f"row-{kept.word}" in told for told in proof)
        assert time.time() * 1000 < closes_at, "the reads took longer than the record"
        time.sleep(max(0.0, closes_at / 1000 - time.time()) + 0.05)
        assert kept.told(session) == set()
        bundle = _bundle(session, kept.word)
        assert f"made-{kept.word}" in bundle
        assert f"row-{kept.word}" not in bundle
        kept.system.nodes.remove(f"made-{kept.word}")


def _bundle(client: SyncMedullaClient, word: str) -> str:
    budget = {
        "window_tokens": 400,
        "reserved_output_tokens": 0,
        "caller_ceiling_tokens": None,
        "money_ceiling_micro": None,
        "price_micro_per_token": None,
        "latency_ceiling_ms": None,
        "tokens_per_second": None,
    }
    request = {
        "query_text": f"beacon{word}",
        "query_embedding": [],
        "budget": budget,
        "tokenizer_id": "bytes-estimate",
        "tokenizer_version": "1",
        "mode": "lexical",
        "top_n": 16,
    }
    return _text(client._send("ContextCompile", {"request": request}, None))


@pytest.mark.spec("MEDULLA-IDENTITY-R943")
def test_no_way_gives_the_answer_kept_for_another_principal() -> None:
    """One agent carries two people, and a private unit belongs to one of them.

    A deployed engine admits one tenant, so the tenant alone cannot differ between two
    requests; the key is compared for it in `carrier.rs`.
    """
    word = f"w{uuid.uuid4().hex}"
    unit, near = f"unit-{word}", f"near-{word}"
    system = _connect()
    owner, other = (_connect(principal=f"usr:{who}-{word}") for who in ("a", "b"))
    ways: dict[str, Callable[[SyncMedullaClient], Any]] = {
        "uql": lambda c: c.query.uql(f"MATCH (:KnowledgeUnit) WHERE word = '{word}'"),
        "unified": lambda c: c.query.unified([{"Scan": {"label": "KnowledgeUnit"}}]),
        "cypher": lambda c: c.query.cypher_read(
            f"MATCH (n) WHERE n.word = '{word}' RETURN n.id AS id"
        ),
        "sql": lambda c: c.query.sql(f"SELECT id FROM nodes WHERE word = '{word}'"),
        "sparql": lambda c: c.rdf.sparql(f"SELECT ?s WHERE {{ ?s ?p '{word}' }}"),
        "graphql": lambda c: c.query.graphql("{ KnowledgeUnit { id } }"),
        "text": lambda c: c.query.uql(f"MATCH () |> TEXT 'beacon{word}' |> LIMIT 9"),
        "bundle": lambda c: _bundle(c, word),
        "neighbours": lambda c: c._send("GetNeighbors", {"node_id": near}, None),
    }
    try:
        system.nodes.add(
            unit,
            {
                "node_type": "KnowledgeUnit",
                "owner": f"usr:a-{word}",
                "owner_tenant": TEST_TENANT,
                "version": 1,
                "share_scope": "private",
                "word": word,
                "name": f"beacon{word}",
            },
        )
        system.nodes.add(near, {"type": "KeptNote", "_shared_scope": "org"})
        system.edges.add(near, unit, {"relationship": "ABOUT"})
        for way, read in ways.items():
            for _ in range(2):
                assert unit in _text(read(owner)), way
                try:
                    answer = _text(read(other))
                except EngineResponseError as refused:
                    # SQL knows no column, and GraphQL no type, that no row of the
                    # reader has.
                    unknown = {"sql": "No field named", "graphql": "no node type"}
                    assert unknown[way] in str(refused), way
                    continue
                assert unit not in answer, way
    finally:
        for node in (unit, near):
            system.nodes.remove(node)
        for client in (system, owner, other):
            client.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R943")
def test_a_named_projection_is_known_only_to_the_reader_that_made_it() -> None:
    with _kept() as kept:
        register_marking(kept.system, MARKING)
        kept.write(_markings=[MARKING])
        held, lost = kept.reader(f"marking:{MARKING}"), kept.reader()
        name = f"g{kept.word}"
        make = (
            f"CALL gds.graph.project('{name}', {{}}) YIELD graphName RETURN graphName"
        )
        names = "CALL gds.graph.list() YIELD graphName RETURN graphName"
        there = f"CALL gds.graph.exists('{name}') YIELD exists RETURN exists"
        drop = f"CALL gds.graph.drop('{name}') YIELD exists RETURN exists"
        rank = f"CALL gds.pageRank({{graphName: '{name}'}}) YIELD nodeId RETURN nodeId"
        held.query.cypher_read(make)
        assert name not in _text(lost.query.cypher_read(names))
        assert "True" not in _text(lost.query.cypher_read(there))
        assert "True" not in _text(lost.query.cypher_read(drop))
        with pytest.raises(EngineResponseError, match="does not exist"):
            lost.query.cypher_read(rank)
        assert name in _text(held.query.cypher_read(names))
        assert "True" in _text(held.query.cypher_read(drop))
        # The catalog changed without a write, and its answers follow at once.
        assert name not in _text(held.query.cypher_read(names))


@pytest.mark.spec("MEDULLA-IDENTITY-R943")
def test_a_repeated_scan_of_a_series_shows_the_appended_point() -> None:
    series = f"kept-{uuid.uuid4().hex}"
    query = f"TSSCAN ['{series}'] FROM 0 TO 100"
    client = _connect()
    try:
        client.timeseries.append(series, [(SECOND_NS, [1.0])])
        first = _text(client.query.uql(query))
        assert f"{series}@{SECOND_NS}" in first
        assert _text(client.query.uql(query)) == first
        client.timeseries.append(series, [(2 * SECOND_NS, [2.0])])
        assert f"{series}@{2 * SECOND_NS}" in _text(client.query.uql(query))
    finally:
        client.close()
