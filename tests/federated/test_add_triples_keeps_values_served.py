"""Served proof: an addition never removes a value, a replacing one does so by name.

MEDULLA-FEDERATED-QUERY-R752.4: a second value of a predicate joins the first.
MEDULLA-FEDERATED-QUERY-R752.5: with ``replace_named`` the held values of the
``(subject, predicate)`` pairs the body names go in the same commit, and nothing else.
"""

from __future__ import annotations

import os
import uuid

import pytest
from _sparql_solutions import solution_values
from conftest import request_context

from medulla.client import SyncMedullaClient

EX = "http://example.test/"
SHAPES = """
@prefix sh: <http://www.w3.org/ns/shacl#> .
<urn:shape:none> a sh:NodeShape ; sh:targetClass <urn:none> .
"""


@pytest.fixture
def graph_client():
    """A client of a graph of this test alone."""
    graph = f"medulla-r7524-{uuid.uuid4().hex}"
    client = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(),
    )
    try:
        client.tenants.create(graph, graph_type="Global")
        client.rdf.icv_configure(SHAPES)
        yield client
    finally:
        client.close()


def _values(client: SyncMedullaClient, predicate: str) -> list[str]:
    rows = solution_values(
        client.rdf.sparql(f"SELECT ?o WHERE {{ <{EX}a> <{EX}{predicate}> ?o }}")
    )
    return sorted(row["o"] for row in rows)


def _line(predicate: str, obj: str) -> str:
    return f"<{EX}a> <{EX}{predicate}> {obj} .\n"


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752.4")
def test_a_second_value_joins_the_first(graph_client) -> None:
    graph_client.rdf.add_triples(ntriples=_line("label", '"color"@en-US'))
    graph_client.rdf.add_triples(ntriples=_line("label", '"colour"@en-GB'))
    assert _values(graph_client, "label") == ["color", "colour"]

    # The same call again adds nothing.
    report = graph_client.rdf.add_triples(ntriples=_line("label", '"colour"@en-GB'))
    assert _values(graph_client, "label") == ["color", "colour"]
    assert "removed" not in report


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752.5")
def test_a_replacing_load_leaves_the_values_of_the_last_body(graph_client) -> None:
    graph_client.rdf.add_triples(
        ntriples=_line("kept", '"k"')
        + _line("digest", '"d0"')
        + _line("owner", f"<{EX}owner0>")
    )
    for turn in (1, 2, 3):
        report = graph_client.rdf.add_triples(
            ntriples=_line("digest", f'"d{turn}"')
            + _line("owner", f"<{EX}owner{turn}>"),
            replace_named=True,
        )
        assert report["removed"] == 2
        assert _values(graph_client, "digest") == [f"d{turn}"]
        assert _values(graph_client, "owner") == [f"{EX}owner{turn}"]
    assert _values(graph_client, "kept") == ["k"]

    # Several values of one pair in one body all stay; the same body removes nothing.
    two = _line("digest", '"x"') + _line("digest", '"y"')
    graph_client.rdf.add_triples(ntriples=two, replace_named=True)
    again = graph_client.rdf.add_triples(ntriples=two, replace_named=True)
    assert again["removed"] == 0
    assert _values(graph_client, "digest") == ["x", "y"]
