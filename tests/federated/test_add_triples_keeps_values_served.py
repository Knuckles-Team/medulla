"""Served proof: an addition never removes a value, a replacing one does so by name.

MEDULLA-FEDERATED-QUERY-R752.4: a second value of a predicate joins the first.
MEDULLA-FEDERATED-QUERY-R752.5: with ``replace_named`` the held values of the
``(subject, predicate)`` pairs the body names go in the same commit, and nothing else.
"""

from __future__ import annotations

import contextlib
import os
import threading
import uuid
from concurrent.futures import ThreadPoolExecutor

import pytest
from _sparql_solutions import solution_values
from conftest import register_commons_agents, request_context

from medulla.client import EngineResponseError, SyncMedullaClient

EX = "http://example.test/"
SHAPES = """
@prefix sh: <http://www.w3.org/ns/shacl#> .
<urn:shape:none> a sh:NodeShape ; sh:targetClass <urn:none> .
"""


def _connect(graph: str, context: dict[str, object] | None = None) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=context or request_context(),
    )


@pytest.fixture
def graph() -> str:
    """The name of a graph of this test alone."""
    return f"medulla-r7524-{uuid.uuid4().hex}"


@pytest.fixture
def graph_client(graph: str):
    client = _connect(graph)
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


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752.5")
def test_parallel_replacing_loads_leave_the_value_of_one(graph_client, graph) -> None:
    graph_client.rdf.add_triples(ntriples=_line("digest", '"d0"'))
    start = threading.Barrier(2)

    def replace(value: str) -> None:
        client = _connect(graph)
        try:
            start.wait(timeout=30)
            for _ in range(10):
                client.rdf.add_triples(
                    ntriples=_line("digest", f'"{value}"'), replace_named=True
                )
        finally:
            client.close()

    with ThreadPoolExecutor(max_workers=2) as pool:
        list(pool.map(replace, ["left", "right"]))

    assert _values(graph_client, "digest") in (["left"], ["right"])


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752.5")
def test_a_replacing_load_that_breaks_a_shape_changes_nothing(graph_client) -> None:
    two = _line("digest", '"x"') + _line("digest", '"y"')
    graph_client.rdf.add_triples(ntriples=two)
    graph_client.rdf.icv_configure(
        f"""
        @prefix sh: <http://www.w3.org/ns/shacl#> .
        <urn:shape:two> a sh:NodeShape ; sh:targetNode <{EX}a> ;
          sh:property [ sh:path <{EX}digest> ; sh:minCount 2 ] .
        """
    )

    with pytest.raises(EngineResponseError, match="SHACL_VIOLATION"):
        graph_client.rdf.add_triples(
            ntriples=_line("digest", '"z"'), replace_named=True
        )
    assert _values(graph_client, "digest") == ["x", "y"]

    # The old values go and the new ones come as one change, so the shape holds.
    graph_client.rdf.add_triples(
        ntriples=_line("digest", '"v"') + _line("digest", '"w"'), replace_named=True
    )
    assert _values(graph_client, "digest") == ["v", "w"]


# The access keys of a row are plain names. An RDF predicate is an absolute IRI, so a
# load, adding or replacing, has no word for them.
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752.5")
@pytest.mark.parametrize(
    "key", ["_owner", "_owner_id", "_visibility", "_grants", "_shared_scope"]
)
@pytest.mark.parametrize("replace_named", [False, True])
def test_a_load_has_no_word_for_an_access_key(
    graph_client, key: str, replace_named: bool
) -> None:
    graph_client.nodes.add(f"<{EX}a>", {"_visibility": "private"})
    stored = graph_client.nodes.properties(f"<{EX}a>")

    with pytest.raises(EngineResponseError):
        graph_client.rdf.add_triples(
            ntriples=f'<{EX}a> <{key}> "public" .\n', replace_named=replace_named
        )

    assert graph_client.nodes.properties(f"<{EX}a>") == stored


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752.5")
def test_a_replacing_load_leaves_a_private_row_of_another(graph_client, graph) -> None:
    run = uuid.uuid4().hex[:8]
    owner_id, writer_id = f"replace-owner-{run}", f"replace-writer-{run}"
    register_commons_agents(owner_id, writer_id, graph=graph)
    owner = _connect(graph, request_context(agent_id=owner_id))
    writer = _connect(graph, request_context(agent_id=writer_id))
    try:
        owner.nodes.add(f"<{EX}a>", {"_shared_scope": "private"})
        owner.rdf.add_triples(ntriples=_line("digest", '"mine"'))
        stored = graph_client.nodes.properties(f"<{EX}a>")

        # The row rule may refuse, or the writer may not see the row at all.
        with contextlib.suppress(EngineResponseError):
            writer.rdf.add_triples(
                ntriples=_line("digest", '"theirs"'), replace_named=True
            )

        assert graph_client.nodes.properties(f"<{EX}a>") == stored
    finally:
        owner.close()
        writer.close()
