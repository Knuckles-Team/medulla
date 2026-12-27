"""One declaration says how long the vectors of a graph are
(MEDULLA-FEDERATED-QUERY-R039.1.8, R039.1.9)."""

from __future__ import annotations

import os
import uuid
from collections.abc import Iterator
from typing import Any

import msgpack
import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    request_context,
)
from test_multimodal_served import DIMENSIONS, _engine, declare, space

from medulla.client import EngineResponseError, SyncMedullaClient

SHORT = [1.0, 0.0, 0.0]
LONG = [1.0] + [0.0] * (DIMENSIONS - 1)


@pytest.fixture
def graph(clean_graph: SyncMedullaClient) -> Iterator[str]:
    name = f"vectors-{uuid.uuid4().hex[:8]}"
    clean_graph.tenants.create(name)
    yield name
    clean_graph.tenants.delete(name)


def _embed(client: Any, graph: str, node: str, vector: list[float]) -> None:
    row = msgpack.packb({"type": "Doc"})
    client._send("AddNode", {"node_id": node, "properties_msgpack": row}, graph)
    client._send("AddEmbedding", {"node_id": node, "embedding": vector}, graph)


def _told(client: Any, graph: str, **page: Any) -> dict[str, Any]:
    report = client.graph.embedding_space_get(graph, **page)
    return report.model_dump(mode="json", exclude_none=True)


def _undeclared(client: Any) -> list[str]:
    """The graphs that health names; it leaves the list out when there is none."""
    return client.health().get("undeclared_vector_graphs", [])


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R039.1.8")
def test_the_first_vector_declares_the_length_and_health_names_the_graph(
    clean_graph: SyncMedullaClient, graph: str
) -> None:
    assert "declaration" not in _told(clean_graph, graph)
    _embed(clean_graph, graph, "a", SHORT)
    told = _told(clean_graph, graph)
    declaration = told["declaration"]
    assert declaration["dimensions"] == len(SHORT)
    assert declaration["origin"] == "first_vector"
    assert declaration["by"] and declaration["at_ms"] > 0
    assert "space" not in told and told["vectors"] == 1
    assert graph in _undeclared(clean_graph)
    with pytest.raises(EngineResponseError) as refused:
        clean_graph._send("AddEmbedding", {"node_id": "a", "embedding": LONG}, graph)
    assert str(len(SHORT)) in str(refused.value)
    assert _told(clean_graph, graph) == told
    # A declared space of the same length takes the graph off the list.
    fitting = {**space(digest=f"fit-{graph}"), "dimensions": len(SHORT)}
    declare(clean_graph, graph, fitting)
    assert _told(clean_graph, graph)["declaration"]["origin"] == "declared"
    assert graph not in _undeclared(clean_graph)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R039.1.9")
def test_an_administrator_replaces_the_space_and_the_rows_wait(
    clean_graph: SyncMedullaClient, graph: str
) -> None:
    for node in ("a", "b", "c"):
        _embed(clean_graph, graph, node, SHORT)
    before = _told(clean_graph, graph)
    with pytest.raises(EngineResponseError) as refused:
        declare(clean_graph, graph, space())
    text = str(refused.value)
    assert "EMBEDDING_SPACE_INCOMPATIBLE" in text
    assert "3 vectors" in text and "replace_vectors" in text
    assert _told(clean_graph, graph) == before
    clean_graph.graph.declare_embedding_space(space(), graph, replace_vectors=True)
    told = _told(clean_graph, graph, limit=2)
    assert told["declaration"]["dimensions"] == DIMENSIONS
    assert told["declaration"]["origin"] == "declared"
    assert told["vectors"] == 0 and told["awaiting"] == ["a", "b"]
    rest = _told(clean_graph, graph, after=told["next"], limit=2)
    assert rest["awaiting"] == ["c"] and "next" not in rest
    # The rows stay, and one with a new vector waits no longer.
    clean_graph._send("AddEmbedding", {"node_id": "b", "embedding": LONG}, graph)
    told = _told(clean_graph, graph)
    assert told["awaiting"] == ["a", "c"] and told["vectors"] == 1


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R039.1.9")
def test_nobody_but_an_administrator_replaces_the_space(
    clean_graph: SyncMedullaClient, graph: str
) -> None:
    _embed(clean_graph, graph, "a", SHORT)
    before = _told(clean_graph, graph)
    person = f"service:vectors-{uuid.uuid4().hex[:8]}"
    role = f"suite:{person}"
    clean_graph.rbac.add_role(role)
    for action in ("Read", "Write"):
        clean_graph.rbac.add_grant(role, {"Graph": graph}, action, "Allow")
    clean_graph.consensus.register_identity(
        person,
        "Agent",
        [],
        [role],
        signer_id=TEST_AGENT_ID,
        signer_key=TEST_SIGNER_KEY,
    )
    with SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(agent_id=person),
    ) as client:
        with pytest.raises(EngineResponseError) as refused:
            client.graph.declare_embedding_space(space(), graph, replace_vectors=True)
    assert "ACCESS_DENIED" in str(refused.value)
    assert _told(clean_graph, graph) == before


@pytest.mark.exact_artifact
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R039.1.8")
def test_the_declaration_and_the_waiting_rows_outlive_a_restart(tmp_path: Any) -> None:
    kept = {}
    with _engine(tmp_path, "first", bootstrap=True) as client:
        for name in ("own", "replaced"):
            client.tenants.create(name)
            _embed(client, name, "a", SHORT)
        client.graph.declare_embedding_space(space(), "replaced", replace_vectors=True)
        kept = {name: _told(client, name) for name in ("own", "replaced")}
    assert kept["replaced"]["awaiting"] == ["a"]
    with _engine(tmp_path, "restart", bootstrap=False) as client:
        for name, told in kept.items():
            assert _told(client, name) == told
