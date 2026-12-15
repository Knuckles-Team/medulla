"""MEDULLA-FEDERATED-QUERY-R746 served acceptance.

One ``Method::Sparql`` reads a bounded set of named graphs.

Three graphs (catalog, policy, provenance) each hold one fact about the same item,
written through the served graph-write event. One query joins them with ``FROM``,
``FROM NAMED`` and ``GRAPH``; the same join through ``default_graph_uris`` and
``named_graph_uris`` answers the same rows. A principal that may read only two of the
graphs is refused the whole query ``ACCESS_DENIED`` with no graph named, and a request
that names more graphs than the knob allows refuses ``SPARQL_DATASET_LIMIT_EXCEEDED``.
"""

from __future__ import annotations

import json
import os
import uuid

import pytest
from _sparql_solutions import solution_values
from conftest import TEST_AGENT_ID, TEST_SIGNER_KEY, request_context

from medulla.client import EngineResponseError, MedullaClient, SyncMedullaClient

RDF_WRITE_EVENT = "rdf_graph_write"
EX = "http://example.test/"


async def _connect(graph: str, **context: object) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(**context),
    )


def _grant_read(agent_id: str, graphs: list[str]) -> None:
    """Register `agent_id` with read and write on exactly `graphs` (one registration:
    a second one would replace the role set)."""
    system = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        roles = []
        for graph in graphs:
            role = f"graph-access:{graph}"
            system.rbac.add_role(role)
            for action in ("Read", "Write"):
                system.rbac.add_grant(role, {"Graph": graph}, action)
            roles.append(role)
        system.consensus.register_identity(
            agent_id,
            "Agent",
            [],
            roles,
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
    finally:
        system.close()


async def _write(graph: str, body: str) -> None:
    client = await _connect(graph)
    try:
        await client.apply_mutation(
            RDF_WRITE_EVENT,
            json.dumps(
                {"media_type": "application/n-triples", "mode": "replace", "body": body}
            ),
        )
    finally:
        await client.close()


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R746")
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R746.5")
@pytest.mark.asyncio
async def test_a_join_across_three_graphs_answers_from_one_snapshot() -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R746.5.

    The join answers, the parameters give the same answer, a denied graph refuses the
    whole query and 17 graphs refuse."""
    run = uuid.uuid4().hex[:8]
    catalog, policy, provenance = (
        f"{EX}g/{run}/{name}" for name in ("catalog", "policy", "provenance")
    )
    item = f"<{EX}item-{run}>"
    await _write(catalog, f'{item} <{EX}label> "Widget" .')
    await _write(policy, f'{item} <{EX}allowed> "yes" .')
    await _write(provenance, f'{item} <{EX}source> "supplier-9" .')

    query = (
        f"SELECT ?label ?allowed ?source FROM <{catalog}> "
        f"FROM NAMED <{policy}> FROM NAMED <{provenance}> WHERE {{ "
        f"?s <{EX}label> ?label . "
        f"GRAPH <{policy}> {{ ?s <{EX}allowed> ?allowed }} "
        f"GRAPH <{provenance}> {{ ?s <{EX}source> ?source }} }}"
    )
    plain = (
        f"SELECT ?label ?allowed ?source WHERE {{ ?s <{EX}label> ?label . "
        f"GRAPH <{policy}> {{ ?s <{EX}allowed> ?allowed }} "
        f"GRAPH <{provenance}> {{ ?s <{EX}source> ?source }} }}"
    )
    expected = [{"label": "Widget", "allowed": "yes", "source": "supplier-9"}]

    system = await _connect(catalog)
    try:
        by_clause = solution_values(await system.rdf.sparql(query))
        assert by_clause == expected
        by_parameter = solution_values(
            await system.rdf.sparql(
                plain,
                default_graph_uris=[catalog],
                named_graph_uris=[policy, provenance],
            )
        )
        assert by_parameter == by_clause, "the parameters name the same dataset"

        # 17 graphs name more than the knob allows: the request refuses before any read.
        many = [f"{EX}g/{run}/many-{index}" for index in range(17)]
        with pytest.raises(EngineResponseError, match="SPARQL_DATASET_LIMIT_EXCEEDED"):
            await system.rdf.sparql(plain, default_graph_uris=many)
    finally:
        await system.close()

    # A principal that may read only the catalog and the policy is refused the whole
    # query: no row of the two readable graphs is answered, and no graph is named.
    reader = f"dataset-reader-{run}"
    _grant_read(reader, [catalog, policy])
    limited = await _connect(catalog, agent_id=reader)
    try:
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED") as denied:
            await limited.rdf.sparql(query)
        assert provenance not in str(denied.value)
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED") as unknown:
            await limited.rdf.sparql(
                plain, default_graph_uris=[catalog], named_graph_uris=[f"{EX}g/none"]
            )
        assert str(denied.value).split(":")[0] == str(unknown.value).split(":")[0]
    finally:
        await limited.close()


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R750")
@pytest.mark.asyncio
async def test_a_staged_transaction_over_two_absolute_iri_graphs_commits() -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R750.

    One staged transaction writes a node into each of two graphs named by absolute IRI.
    Its child commits are owned by the caller's verified tenant, never by the graph
    name, so the commit lands and the caller reads both nodes back."""
    run = uuid.uuid4().hex[:8]
    first, second = f"{EX}g/{run}/txn-a", f"{EX}g/{run}/txn-b"
    await _write(first, f'<{EX}seed-{run}> <{EX}label> "a" .')
    await _write(second, f'<{EX}seed-{run}> <{EX}label> "b" .')
    client = await _connect(first)
    try:
        txn = await client.txn.begin(graph=first)
        await client.txn.add_node(txn, f"n-a-{run}", {"kind": "Probe"}, graph=first)
        await client.txn.add_node(txn, f"n-b-{run}", {"kind": "Probe"}, graph=second)
        assert await client.txn.commit(txn, idempotency_key=f"iri-txn-{run}")
    finally:
        await client.close()
    for graph, node in ((first, f"n-a-{run}"), (second, f"n-b-{run}")):
        reader = await _connect(graph)
        try:
            found = await reader.graph.get_subgraph([node])
        finally:
            await reader.close()
        assert [row["id"] for row in found["nodes"]] == [node], (
            f"{node} must be readable in {graph} after the commit"
        )
