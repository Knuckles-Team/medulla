"""MEDULLA-CONTRACT-R072.2 served proof: a retried update with one key applies once."""

from __future__ import annotations

import uuid

import pytest

SPARQL_UPDATE_EVENT = "sparql_http_update_v1"
CONSTRUCT = "CONSTRUCT { ?s ?p ?o } WHERE { VALUES ?s { <http://ex/idem> } ?s ?p ?o }"


def _triples(client) -> set[str]:
    result = client.rdf.sparql(CONSTRUCT, graph_media_type="application/n-triples")
    assert result.graph_body is not None
    return {line for line in result.graph_body.splitlines() if line}


@pytest.mark.spec("MEDULLA-CONTRACT-R072")
@pytest.mark.spec("MEDULLA-CONTRACT-R072.2")
def test_a_retried_update_with_one_key_applies_once(clean_graph) -> None:
    key = f"k-{uuid.uuid4()}"
    update = 'INSERT DATA { <http://ex/idem> <http://ex/p> "one" }'

    first = clean_graph.apply_mutation(SPARQL_UPDATE_EVENT, update, idempotency_key=key)
    assert first["inserted"] == 1
    assert not first.get("replayed")
    assert first["batch_id"]
    assert len(_triples(clean_graph)) == 1

    # The retry answers the first report and applies nothing.
    second = clean_graph.apply_mutation(
        SPARQL_UPDATE_EVENT, update, idempotency_key=key
    )
    assert second["replayed"] is True
    assert second["batch_id"] == first["batch_id"]
    assert second["inserted"] == first["inserted"]
    assert len(_triples(clean_graph)) == 1

    # The same key over other text refuses before any write.
    other = 'INSERT DATA { <http://ex/idem> <http://ex/p> "two" }'
    with pytest.raises(Exception, match="IDEMPOTENCY_KEY_REUSED"):
        clean_graph.apply_mutation(SPARQL_UPDATE_EVENT, other, idempotency_key=key)
    assert len(_triples(clean_graph)) == 1

    # No key: today's behaviour, the update applies on its own.
    keyless = clean_graph.apply_mutation(SPARQL_UPDATE_EVENT, other)
    assert keyless["inserted"] == 1
    assert len(_triples(clean_graph)) == 2
