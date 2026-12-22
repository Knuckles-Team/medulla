"""A graph a user creates is empty (MEDULLA-TYPED-PACKS-R108.3, MEDULLA-TYPED-PACKS-R108.17).

CreateGraph writes nothing into the new graph: no registration asset, no stored-query
version or head nodes, no named-graph marker. The registry is the record of which graphs
exist. The four built-in catalog queries are compiled into the engine, so they resolve in
a graph that holds no version of them, and they run under the caller's own visibility.
"""

# ruff: noqa: E501

from __future__ import annotations

import os
import uuid
from typing import Any

import msgpack
import pytest
from _sparql_solutions import solution_values
from conftest import request_context, tenant_request_context

from medulla.client import EngineResponseError, SyncMedullaClient

GROUP_BY_LABEL = "MATCH () |> GROUP BY label AGGREGATE COUNT AS count |> LIMIT 100000"
ENGINE_SEEDED_LABELS = ("StoredQuery", "StoredQueryHead", "NamedGraph")
BUILT_IN = (
    "catalog.critical_gaps",
    "catalog.assets_by_kind",
    "catalog.assets_search",
    "catalog.asset_detail",
)


def _connect(graph: str, context: dict[str, object]) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=context,
    )


def _decode(value: Any) -> Any:
    if isinstance(value, (bytes, bytearray)):
        return msgpack.unpackb(value, raw=False)
    return value


@pytest.fixture
def new_graph():
    graph = f"medulla-r1083-empty-{uuid.uuid4().hex}"
    creator = _connect(graph, request_context())
    try:
        creator.tenants.create(graph, graph_type="Global")
        yield graph, creator
    finally:
        try:
            creator.tenants.delete(graph)
        finally:
            creator.close()


def _assert_empty(client: SyncMedullaClient, graph: str) -> None:
    assert client.nodes.count() == 0
    assert client.query.uql(GROUP_BY_LABEL)["rows"] == []
    # The graph's own triples: a SPARQL default graph also unions the tenant's visible
    # connector pack graphs (MEDULLA-MEDIA-VOCAB-R655), which other tests import.
    assert client.rdf.get_rdf().strip() == ""
    for label in ENGINE_SEEDED_LABELS:
        nodes = _decode(
            client._send(
                "GetNodesByLabel", {"label": label, "after": None, "limit": 10}, graph
            )
        )
        assert not nodes, (label, nodes)


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R108.3")
def test_a_new_graph_is_empty_for_a_user_and_for_system(new_graph) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R108.3: CreateGraph seeds no node, for any caller."""
    graph, creator = new_graph
    _assert_empty(creator, graph)
    system = _connect(graph, request_context(roles=["System"], scopes=["*"]))
    try:
        _assert_empty(system, graph)
    finally:
        system.close()
    # The user's own first write is the only node: the count is n, never n + engine nodes.
    creator.nodes.add(f"{graph}:n1", {"type": "Probe"})
    assert creator.nodes.count() == 1
    rows = creator.query.uql(GROUP_BY_LABEL)["rows"]
    assert sum(int(row["channels"]["count"]) for row in rows) == 1


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R108.17")
def test_built_in_catalog_queries_resolve_in_an_empty_graph(new_graph) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R108.17: CALL answers rows, not STORED_QUERY_NOT_FOUND."""
    graph, creator = new_graph
    for name, args in (
        ("catalog.critical_gaps", {}),
        (
            "catalog.assets_by_kind",
            {"kind": "ProductAsset", "owner": "", "limit": 5, "offset": 0},
        ),
    ):
        called = _decode(
            creator._send(
                "StoredQueryCall", {"name": name, "version": None, "args": args}, graph
            )
        )
        assert called["rows"] == [], (name, called)
        assert called["materialized"] is False
    by_uql = creator.query.uql("CALL STORED catalog.critical_gaps()")
    assert by_uql["rows"] == []
    with pytest.raises(EngineResponseError, match="UQL_UNEXPECTED_TOKEN"):
        creator.query.uql("CALL STORED catalog.()")
    listed = _decode(creator._send("StoredQueryList", {"limit": 100}, graph))
    assert {entry["name"] for entry in listed["queries"]} == set(BUILT_IN)
    view = _decode(
        creator._send(
            "StoredQueryGet", {"name": "catalog.assets_by_kind", "version": None}, graph
        )
    )
    assert view["version"] == 1 and view["author"] == "engine"
    # Listing and calling wrote nothing: the graph is still empty.
    _assert_empty(creator, graph)


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R108.17")
def test_a_graph_version_of_a_built_in_name_wins(new_graph) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R108.17: a name the graph published is served from the graph."""
    graph, creator = new_graph
    record = {
        "name": "catalog.critical_gaps",
        "version": 7,
        "language": "uql",
        "text": "MATCH (n) |> LIMIT 1",
        "params": {},
        "materialize": False,
        "refresh": {"kind": "on_change"},
    }
    creator._send("StoredQueryPut", {"query": record}, graph)
    view = _decode(
        creator._send(
            "StoredQueryGet", {"name": "catalog.critical_gaps", "version": None}, graph
        )
    )
    assert view["version"] == 7 and view["author"] != "engine"


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R108.3")
def test_another_tenant_cannot_see_a_graph_registration(new_graph) -> None:
    """Attack test: a tenant that is not the creator reads no record of the creator's graph."""
    graph, creator = new_graph
    registration = f"urn:medulla:asset:graph:{graph}"
    foreign = _connect(graph, tenant_request_context("tenant:foreign"))
    try:
        for read in (
            lambda: solution_values(
                foreign.rdf.sparql(f"SELECT ?p ?o WHERE {{ <{registration}> ?p ?o }}")
            ),
            lambda: solution_values(foreign.rdf.sparql("SELECT ?s WHERE { ?s ?p ?o }")),
            lambda: foreign.query.uql(GROUP_BY_LABEL)["rows"],
        ):
            try:
                assert read() == []
            except Exception as refusal:  # a refusal also shows no registration
                assert any(
                    word in str(refusal).upper()
                    for word in ("DENIED", "TENANT", "NOT_FOUND", "FORBIDDEN")
                ), refusal
    finally:
        foreign.close()
    assert creator.nodes.count() == 0
