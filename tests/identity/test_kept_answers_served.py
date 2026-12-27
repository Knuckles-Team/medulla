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

    def told(self, client: SyncMedullaClient) -> set[str]:
        """The read ways that tell the row, each asked twice."""
        told = set()
        for way, read in WAYS.items():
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
    "uql_text": lambda c, w: c.query.uql(f"MATCH () |> TEXT '{w}' |> LIMIT 50"),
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


#: A stored query of each language, asked again within its period.
STORED: dict[str, Callable[[str], str]] = {
    "uql": lambda w: f"MATCH (:KeptNote) WHERE word = '{w}'",
    "sql": lambda w: f"SELECT id FROM nodes WHERE word = '{w}'",
    "sparql": lambda w: f"SELECT ?s WHERE {{ ?s ?p '{w}' }}",
}


def _store(
    client: SyncMedullaClient, name: str, language: str, text: str, refresh: Any
) -> None:
    record = {
        "name": name,
        "version": 1,
        "language": language,
        "text": text,
        "params": {},
        "materialize": True,
        "refresh": refresh,
        "share": "private",
    }
    client._send(
        "StoredQueryPut", {"query": record}, None, idempotency_key=uuid.uuid4().hex
    )


def _call(client: SyncMedullaClient, name: str) -> dict[str, Any]:
    asked = {"name": name, "version": None, "args": {}}
    return client._send(
        "StoredQueryCall", asked, None, idempotency_key=uuid.uuid4().hex
    )


@dataclass
class Asked:
    """A person who asks every way that keeps an answer, their stored queries too."""

    kept: Kept
    client: SyncMedullaClient

    def store(self) -> None:
        for language, text in STORED.items():
            period = {"kind": "period", "seconds": 3600}
            name = f"q_{language}_{self.kept.word}"
            _store(self.client, name, language, text(self.kept.word), period)

    def stored(self) -> dict[str, dict[str, Any]]:
        names = {way: f"q_{way}_{self.kept.word}" for way in STORED}
        return {way: self._result(way, name) for way, name in names.items()}

    def _result(self, way: str, name: str) -> dict[str, Any]:
        """SQL knows only the columns of the rows the person reads: with none left, the
        query is made anew and refused, and no result is kept."""
        try:
            return _call(self.client, name)
        except EngineResponseError as refused:
            assert way == "sql" and "No field named word" in str(refused), refused
            return {"refreshed_at_ms": None, "rows": []}

    def told(self) -> set[str]:
        """The ways that tell the row; the stored ones each from their kept result."""
        told = self.kept.told(self.client)
        first, second = self.stored(), self.stored()
        for way, answer in second.items():
            made = first[way]["refreshed_at_ms"]
            assert answer["refreshed_at_ms"] == made, f"{way} kept nothing"
            assert answer["rows"] == first[way]["rows"], way
            if f"row-{self.kept.word}" in _text(answer["rows"]):
                told.add(f"stored_{way}")
        return told


EVERY_WAY = {*WAYS, *(f"stored_{way}" for way in STORED)}


def _remove_person(kept: Kept) -> None:
    """The person holds nothing in this engine any more."""
    kept.system.consensus.register_identity(
        kept.person,
        "Agent",
        [],
        [],
        signer_id=TEST_AGENT_ID,
        signer_key=TEST_SIGNER_KEY,
    )


@dataclass
class Taken:
    """What opens the row to the person, and what takes the right away again."""

    sharing: dict[str, Any]
    take: Callable[[Kept], None]
    give: Callable[[Kept], None] = lambda kept: None
    scopes: tuple[str, ...] = ()


def _made_anew(kept: Kept, **sharing: Any) -> None:
    """A row keeps its markings, so one without them is a new row."""
    for node in (f"row-{kept.word}", f"term-{kept.word}"):
        kept.system.nodes.remove(node)
    kept.write(**sharing)


