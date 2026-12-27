"""What a request sees of a row is the same on every way to read it."""

from __future__ import annotations

from collections.abc import Callable, Iterator
from typing import Any

import pytest
from conftest import register_administrators, request_context

from identity.row_sight_setup import (
    GRAPH,
    MARKING,
    VECTOR,
    RowSightSetup,
    _connect,
    row_sight_setup,
)
from medulla.client import EngineResponseError, SyncMedullaClient

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R944")

Way = Callable[[SyncMedullaClient, RowSightSetup], Any]

#: The ways that answer with the content of rows.
CONTENT: dict[str, Way] = {
    "node": lambda c, s: [_try(c.nodes.properties, i) for i in s.ids.values()],
    "node_batch": lambda c, s: c.nodes.properties_batch(list(s.ids.values())),
    "cypher": lambda c, s: c.query.cypher_read(
        f"MATCH (n) WHERE n.word = '{s.word}' RETURN n.id AS id, n.secret AS secret"
    ),
    "sql": lambda c, s: c.query.sql(
        f"SELECT id, secret FROM nodes WHERE word = '{s.word}'"
    ),
    "sparql": lambda c, s: c.rdf.sparql(
        f"SELECT ?s ?p ?o WHERE {{ ?s ?q '{s.word}' . ?s ?p ?o }}"
    ),
    "graphql": lambda c, s: c.query.graphql(f"{{ {s.label} {{ id secret }} }}"),
}
#: The ways that answer with ids. A hit tells that the content of the row matched.
MATCH: dict[str, Way] = {
    "uql": lambda c, s: c.query.uql(f"MATCH (:{s.label})"),
    "unified": lambda c, s: c.query.unified([{"Scan": {"label": s.label}}]),
    "text": lambda c, s: c.query.uql(f"MATCH () |> TEXT '{s.word}' |> LIMIT 9"),
    "vector": lambda c, s: c.graph.semantic_search(VECTOR, 1000),
    "cypher_match": lambda c, s: c.query.cypher_read(
        f"MATCH (n) WHERE n.word = '{s.word}' RETURN n.id AS id"
    ),
}


def _try(read: Callable[[str], Any], node: str) -> Any:
    try:
        return read(node)
    except EngineResponseError as refused:
        return str(refused)


@pytest.fixture
def rows() -> Iterator[RowSightSetup]:
    with row_sight_setup() as setup:
        yield setup


def _seen(way: str, client: SyncMedullaClient, rows: RowSightSetup) -> set[str]:
    if way in CONTENT:
        return rows.told(CONTENT[way](client, rows))
    text = str(MATCH[way](client, rows))
    return {kind for kind, node in rows.ids.items() if node in text}


@pytest.mark.parametrize("holder_first", [False, True], ids=["plain", "after-holder"])
@pytest.mark.parametrize("way", [*CONTENT, *MATCH])
def test_a_read_tells_only_what_the_request_may_see(
    rows: RowSightSetup, way: str, holder_first: bool
) -> None:
    """Own and shared rows are read; private, foreign and marked ones are not."""
    if holder_first:
        assert _seen(way, rows.holder, rows) == {"own", "shared", "marked"}
    assert _seen(way, rows.reader, rows) == {"own", "shared"}
    assert _seen(way, rows.holder, rows) == {"own", "shared", "marked"}


Feed = Callable[[SyncMedullaClient], Any]


def _feeds(client: SyncMedullaClient, system: SyncMedullaClient) -> dict[str, Feed]:
    """The change feeds of the graph, each from now on."""
    # The head is told beside the gap, too, once the feed dropped its first events.
    asked = {"graph": GRAPH, "from_seq": 0, "limit": 1}
    head = int(system._send("CdcRead", asked)["head_seq"])
    cursor = client.graph.open_graph_snapshot(GRAPH)["high_water_cursor"]
    return {
        "cdc": lambda c: c.streaming.cdc_read(GRAPH, head),
        "watch": lambda c: c.streaming.watch(GRAPH, head),
        "changes": lambda c: c.graph.read_graph_changes(cursor, graph=GRAPH),
    }


