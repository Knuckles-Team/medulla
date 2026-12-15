"""Engine-side response-size guard
(CONCEPT:MEDULLA-KG.ingest.resets-socket-so-assimilation)
— round trip.

The unbounded ``GetNodes`` full-graph dump is refused once the graph exceeds the
``MEDULLA_MAX_RESPONSE_NODES`` cap: the engine returns a typed
``RESULT_TOO_LARGE`` error (NOT a gigabyte payload, NOT a dropped connection),
which the Python client surfaces as a catchable :class:`ResultTooLargeError`.

This spins up a DEDICATED server with a low cap on its own socket so the
threshold is reachable — the session-wide server in ``conftest.py`` keeps the
production default (50_000). The cap must sit ABOVE the graph-creation
materialization of MEDULLA-TYPED-PACKS-R108.3 (a created graph carries the
catalog nodes of its own record — asset, ontology and named-graph markers plus
the seeded catalog stored queries), so the cap is a value comfortably above
that baseline rather than a bare handful; both tests count the engine-
materialized baseline with the cap-UNAFFECTED bounded read and assert the exact
boundary against it.
"""

from __future__ import annotations

import os
import subprocess
import time

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    _prebuilt_test_binary,
    bootstrap_context,
    request_context,
    strict_server_env,
)

from medulla.client import ResultTooLargeError, SyncMedullaClient

_SECRET = "test-medulla-secret"
# Comfortably above the R108.3 graph-creation materialization (currently 11
# catalog nodes per graph) so an almost-empty graph is still "under the cap".
_CAP = 64


@pytest.fixture(scope="module")
def capped_server(tmp_path_factory: pytest.TempPathFactory):
    rust_dir = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
    runtime = tmp_path_factory.mktemp("medulla-guard")
    sock = str(runtime / "capped.sock")

    # `persist_dir` MUST be passed through to `strict_server_env` explicitly.
    # This module launches its OWN dedicated server, independent of the shared
    # session engine in conftest.py -- but that session fixture's `os.environ.
    # update(server_env)` leaves `GRAPH_SERVICE_PERSIST_DIR` pointing at ITS OWN
    # persist dir in the ambient process environment for the rest of the pytest
    # run. Omitting `persist_dir` here means `env = {**os.environ, **strict_
    # server_env(...)}` silently inherits that ambient value instead of this
    # module's own, and the dedicated server then refuses to start ("persist dir
    # ... is already locked by another medulla engine") because the
    # still-running session engine already holds that directory's lock -- the
    # exact ambient-global-state class this repo's AGENTS.md (GOC-70) calls out.
    persist_dir = str(runtime / "persist")
    os.makedirs(persist_dir, exist_ok=True)
    env = {
        **os.environ,
        **strict_server_env(
            str(runtime / "security"),
            auth_secret=_SECRET,
            persist_dir=persist_dir,
        ),
        "MEDULLA_MAX_RESPONSE_NODES": str(_CAP),
    }
    # Prefer the shared `MEDULLA_TEST_BINARY` (see conftest.py's
    # `_prebuilt_test_binary()`) so this module never pays for its own `cargo
    # build`/`cargo run` compile when a caller already has a matching binary.
    prebuilt = _prebuilt_test_binary()
    if prebuilt is not None:
        command = [prebuilt, "--socket-path", sock]
    else:
        command = [
            "cargo",
            "run",
            "--features",
            # Not plain `full`: this module and `test_viz_client.py`/
            # `test_epi_gapfill_roundtrip.py`/`test_graceful_shutdown.py` all
            # build to the SAME shared `target-isolated` output (`.cargo/
            # config.toml`); if they requested different feature strings,
            # whichever ran later would pay a ~40-60s relink of the earlier
            # one's build -- often enough to blow the 60s pytest-timeout.
            # `viz-static-export` is unused here but a strict superset is
            # always a safe substitute for `full` alone.
            "full viz-static-export",
            "--bin",
            "medulla-server",
            "--",
            "--socket-path",
            sock,
        ]
    proc = subprocess.Popen(
        command,
        cwd=rust_dir,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    try:
        for _ in range(120):
            if os.path.exists(sock):
                break
            time.sleep(0.5)
        else:
            pytest.fail("capped medulla-server did not come up")
        bootstrap = SyncMedullaClient.connect(
            socket_path=sock,
            auth_secret=_SECRET,
            verified_context=bootstrap_context(),
        )
        try:
            bootstrap.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        finally:
            bootstrap.close()
        yield sock
    finally:
        proc.terminate()
        proc.wait()


def _bounded_node_ids(client: SyncMedullaClient) -> set[str]:
    """Every node id of the request graph, through the cap-UNAFFECTED bounded
    read: an empty label means no label filter and limit 0 means no cap."""
    return {node_id for node_id, _ in client.nodes.list_by_label("", 0)}


def test_under_cap_returns_data(capped_server: str) -> None:
    client = SyncMedullaClient.connect(
        socket_path=capped_server,
        graph_name="guard:under",
        auth_secret=_SECRET,
        verified_context=request_context(),
    )
    client.tenants.create("guard:under")
    before = _bounded_node_ids(client)
    client.nodes.add("a", {"type": "X"})
    client.nodes.add("b", {"type": "X"})
    # The test's premise: the graph — engine-materialized baseline included —
    # is under the cap with the two written nodes.
    assert len(before) + 2 <= _CAP, (len(before), _CAP)
    nodes = client.nodes.list()
    assert {node_id for node_id, _ in nodes} == before | {"a", "b"}


def test_over_cap_raises_result_too_large(capped_server: str) -> None:
    client = SyncMedullaClient.connect(
        socket_path=capped_server,
        graph_name="guard:over",
        auth_secret=_SECRET,
        verified_context=request_context(),
    )
    client.tenants.create("guard:over")
    before = _bounded_node_ids(client)
    # Fill the graph to EXACTLY the cap over the engine-materialized baseline;
    # a dump at exactly the cap is still allowed (the guard refuses > cap).
    fill = _CAP - len(before)
    assert fill > 0, (len(before), _CAP)
    for i in range(fill):
        client.nodes.add(f"n{i}", {"type": "X"})
    assert len(_bounded_node_ids(client)) == _CAP
    client.nodes.list()

    # One past the cap: the typed, catchable refusal.
    client.nodes.add("over", {"type": "X"})
    with pytest.raises(ResultTooLargeError) as excinfo:
        client.nodes.list()
    msg = str(excinfo.value)
    assert msg.startswith("RESULT_TOO_LARGE")
    assert "get_nodes_by_label" in msg

    # The bounded read is UNAFFECTED — it still returns data over the cap.
    bounded = client.nodes.list_by_label("X", fill + 1)
    assert len(bounded) == fill + 1
