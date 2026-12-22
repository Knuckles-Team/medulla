"""MEDULLA-FEDERATED-QUERY-R752.2 served proof: one TriG body fills two graphs.

One TriG document names graphs A and B and is sent through `add_triples(trig=...)`;
each graph is read back with `Method::Sparql` `named_graph_uris`. An N-Quads body with a
quad in a graph the caller cannot write refuses as a whole and both graphs stay as
they were.
"""

from __future__ import annotations

import os
import uuid

import pytest
from _sparql_solutions import solution_values
from conftest import TEST_AGENT_ID, TEST_SIGNER_KEY, request_context

from medulla.client import EngineResponseError, MedullaClient, SyncMedullaClient

EX = "http://example.test/"
SHAPES = """
@prefix sh: <http://www.w3.org/ns/shacl#> .
<urn:shape:none> a sh:NodeShape ; sh:targetClass <urn:none> .
"""


async def _connect(graph: str, **context: object) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(**context),
    )


def _grant_write(agent_id: str, graphs: list[str]) -> None:
    """Register `agent_id` with read and write on exactly `graphs`.

    The writer also holds the RBAC Admin capability: this suite's
    `icv_configure` calls require the `security:admin` scope, and a non-System
    identity holds it through an explicit Admin grant (the provisioning
    pattern of tests/conftest.py's pack-admin fixture).
    """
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
        admin_role = "suite:dataset-admin"
        system.rbac.add_role(admin_role)
        system.rbac.add_grant(admin_role, "All", "Admin", "Allow")
        roles.append(admin_role)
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