TAKEN: dict[str, Taken] = {
    "a withdrawn share": Taken(
        {"_shared_scope": "private", "_grants": "{person}"},
        lambda kept: kept.write(_shared_scope="private", _grants="usr:somebody-else"),
    ),
    "a denial of the source": Taken(
        {
            "source_access_public": False,
            "source_classification": "internal",
            "source_access_read_roles": ["suite:kept-reader"],
        },
        lambda kept: kept.write(
            source_access_public=False,
            source_classification="internal",
            source_access_read_roles=["suite:somebody-else"],
        ),
        lambda kept: kept.register(roles=("suite:kept-reader",)),
    ),
    # Only its owner marks a row.
    "a marking": Taken(
        {"_owner_id": TEST_AGENT_ID},
        lambda kept: kept.write(_owner_id=TEST_AGENT_ID, _markings=[MARKING]),
        lambda kept: _made_anew(kept, _owner_id=TEST_AGENT_ID),
    ),
    "an ended role": Taken(
        {
            "source_access_public": False,
            "source_classification": "internal",
            "source_access_read_roles": ["suite:kept-reader"],
        },
        lambda kept: kept.register(),
        lambda kept: kept.register(roles=("suite:kept-reader",)),
    ),
}


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R770.9")
@pytest.mark.parametrize("why", TAKEN)
def test_a_withdrawn_share_ends_every_kept_answer(why: str) -> None:
    """No way gives an answer that rests on a right the person has no longer.

    A stored query with a period is kept over later writes, so it is the way on which
    a right could outlive its end the longest.
    """
    case = TAKEN[why]
    with _kept() as kept:
        register_marking(kept.system, MARKING)
        sharing = {
            key: value.format(person=kept.person) if isinstance(value, str) else value
            for key, value in case.sharing.items()
        }
        kept.write(**sharing)
        case.give(kept)
        asked = Asked(kept, kept.reader())
        asked.store()
        assert asked.told() == EVERY_WAY
        case.take(kept)
        assert asked.told() == set(), why
        # The right that comes back is seen as soon as the one that went.
        if why != "a marking":
            kept.write(**sharing)
        case.give(kept)
        assert asked.told() == EVERY_WAY


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R770.9")
@pytest.mark.parametrize("why", ["a removed person", "a new denial"])
def test_nobody_without_the_right_to_the_graph_is_told_a_kept_answer(why: str) -> None:
    with _kept() as kept:
        kept.write()
        role = f"suite:kept-{kept.word}"
        kept.register(roles=(role,))
        asked = Asked(kept, kept.reader())
        asked.store()
        assert asked.told() == EVERY_WAY
        denial = (role, {"Graph": "__commons__"}, "Read", "Deny")
        if why == "a new denial":
            kept.system.rbac.add_role(role)
            kept.system.rbac.add_grant(*denial)
        else:
            _remove_person(kept)
        try:
            for way in STORED:
                with pytest.raises(EngineResponseError) as refused:
                    _call(asked.client, f"q_{way}_{kept.word}")
                assert f"row-{kept.word}" not in str(refused.value)
            assert kept.told(asked.client) == set()
        finally:
            if why == "a new denial":
                kept.system.rbac.remove_grant(*denial)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R770.9")
def test_a_kept_answer_stays_while_only_contents_are_written() -> None:
    """The opposite: a write that takes no right away ends no kept result."""
    with _kept() as kept:
        kept.write()
        asked = Asked(kept, kept.reader())
        asked.store()
        assert asked.told() == EVERY_WAY
        before = asked.stored()
        for count in range(2):
            other = f"other-{kept.word}"
            kept.system.nodes.add(other, {"type": "Other", "n": count})
        after = asked.stored()
        for way in STORED:
            times = [told[way]["refreshed_at_ms"] for told in (before, after)]
            assert times[0] == times[1], way
        kept.system.nodes.remove(f"other-{kept.word}")


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R770.9")
@pytest.mark.parametrize(
    "refresh", [{"kind": "period", "seconds": 3600}, {"kind": "on_change"}], ids=str
)
def test_an_answer_from_another_graph_ends_with_the_right_to_that_graph(
    refresh: dict[str, Any],
) -> None:
    """Both graphs are judged, though the query is stored in one of them only."""
    with _kept() as kept:
        other, role = f"urn:kept:{kept.word}", f"suite:kept-{kept.word}"
        kept.system.apply_mutation(
            "sparql_http_update_v1",
            f"INSERT DATA {{ GRAPH <{other}> "
            f"{{ <urn:row-{kept.word}> <urn:p> '{kept.word}' }} }}",
        )
        # An update writes a row nobody owns, which is read by others once it is shared.
        grant = {
            "node_id": f"<urn:row-{kept.word}>",
            "scope": "tenant",
            "grantees": [],
        }
        kept.system._send("RbacAdmin", {"op": {"ShareGrant": grant}}, other)
        kept.system.rbac.add_role(role)
        kept.system.rbac.add_grant(role, {"Graph": other}, "Read")
        kept.register(roles=(role,))
        client, name = kept.reader(), f"q_other_{kept.word}"
        text = f"SELECT ?s WHERE {{ GRAPH <{other}> {{ ?s ?p '{kept.word}' }} }}"
        _store(client, name, "sparql", text, refresh)
        for _ in range(2):
            assert f"row-{kept.word}" in _text(_call(client, name)["rows"])
        kept.system.rbac.remove_grant(role, {"Graph": other}, "Read")
        for _ in range(2):
            try:
                answer = _text(_call(client, name)["rows"])
            except EngineResponseError as refused:
                answer = str(refused)
            assert f"row-{kept.word}" not in answer