@pytest.mark.parametrize("feed", ["cdc", "watch", "changes"])
def test_a_feed_tells_only_what_the_request_may_see(
    rows: RowSightSetup, feed: str
) -> None:
    """A change of a withheld row tells neither the old nor the new content.

    The two streams are an administrator's: nobody else opens one, and a marking the
    administrator lacks still withholds the row.
    """
    plain = _feeds(rows.reader, rows.system)[feed]
    holder = _feeds(rows.holder, rows.system)[feed]
    if feed != "changes":
        for client, read in ((rows.reader, plain), (rows.holder, holder)):
            with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
                read(client)
        register_administrators(f"usr:r-{rows.word}")
    for kind in ("marked", "private", "named", "sourced", "shared"):
        changed = {"word": f"new-{rows.secrets[kind]}"}
        assert rows.author.nodes.compare_and_set(rows.ids[kind], {}, changed)
    told, seen = plain(rows.reader), holder(rows.holder)
    assert rows.ids["shared"] in str(told), "the feed told nothing at all"
    if feed == "changes":
        assert rows.told(told) <= {"shared"}, told
    else:
        assert "marked" not in rows.told(told), told
        assert rows.told(seen) >= {"shared", "marked"}


@pytest.mark.parametrize("feed", ["cdc", "watch"])
def test_a_marking_withholds_the_earlier_images_of_a_row(
    rows: RowSightSetup, feed: str
) -> None:
    """What a feed kept from before the marking is not told after it."""
    register_administrators(f"usr:r-{rows.word}")
    read = _feeds(rows.reader, rows.system)[feed]
    node, change = rows.ids["shared"], {"word": f"new-{rows.word}"}
    assert rows.author.nodes.compare_and_set(node, {}, change)
    assert "shared" in rows.told(read(rows.reader))
    assert rows.author.nodes.compare_and_set(node, {}, {"_markings": [MARKING]})
    assert rows.told(read(rows.reader)) == set()
    assert "shared" in rows.told(read(rows.holder))
    rows.author.nodes.remove(node)
    assert rows.told(read(rows.reader)) == set()


STATEMENTS = {
    "set": "MATCH (a)-[r:KNOWS]->(m) WHERE a.id = '{end}' SET r.note = 'taken'",
    "delete": "MATCH (a)-[r:KNOWS]->(m) WHERE a.id = '{end}' DELETE r",
    "create": (
        "MATCH (a), (m) WHERE a.id = '{end}' AND m.id = '{node}' "
        "CREATE (a)-[:KNOWS {{note: 'taken'}}]->(m)"
    ),
    "copy": (
        "MATCH (a), (m) WHERE a.id = '{end}' AND m.id = '{node}' SET a.copy = m.secret"
    ),
    "guess": (
        "MATCH (a) WHERE a.secret = '{secret}'"  # sanitizer:ignore
        " SET a.copy = 'found'"
    ),
}


@pytest.mark.parametrize("who", ["reader", "system"])
@pytest.mark.parametrize("way", STATEMENTS)
def test_a_statement_neither_reads_nor_changes_a_withheld_row(
    rows: RowSightSetup, way: str, who: str
) -> None:
    """The edges of the row keep every property, and nothing is copied out of it."""
    end, node = rows.ids["shared"], rows.ids["marked"]
    for note in ("first", "second"):
        rows.author.edges.add(end, node, {"relationship": "KNOWS", "note": note})

    def state() -> tuple[Any, ...]:
        edges = rows.author.edges.properties(end, node)
        kept = [rows.author.nodes.properties(each) for each in (end, node)]
        return sorted(edge["note"] for edge in edges), *kept

    before = state()
    text = STATEMENTS[way].format(end=end, node=node, secret=rows.secrets["marked"])
    # The engine's own identity in a request that does not hold the marking.
    client = rows.reader if who == "reader" else _connect(request_context())
    try:
        answer = _try(client.query.cypher_write, text)
    finally:
        if client is not rows.reader:
            client.close()
    assert state() == before, answer
    assert rows.told(answer) & {"marked"} == set(), answer
