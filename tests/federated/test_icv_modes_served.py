"""MEDULLA-UNIFIED-DATA-PLANE-R794.2 served proof: record mode through the client.

A staging graph configured with `record` accepts a violating `add_triples` and holds one
record in `icv_violations`. Switched to `enforce`, the same body refuses; the mode
`audit` is refused `INVALID_ARGUMENT`.
"""

from __future__ import annotations

import pytest

from medulla.client import EngineResponseError

EX = "http://example.test/"
SHAPES = f"""
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <{EX}> .
ex:PersonShape a sh:NodeShape ;
    sh:targetClass ex:Person ;
    sh:property [ sh:path ex:manager ; sh:maxCount 1 ] .
"""
VIOLATING = f"""
<{EX}a> a <{EX}Person> ; <{EX}manager> <{EX}m1> , <{EX}m2> .
"""


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R794")
@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R794.2")
@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R794.3")
def test_a_record_graph_accepts_a_violating_write_and_logs_it(clean_graph) -> None:
    """Verifies MEDULLA-UNIFIED-DATA-PLANE-R794.2: record accepts and logs, enforce
    refuses, an unknown mode is INVALID_ARGUMENT."""
    rdf = clean_graph.rdf
    assert rdf.icv_configure(SHAPES, mode="record")
    rdf.add_triples(turtle=VIOLATING)
    log = rdf.icv_violations(10)
    assert len(log) == 1
    assert log[0]["focus_node"] == f"<{EX}a>"

    assert rdf.icv_configure(SHAPES, mode="enforce")
    with pytest.raises(EngineResponseError, match="integrity"):
        rdf.add_triples(
            turtle=f"<{EX}b> a <{EX}Person> ; <{EX}manager> <{EX}m1> , <{EX}m2> ."
        )

    with pytest.raises(EngineResponseError, match="INVALID_ARGUMENT"):
        rdf.icv_configure(SHAPES, mode="audit")
