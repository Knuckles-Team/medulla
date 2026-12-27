"""A deeply nested or very long request is answered or refused; the server stays."""

from __future__ import annotations

import os
from typing import Any

import pytest
from conftest import request_context

from medulla.client import SyncMedullaClient

DEPTHS = (100, 1_000, 10_000, 100_000)


def nested(depth: int) -> dict[str, tuple[str, str]]:
    """One request of each language and of the plain values, nested ``depth`` deep."""
    left, right = "(" * depth, ")" * depth
    filters = "MATCH () |> WHERE "
    return {
        "uql": ("Uql", f"{filters}{left}a = 1{right}"),
        "uql not": ("Uql", f"{filters}{'NOT ' * depth}a = 1"),
        "uql or": ("Uql", f"{filters}{'a = 1 OR ' * depth}a = 1"),
        "sql": ("Sql", f"SELECT {left}1{right}"),
        "sql plus": ("Sql", f"SELECT {'1+' * depth}1"),
        "sql union": ("Sql", f"{'SELECT 1 UNION ALL ' * depth}SELECT 1"),
        "sparql": (
            "Sparql",
            f"SELECT ?s WHERE {{ ?s ?p ?o FILTER({left}?o = 1{right}) }}",
        ),
        "sparql groups": (
            "Sparql",
            f"SELECT ?s WHERE {'{' * depth} ?s ?p ?o {'}' * depth}",
        ),
        "sparql path": (
            "Sparql",
            f"SELECT ?s WHERE {{ ?s {left}<urn:p>{right}+ ?o }}",
        ),
        "graphql": ("GraphQL", f"{'{ a ' * depth}{'}' * depth}"),
        "cypher": (
            "CypherRead",
            f"MATCH (n) WHERE {left}n.a = 1{right} RETURN n.id AS id",
        ),
    }


@pytest.fixture
def client(clean_graph: Any) -> SyncMedullaClient:
    clean_graph.nodes.add("deep-row", {"type": "Deep", "a": 1})
    return clean_graph


@pytest.mark.parametrize("depth", DEPTHS)
@pytest.mark.parametrize("kind", nested(1))
def test_a_nested_query_does_not_end_the_server(
    client: SyncMedullaClient, kind: str, depth: int
) -> None:
    language, text = nested(depth)[kind]
    ask = {
        "Uql": client.query.uql,
        "Sql": client.query.sql,
        "Sparql": client.rdf.sparql,
        "GraphQL": client.query.graphql,
        "CypherRead": client.query.cypher_read,
    }[language]
    told = ""
    try:
        ask(text)
    except Exception as refused:
        told = f"{type(refused).__name__}: {refused}"
    fresh = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        assert fresh.nodes.properties("deep-row"), told
    finally:
        fresh.close()
    print(kind, depth, told[:160])
