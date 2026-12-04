"""MEDULLA-UNIFIED-DATA-PLANE-R796.2 served proof: an inferred type holds at commit.

The graph holds `:Dog rdfs:subClassOf :Animal`. A shape requires every object of
`:owns` to be an `:Animal`. The write `:a :owns :rex . :rex a :Dog` refuses while the
policy does not ask for inferences and commits once it does.
"""

from __future__ import annotations

import pytest

from medulla.client import EngineResponseError

EX = "http://example.test/"
SHAPES = f"""
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <{EX}> .
ex:OwnerShape a sh:NodeShape ;
    sh:targetSubjectsOf ex:owns ;
    sh:property [ sh:path ex:owns ; sh:class ex:Animal ] .
"""
TBOX = f"<{EX}Dog> <http://www.w3.org/2000/01/rdf-schema#subClassOf> <{EX}Animal> ."
WRITE = f"<{EX}a> <{EX}owns> <{EX}rex> .\n<{EX}rex> a <{EX}Dog> ."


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