async def _objects(client: MedullaClient, graph: str) -> list[str]:
    rows = solution_values(
        await client.rdf.sparql(
            f"SELECT ?o WHERE {{ GRAPH <{graph}> {{ ?s <{EX}p> ?o }} }}",
            named_graph_uris=[graph],
        )
    )
    return sorted(row["o"] for row in rows)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752")
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752.2")
@pytest.mark.asyncio
async def test_nquads_and_trig_split_into_their_graphs() -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R752.2: both graphs hold exactly their
    triples; the refused body changes nothing."""
    run = uuid.uuid4().hex[:8]
    graph_a, graph_b, graph_c = (f"{EX}g/{run}/{name}" for name in "abc")
    writer = f"dataset-writer-{run}"
    _grant_write(writer, [graph_a, graph_b])

    # A connection does not create its graph: the three graphs are created up front.
    outsider = await _connect(graph_c)
    try:
        for graph in (graph_a, graph_b, graph_c):
            await outsider.tenants.create(graph)
        # The graph the writer cannot write exists: the refusal is not a creation one.
        await outsider.rdf.icv_configure(SHAPES)
    finally:
        await outsider.close()

    client = await _connect(graph_a, agent_id=writer)
    try:
        for graph in (graph_a, graph_b):
            target = await _connect(graph, agent_id=writer)
            try:
                await target.rdf.icv_configure(SHAPES)
            finally:
                await target.close()
        trig = (
            f"<{graph_a}> {{ <{EX}s1> <{EX}p> <{EX}oa> . }}\n"
            f"<{graph_b}> {{ <{EX}s2> <{EX}p> <{EX}ob> . }}\n"
        )
        await client.rdf.add_triples(trig=trig)
        assert await _objects(client, graph_a) == [f"{EX}oa"]
        assert await _objects(client, graph_b) == [f"{EX}ob"]

        # A quad in a graph the caller cannot write refuses the whole body.
        nquads = (
            f"<{EX}s3> <{EX}p> <{EX}oa2> <{graph_a}> .\n"
            f"<{EX}s4> <{EX}p> <{EX}oc> <{graph_c}> .\n"
        )
        with pytest.raises(EngineResponseError, match="RDF_DATASET_GRAPH_MISMATCH"):
            await client.rdf.add_triples(nquads=nquads)
        assert await _objects(client, graph_a) == [f"{EX}oa"]
        assert await _objects(client, graph_b) == [f"{EX}ob"]
    finally:
        await client.close()


CATALOG = "https://knuckles-team.github.io/ontology/catalog#"
CONNECTOR_PACK = "https://knuckles-team.github.io/ontology/connector-pack#"
SKOS = "http://www.w3.org/2004/02/skos/core#"
XSD = "http://www.w3.org/2001/XMLSchema#"


def _article(version: int) -> str:
    """One article about a resource its connector owns (MEDULLA-TYPED-PACKS-R106.4)."""
    connector = "urn:medulla:connector:invoices"
    asset = "urn:medulla:asset:resource:invoices"
    domain = "urn:medulla:asset:domain:finance"
    article = "article:onboarding"
    return (
        f"<{connector}> a <{CONNECTOR_PACK}Connector> .\n"
        f"<{EX}Invoice> a <http://www.w3.org/2002/07/owl#Class> .\n"
        f"<{asset}> a <{CATALOG}DataResource> ;\n"
        f"  <{CONNECTOR_PACK}ofConnector> <{connector}> ;\n"
        f"  <{CONNECTOR_PACK}servesClass> <{EX}Invoice> ;\n"
        f'  <{CONNECTOR_PACK}digest> "{"ab" * 32}" ;\n'
        f'  <{CATALOG}flag> "owner_missing" ; <{SKOS}prefLabel> "invoices" .\n'
        # Neither has an owner, so the writer states that.
        f'<{domain}> a <{CATALOG}BusinessDomain> ; <{CATALOG}flag> "owner_missing" .\n'
        f'<{article}> a <{CATALOG}ArticleAsset> ; <{CATALOG}flag> "owner_missing" ;\n'
        f'  <{CATALOG}author> "usr:writer" ;\n'
        f'  <{CATALOG}articleVersion> "{version}"^^<{XSD}nonNegativeInteger> ;\n'
        f'  <{CATALOG}articleStatus> "draft" ;\n'
        f"  <{CATALOG}aboutAsset> <{asset}> ; <{CATALOG}inBusinessDomain> <{domain}> ."
    )


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752")
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752.1")
@pytest.mark.asyncio
async def test_a_dataset_write_runs_the_catalog_guards_on_every_graph() -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R752: an article written into a second graph at
    a lower version refuses the whole body with the own-graph code, and the first
    graph keeps what it held."""
    run = uuid.uuid4().hex[:8]
    graph_a, graph_b = (f"{EX}g/{run}/{name}" for name in "ab")
    writer = f"catalog-dataset-writer-{run}"
    _grant_write(writer, [graph_a, graph_b])
    # A connection does not create its graph: both graphs are created up front.
    creator = await _connect(graph_a)
    try:
        for graph in (graph_a, graph_b):
            await creator.tenants.create(graph)
    finally:
        await creator.close()
    for graph in (graph_a, graph_b):
        target = await _connect(graph, agent_id=writer)
        try:
            await target.rdf.icv_configure(SHAPES)
        finally:
            await target.close()
    in_b = await _connect(graph_b, agent_id=writer)
    client = await _connect(graph_a, agent_id=writer)
    try:
        await in_b.rdf.add_triples(turtle=_article(2))
        trig = (
            f"<{graph_a}> {{ <{EX}s1> <{EX}p> <{EX}oa> . }}\n"
            f"<{graph_b}> {{ {_article(1)} }}\n"
        )
        with pytest.raises(EngineResponseError, match="ARTICLE_VERSION_INVALID"):
            await client.rdf.add_triples(trig=trig)
        assert await _objects(client, graph_a) == []
    finally:
        await in_b.close()
        await client.close()


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752.3")
@pytest.mark.asyncio
async def test_a_loaded_graph_is_a_set() -> None:
    """A repeated load changes nothing, a graph named twice answers once, and a
    deleted relation is gone."""
    graph = f"{EX}g/{uuid.uuid4().hex[:8]}/set"
    # A body repeats a triple, and the whole body is sent twice.
    line = f"<{EX}a> <{EX}p> <{EX}b> .\n"
    body = line + line + f'<{EX}a> <{EX}q> <{EX}b> .\n<{EX}a> <{EX}l> "x" .\n'
    everything = "SELECT ?s ?p ?o WHERE { ?s ?p ?o }"
    counted = f"SELECT (COUNT(*) AS ?n) WHERE {{ <{EX}a> ?p ?o }}"

    client = await _connect(graph)
    try:
        await client.tenants.create(graph)
        await client.rdf.icv_configure(SHAPES)
        await client.rdf.add_triples(ntriples=body)
        first = await client.rdf.sparql(everything)
        assert await client.edges.count() == 2
        await client.rdf.add_triples(ntriples=body)
        assert await client.edges.count() == 2
        again = await client.rdf.sparql(everything)
        assert sorted(map(str, again.rows)) == sorted(map(str, first.rows))
        for uris in (None, [graph]):
            answer = await client.rdf.sparql(
                counted, graph=graph if uris else None, default_graph_uris=uris
            )
            assert solution_values(answer) == [{"n": "3"}]

        delete = f"DELETE DATA {{ {line} }}"
        await client.apply_mutation("sparql_http_update_v1", delete)
        assert await client.edges.count() == 1
        assert solution_values(await client.rdf.sparql(counted)) == [{"n": "2"}]
    finally:
        await client.close()
