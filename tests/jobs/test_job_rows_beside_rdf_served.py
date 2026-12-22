"""A graph that holds the result rows of a job takes RDF writes."""

import os
import time
import uuid

import pytest
from _sparql_solutions import solution_values
from conftest import request_context

from medulla.client import SyncMedullaClient

LABEL = "http://www.w3.org/2000/01/rdf-schema#label"


def _finished(client, job_id: str) -> None:
    deadline = time.monotonic() + 60
    while (
        "succeeded" not in str((status := client.jobs.status(job_id))["state"]).lower()
    ):
        assert time.monotonic() < deadline, status
        time.sleep(0.2)


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R051.2")
def test_a_graph_with_a_job_result_takes_an_rdf_write(clean_graph):
    graph = f"job-rows-{uuid.uuid4().hex[:8]}"
    clean_graph.tenants.create(graph)
    kind = {"MineAssociate": {"transactions": [["a", "b"], ["a", "c"]]}}
    _finished(clean_graph, clean_graph.jobs.submit(graph, kind)["job_id"])
    client = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(),
    )
    try:
        assert "jobdataset:" in str(client.query.cypher_read("MATCH (n) RETURN n"))
        client.rdf.add_triples(ntriples=f'<urn:job-rows:a> <{LABEL}> "one" .\n')
        client.apply_mutation(
            "SparqlUpdate", f'INSERT DATA {{ <urn:job-rows:b> <{LABEL}> "two" }}'
        )
        found = client.rdf.sparql(f"SELECT ?o WHERE {{ ?s <{LABEL}> ?o }}")
        labels = {row["o"] for row in solution_values(found)}
        assert {"one", "two"} <= labels
    finally:
        client.close()
