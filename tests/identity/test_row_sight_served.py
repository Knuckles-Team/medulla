"""What a request sees of a row is the same on every way to read it."""

from __future__ import annotations

from collections.abc import Callable, Iterator
from typing import Any

import pytest

from identity.row_sight_setup import VECTOR, RowSightSetup, row_sight_setup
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
