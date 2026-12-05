"""MEDULLA-FEDERATED-QUERY-R751.2 served proof: an RDF-only node is found by keyword.

Two nodes are loaded through the graph-store route, one carrying only an `rdfs:label`
literal and one carrying only a `dcterms:description` literal. A keyword `Discover`
with no embedding ranks each node first for a word of its literal.
"""

from __future__ import annotations

import pytest

RDFS = "http://www.w3.org/2000/01/rdf-schema#"
DCTERMS = "http://purl.org/dc/terms/"


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R751")
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R751.2")
def test_a_node_loaded_from_rdf_is_found_by_its_label(clean_graph) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R751.2: both nodes rank first for their word."""
    clean_graph.rdf.icv_configure(
        "@prefix sh: <http://www.w3.org/ns/shacl#> .\n"
        "<urn:shape:none> a sh:NodeShape ; sh:targetClass <urn:none> .\n"
    )
    clean_graph.rdf.add_triples(
        ntriples=(
            f'<urn:n1> <{RDFS}label> "orbital relay" .\n'
            f'<urn:n2> <{DCTERMS}description> "warehouse routing" .\n'
        )
    )
    for word, node in (("orbital", "<urn:n1>"), ("routing", "<urn:n2>")):
        hits = clean_graph.graph.discover([word], [], k=5)["hits"]
        assert hits, word
        assert hits[0]["id"] == node, word
        assert hits[0]["score"] > 0.0, word
