"""Cross-modal SEAM regression — served end-to-end
(CONCEPT:MEDULLA-KG.compute.cross-modal-seam).

These exercise the write→read cross-modal seams through the REAL served engine (the
`clean_graph` fixture in conftest.py builds `--features full` and connects a
`SyncMedullaClient` over the socket), so they need a LIVE engine to run — they
are skipped/uncollected only if the served fixture is unavailable.

Seam 1: a node written with an embedding + a type the reasoner subsumes is BOTH
        reasoner-inferred AND vector-discoverable by the next query.
Seam 2: a SPARQL-style axiom UPDATE (DELETE+INSERT effect) is visible to BOTH a fresh
        OWL reasoning pass AND a hybrid vector retrieve over the changed set.
"""

import os
import re
import time
from pathlib import Path

import pytest

RDF_TYPE = "<http://www.w3.org/1999/02/22-rdf-syntax-ns#type>"
SUBCLASS = "<http://www.w3.org/2000/01/rdf-schema#subClassOf>"


def test_add_embedding_then_reason_then_discover(clean_graph):
    """Write node(type+embedding) → reason(subclass) → discover returns the fresh node.

    Proves the freshly written node is visible to BOTH the reasoner (a new inferred
    type) and the vector/keyword discovery surface, cross-transaction.
    """
    gc = clean_graph
    gc.nodes.add("rex", {"type": "Dog", "name": "Rex", "description": "a good dog"})
    gc.graph.add_embedding("rex", [1.0, 0.0, 0.0])

    # Reason: Dog ⊑ Animal ⇒ rex is inferred an Animal (materialized).
    res = gc.reasoning.reason(subclass_relations=[("Dog", "Animal")])
    assert res["inferred_count"] >= 1, "the subclass axiom produced an inference"
    inferred_objs = {t.get("object") for t in res.get("inferred_triples", [])}
    assert "Animal" in inferred_objs, f"rex inferred as Animal, got {inferred_objs}"

    # Discover: the fresh node surfaces via hybrid keyword + vector retrieval.
    out = gc.graph.discover(["dog", "rex"], [1.0, 0.0, 0.0], k=5)["hits"]
    ids = {row["id"] for row in out}
    assert "rex" in ids, f"the freshly written node must be discoverable, got {ids}"


def test_sparql_update_then_hybrid_retrieve(clean_graph):
    """A SPARQL-style axiom UPDATE (re-parent Dog from Mammal to Animal) affects BOTH a
    fresh OWL reasoning pass AND a vector/hybrid retrieve over the changed set.

    The wire-native SPARQL UPDATE is the HTTP ``POST /sparql``
    (application/sparql-update)
    endpoint; over the socket client the same DELETE/INSERT change set is effected with
    ``rdf.remove_triples`` + ``rdf.add_triples`` (the reusable retract/insert ops the
    UPDATE executor itself calls).
    """
    gc = clean_graph
    rex = "<http://ex/rex>"
    dog = "<http://ex/Dog>"

    # X5-enforce (CONCEPT:MEDULLA-KG.ontology.rdf-update-guard):
    # AddTriples/RemoveTriples
    # unconditionally require a registered integrity policy before accepting ANY RDF
    # write -- there is no "no policy configured" pass-through. Register a shape that
    # targets a class this test never uses, so it validates successfully without
    # constraining anything the seam below actually writes.
    gc.rdf.icv_configure(
        "@prefix sh: <http://www.w3.org/ns/shacl#> .\n"
        "@prefix ex: <http://ex/> .\n"
        "ex:NoOpShape a sh:NodeShape ; sh:targetClass ex:UnusedByThisTest .\n"
    )

    # Seed: rex a Dog ; Dog ⊑ Mammal ; give rex an embedding for the vector leg.
    gc.rdf.add_triples(
        ntriples=(f"{rex} {RDF_TYPE} {dog} .\n{dog} {SUBCLASS} <http://ex/Mammal> .\n")
    )
    gc.graph.add_embedding("<http://ex/rex>", [1.0, 0.0, 0.0])

    # BEFORE: rex is not yet an Animal.
    before = gc.rdf.owl_reason(target_class="http://ex/Animal")
    before_animals = {i[0] for i in before.get("instances", [])}
    assert rex not in before_animals

    # UPDATE (DELETE + INSERT WHERE effect): re-parent Dog from Mammal to Animal.
    gc.rdf.remove_triples(ntriples=f"{dog} {SUBCLASS} <http://ex/Mammal> .")
    gc.rdf.add_triples(ntriples=f"{dog} {SUBCLASS} <http://ex/Animal> .")

    # AFTER — REASONING: the fresh pass infers rex is now an Animal.
    after = gc.rdf.owl_reason(target_class="http://ex/Animal")
    after_animals = {i[0] for i in after.get("instances", [])}
    assert rex in after_animals, (
        f"the axiom UPDATE must be visible to reasoning, got {after_animals}"
    )

    # AFTER — VECTOR/HYBRID: a hybrid discover over the changed set still surfaces rex,
    # so the new knowledge affects the vector-reranked retrieval too.
    out = gc.graph.discover(["animal"], [1.0, 0.0, 0.0], k=5)["hits"]
    assert any(row["id"] == "<http://ex/rex>" for row in out), (
        "the re-parented node must still be vector-discoverable after the update"
    )


_ANSI = re.compile(r"\x1b\[[0-9;]*m")


def _engine_log_lines(marker: str) -> list[str]:
    """The session engine's log lines holding ``marker``, terminal colouring removed."""
    log_path = Path(os.environ["GRAPH_SERVICE_SOCKET"]).with_name("engine.log")
    text = log_path.read_text(encoding="utf-8", errors="replace")
    plain = (_ANSI.sub("", line) for line in text.splitlines())
    return [line for line in plain if marker in line]


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R608.7")
def test_owl_reason_logs_a_start_line_and_a_finish_line_with_the_elapsed_time(
    clean_graph,
):
    """One served OwlReason adds one start line and one finish line to the engine log.

    The finish line carries the elapsed milliseconds and whether the compute
    completed; neither line carries a class name, an IRI or a triple.
    """
    gc = clean_graph
    started_before = len(_engine_log_lines("owl_reason started"))
    finished_before = len(_engine_log_lines("owl_reason finished"))
    gc.rdf.icv_configure(
        "@prefix sh: <http://www.w3.org/ns/shacl#> .\n"
        "@prefix ex: <http://ex/> .\n"
        "ex:NoOpShape a sh:NodeShape ; sh:targetClass ex:UnusedByThisTest .\n"
    )
    gc.rdf.add_triples(
        ntriples=f"<http://ex/rex> {RDF_TYPE} <http://ex/Dog> .\n"
        f"<http://ex/Dog> {SUBCLASS} <http://ex/Animal> .\n"
    )
    result = gc.rdf.owl_reason(target_class="http://ex/Animal")
    assert "<http://ex/rex>" in {row[0] for row in result.get("instances", [])}

    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        started = _engine_log_lines("owl_reason started")
        finished = _engine_log_lines("owl_reason finished")
        if len(started) > started_before and len(finished) > finished_before:
            break
        time.sleep(0.2)
    assert len(started) == started_before + 1, started
    assert len(finished) == finished_before + 1, finished
    assert re.search(r"nodes=\d+", started[-1]), started[-1]
    assert re.search(r"elapsed_ms=\d+", finished[-1]), finished[-1]
    assert "completed=true" in finished[-1], finished[-1]
    for line in (started[-1], finished[-1]):
        assert "http://ex/" not in line, line
