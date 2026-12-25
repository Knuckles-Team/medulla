"""MEDULLA-UNIFIED-DATA-PLANE-R796.2 served proof: an inferred type holds at commit.

The graph holds `:Dog rdfs:subClassOf :Animal`. A shape requires every object of
`:owns` to be an `:Animal`. The write `:a :owns :rex . :rex a :Dog` refuses while the
policy does not ask for inferences and commits once it does.
"""

from __future__ import annotations

import os
import time
from collections.abc import Iterator

import pytest
from conftest import register_commons_agents, request_context

from medulla.client import EngineResponseError, SyncMedullaClient

EX = "http://example.test/"
WRITER = "agent-inference-writer"
#: The N-Triples form of the Turtle ``a`` keyword: the write body below is sent
#: as N-Triples, where ``a`` is not a predicate IRI (MEDULLA-UNIFIED-DATA-
#: PLANE-R796.2's write is asserted, not parsed as Turtle).
RDF_TYPE = "<http://www.w3.org/1999/02/22-rdf-syntax-ns#type>"
SHAPES = f"""
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <{EX}> .
ex:OwnerShape a sh:NodeShape ;
    sh:targetSubjectsOf ex:owns ;
    sh:property [ sh:path ex:owns ; sh:class ex:Animal ] .
"""


@pytest.fixture(autouse=True)
def _no_inferences_afterwards(clean_graph) -> Iterator[None]:
    """The tests share one graph, and a policy outlives the rows `clear` removes."""
    yield
    clean_graph.rdf.icv_configure(SHAPES)


TBOX = f"<{EX}Dog> <http://www.w3.org/2000/01/rdf-schema#subClassOf> <{EX}Animal> ."
WRITE = f"<{EX}a> <{EX}owns> <{EX}rex> .\n<{EX}rex> {RDF_TYPE} <{EX}Dog> ."


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R796")
@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R796.2")
def test_a_shape_needing_an_inferred_type_is_enforced_at_commit(clean_graph) -> None:
    """Verifies MEDULLA-UNIFIED-DATA-PLANE-R796.2: commit with the flag, refusal
    without."""
    rdf = clean_graph.rdf
    assert rdf.icv_configure(SHAPES)
    rdf.add_triples(ntriples=TBOX)

    with pytest.raises(EngineResponseError, match="integrity"):
        rdf.add_triples(ntriples=WRITE)

    assert rdf.icv_configure(SHAPES, inferences=True)
    rdf.add_triples(ntriples=WRITE)
    assert f"<{EX}rex>" in rdf.get_rdf()


def _status_after(client, derived_id: str, expected: str, *, seconds: float = 60.0):
    """Read the materialization status until it names ``expected`` (a bounded wait on
    an observable state; the projection applies committed writes in the background)."""
    deadline = time.monotonic() + seconds
    status = client.query.materialization_status(derived_id)
    while status.outcome != expected and time.monotonic() < deadline:
        time.sleep(0.2)
        status = client.query.materialization_status(derived_id)
    return status


def _recompute(client, derived_id: str, *, seconds: float = 60.0) -> None:
    """Recompute at the version the projection has reached. The projection applies the
    committed writes in the background, and the fence refuses a recompute below the
    newest one, so the caller reads the version again and repeats."""
    deadline = time.monotonic() + seconds
    while True:
        version = client.query.materialization_status(derived_id).source_graph_version
        try:
            client.query.recompute_materialization(derived_id, version)
            return
        except EngineResponseError as refusal:
            fenced = "STALE_RECOMPUTE_FENCE" in str(refusal)
            if not fenced or time.monotonic() >= deadline:
                raise
        time.sleep(0.2)


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R796")
@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R796.1")
def test_stale_entailments_are_not_used_by_the_served_write_path(clean_graph) -> None:
    """Verifies MEDULLA-UNIFIED-DATA-PLANE-R796.1: the write path reads the
    materialization status itself. Once a schema revision marks the entailments
    ``Stale`` the same write that committed while they were ``Fresh`` is refused
    and says so; rebuilding them lets it commit."""
    client = clean_graph
    rdf = client.rdf
    entailments = "entailments:graph-schema-r1"
    client.nodes.add(
        entailments,
        {
            "type": "EntailmentSet",
            "invalidation_deps": ["a", "b", "c"],
            "generating_activity": "graph-schema:r1",
        },
    )
    assert _status_after(client, entailments, "Fresh").outcome == "Fresh"
    assert rdf.icv_configure(SHAPES, inferences=True)
    rdf.add_triples(ntriples=TBOX)

    rdf.import_ontology(
        "entailment-source",
        "http://ex/ontology",
        "2",
        "@prefix owl: <http://www.w3.org/2002/07/owl#> . "
        "<http://ex/Parent> a owl:Class .",
    )
    stale = _status_after(client, entailments, "Stale")
    assert stale.outcome == "Stale", stale

    with pytest.raises(EngineResponseError, match="entailments stale"):
        rdf.add_triples(ntriples=WRITE)

    _recompute(client, entailments)
    assert _status_after(client, entailments, "Fresh").outcome == "Fresh"
    rdf.add_triples(ntriples=WRITE)
    assert f"<{EX}rex>" in rdf.get_rdf()


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R796")
@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R796.3")
def test_a_stored_derived_type_counts_once_the_projection_has_caught_up(
    clean_graph,
) -> None:
    """Verifies MEDULLA-UNIFIED-DATA-PLANE-R796.3: right after a commit the projection
    may be behind, and a write that needs a stored derived type is refused with that
    reason; repeated, it commits. A write whose types follow from the graph never waits.
    The rows its caller may not read change nothing about that."""
    assert clean_graph.rdf.icv_configure(SHAPES, inferences=True)
    for number in range(3):
        clean_graph.nodes.add(f"unowned-{number}", {"type": "Dataset"})
    register_commons_agents(WRITER)
    writer = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(agent_id=WRITER),
    )
    try:
        _write_beside_the_projection(writer)
    finally:
        writer.close()


def _write_beside_the_projection(client: SyncMedullaClient) -> None:
    rdf = client.rdf
    client.nodes.add(f"<{EX}rex>", {"inferred_types": [f"{EX}Animal"]})
    for number in range(4):
        own = f"<{EX}own{number}> <{EX}owns> <{EX}pet{number}> ."
        typed = f"<{EX}pet{number}> {RDF_TYPE} <{EX}Animal> ."
        rdf.add_triples(ntriples=f"{own}\n{typed}")
        deadline = time.monotonic() + 30
        while True:
            try:
                rdf.add_triples(ntriples=f"<{EX}b{number}> <{EX}owns> <{EX}rex> .")
                break
            except EngineResponseError as refusal:
                assert refusal.code == "ENTAILMENTS_BEHIND", refusal
                assert time.monotonic() < deadline, refusal
            time.sleep(0.05)
