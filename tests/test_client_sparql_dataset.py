"""MEDULLA-FEDERATED-QUERY-R746.4: the client names the dataset of a SPARQL read.

Fake-client unit tests only: the request a call would send is inspected, never sent.
"""

from __future__ import annotations

from typing import Any

import pytest

from medulla.client import MedullaClient, RdfClient

pytestmark = pytest.mark.no_engine

QUERY = "SELECT * WHERE { ?s ?p ?o }"
RESULT: dict[str, object] = {"vars": [], "rows": [], "proofs": []}


class _FakeClient(MedullaClient):
    def __init__(self) -> None:
        self.sent: list[tuple[str, dict[str, Any] | None]] = []

    async def _send(
        self,
        method: str,
        params: dict[str, Any] | None = None,
        graph: str | None = None,
        *,
        idempotency_key: str | None = None,
    ) -> Any:
        self.sent.append((method, params))
        return RESULT


# spec: MEDULLA-FEDERATED-QUERY-R746.4
@pytest.mark.asyncio
async def test_dataset_arguments_reach_the_request_and_a_relative_iri_refuses() -> None:
    low_level = _FakeClient()
    rdf = RdfClient(low_level)

    await rdf.sparql(QUERY)
    assert low_level.sent[-1][1] == {
        "query": QUERY,
        "base_iri": "",
        "type_convention": "",
    }, "a call without a dataset sends neither field"

    await rdf.sparql(
        QUERY,
        default_graph_uris=["http://example.org/catalog#v1", "urn:graph:policy"],
        named_graph_uris=("http://example.org/provenance%2Fold",),
    )
    params = low_level.sent[-1][1]
    assert params is not None
    assert params["default_graph_uris"] == [
        "http://example.org/catalog#v1",
        "urn:graph:policy",
    ], "a name is sent byte for byte"
    assert params["named_graph_uris"] == ["http://example.org/provenance%2Fold"]

    sent_before = len(low_level.sent)
    for field in ("default_graph_uris", "named_graph_uris"):
        for bad in ("", "relative/graph", "no scheme", "http://"):
            with pytest.raises(ValueError, match="SPARQL_DATASET_IRI_INVALID"):
                uris = ["http://example.org/ok", bad]
                if field == "default_graph_uris":
                    await rdf.sparql(QUERY, default_graph_uris=uris)
                else:
                    await rdf.sparql(QUERY, named_graph_uris=uris)
    assert len(low_level.sent) == sent_before, "a relative IRI never sends"
