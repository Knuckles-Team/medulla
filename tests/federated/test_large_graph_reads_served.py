"""MEDULLA-FEDERATED-QUERY-R768.5: a query that reads the store ends with its client.

The budget is small, so every question on the graph reads the store, and one person
has one place among these queries. A question without an end takes it. When its client
leaves, the place is free again, and not when the time limit of the request is over.
"""

from __future__ import annotations

import threading
import time
from pathlib import Path

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    bootstrap_context,
    request_context,
    spawn_one_engine,
)

from medulla.client import SyncMedullaClient

pytestmark = [
    pytest.mark.no_engine,  # The test owns an engine with settings of its own.
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R768.5"),
]

LINES = 3_000
FIRST = "SELECT ?o WHERE { <http://ex/s1> <http://ex/p> ?o }"
ENDLESS = (
    "SELECT (COUNT(*) AS ?n) WHERE { { ?a ?p ?b } "
    "{ SELECT ?c { ?c ?q ?d } LIMIT 300 } { SELECT ?e { ?e ?r ?f } LIMIT 300 } "
    "{ SELECT ?g { ?g ?t ?h } LIMIT 300 } }"
)


def _connected(socket_path: str, context) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret="test-medulla-secret",
        verified_context=context,
    )


def _asked(client: SyncMedullaClient, query: str) -> tuple[threading.Thread, list]:
    """A question on a thread of its own, and where its answer or its error is put."""
    out: list = []

    def ask() -> None:
        try:
            out.append(client.rdf.sparql(query).rows)
        except Exception as error:
            out.append(error)

    thread = threading.Thread(target=ask, daemon=True)
    thread.start()
    return thread, out


def test_a_client_that_leaves_gives_its_place_back(tmp_path: Path) -> None:
    settings = {
        "MEDULLA_SPARQL_READ_MAX_BYTES": str(1 << 20),
        "MEDULLA_SPARQL_STORE_READS": "2",
        "RUST_LOG": "warn",
    }
    with spawn_one_engine(tmp_path, settings) as engine:
        first = _connected(engine.socket_path, bootstrap_context())
        first.consensus.bootstrap_system_identity(
            agent_id=TEST_AGENT_ID, signer_id=TEST_AGENT_ID, signer_key=TEST_SIGNER_KEY
        )
        first.close()
        lines = "".join(
            f'<http://ex/s{n}> <http://ex/p> "value {n}" .\n' for n in range(LINES)
        )
        engine.client.rdf.add_triples_chunked(
            [lines.encode()],
            graph="__commons__",
            media_type="application/n-triples",
            chunk_bytes=1 << 18,
        )
        assert len(engine.client.rdf.sparql(FIRST).rows) == 1

        leaves = _connected(engine.socket_path, request_context())
        slow, slow_out = _asked(leaves, ENDLESS)
        time.sleep(1.0)
        assert slow.is_alive(), slow_out
        waits, answer = _asked(engine.client, FIRST + " # again")
        time.sleep(1.0)
        assert waits.is_alive(), "the place of this person is taken"

        leaves.close()
        gone = time.monotonic()
        waits.join(timeout=20)
        seconds = time.monotonic() - gone
        print(f"the place was free {seconds:.2f} s after the client left")
        assert answer and not isinstance(answer[0], Exception), answer
        assert len(answer[0]) == 1
        assert seconds < 2.0, seconds
