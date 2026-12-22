"""An update with a ``LOAD`` is refused without a look at its address
(MEDULLA-FEDERATED-QUERY-R707.7).

A lookup would show in the answer: a name that no name service knows, a private address
and a public one would be refused for different reasons. The engine gives one answer to
all of them, and a listener on this host receives no connection.
"""

from __future__ import annotations

import socket
from typing import Any

import pytest

from medulla.client import EngineResponseError

SPARQL_UPDATE_EVENT = "sparql_http_update_v1"
CODE = "SPARQL_LOAD_SOURCE_NOT_ALLOWED"


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R707.7")
def test_no_name_is_looked_up(clean_graph: Any) -> None:
    listener = socket.create_server(("127.0.0.1", 0))
    listener.settimeout(0.5)
    port = listener.getsockname()[1]
    addresses = (
        "http://no-such-name.example.invalid/data.nt",
        f"http://127.0.0.1:{port}/data.nt",
        "https://10.0.0.5/data.nt",
        "https://192.0.2.1/data.nt",
        "urn:not-an-address",
    )
    try:
        answers = set()
        for address in addresses:
            with pytest.raises(EngineResponseError) as refused:
                clean_graph.apply_mutation(
                    SPARQL_UPDATE_EVENT,
                    f"LOAD <{address}> INTO GRAPH <http://ex/loaded>",
                )
            assert CODE in str(refused.value), str(refused.value)
            assert address not in str(refused.value)
            answers.add(str(refused.value))
        assert len(answers) == 1, answers

        # LOAD SILENT changes nothing and creates no graph, whatever it names.
        graphs = {entry["name"] for entry in clean_graph.tenants.list()}
        for address in addresses:
            report = clean_graph.apply_mutation(
                SPARQL_UPDATE_EVENT,
                f"LOAD SILENT <{address}> INTO GRAPH <http://ex/loaded>",
            )
            assert (report["inserted"], report["deleted"]) == (0, 0), report
        assert {entry["name"] for entry in clean_graph.tenants.list()} == graphs

        with pytest.raises(TimeoutError):
            listener.accept()
    finally:
        listener.close()
