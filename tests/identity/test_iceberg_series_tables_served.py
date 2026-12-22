"""The Iceberg listener does not start beside the sweep that makes series tables.

Those tables record no owner, so the listener could show them to nobody. Alone it
starts, says that its catalog is empty, and admits no token with `kg:admin`.
"""

# spec: MEDULLA-UNIFIED-DATA-PLANE-R039
from __future__ import annotations

import http.client
import time
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    _start_engine,
    bootstrap_context,
    request_context,
    stop_server,
    wait_for_server,
)
from test_token_audience_served import AUDIENCE, ISSUER, SECRET, _free_ports, _Issuer

from medulla.client import SyncMedullaClient

pytestmark = pytest.mark.no_engine
DRAINED = "Lake materialize sweep: 1 series drained, 0 errors"
REFUSED = "does not start, because MEDULLA_LAKE_MATERIALIZE_INTERVAL_SECS is set"


def _get(port: int, path: str, token: str | None) -> tuple[int, str]:
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
    headers = {} if token is None else {"Authorization": f"Bearer {token}"}
    try:
        connection.request("GET", path, headers=headers)
        answer = connection.getresponse()
        return answer.status, answer.read().decode()
    finally:
        connection.close()


def test_the_listener_does_not_start_beside_the_sweep(tmp_path) -> None:
    issuer = _Issuer()
    (port,) = _free_ports(1)
    listener = {
        "MEDULLA_ICEBERG_ADDR": f"127.0.0.1:{port}",
        "MEDULLA_ICEBERG_JWT_ISSUER": ISSUER,
        "MEDULLA_ICEBERG_JWT_AUDIENCE": AUDIENCE,
        "MEDULLA_ICEBERG_JWKS_URL": issuer.url,
    }
    sweep = {"MEDULLA_LAKE_MATERIALIZE_INTERVAL_SECS": "1"}
    try:
        with _engine(tmp_path, "series-sweep", listener | sweep) as (socket_path, log):
            _write_a_series(socket_path)
            _wait_for(log, DRAINED)
            assert REFUSED in log.read_text(errors="replace")
            with pytest.raises(ConnectionRefusedError):
                _get(port, "/v1/namespaces", None)
        with _engine(tmp_path, "listener-only", listener) as (_, log):
            _wait_for(log, "In this version its catalog is empty")
            for scope, status in (("kg:read", 200), ("kg:admin", 403)):
                token = issuer.token(AUDIENCE, sub="usr:a", roles=[], scope=scope)
                assert _get(port, "/v1/namespaces", token)[0] == status
            assert _get(port, "/v1/namespaces", None)[0] == 403
    finally:
        issuer.server.shutdown()
        issuer.server.server_close()


@contextmanager
def _engine(root: Path, name: str, env: dict[str, str]) -> Iterator[tuple[str, Path]]:
    process, socket_path, log_path = _start_engine(root, name, env)
    try:
        wait_for_server(process, socket_path, name=name, log_path=log_path)
        yield socket_path, log_path
    finally:
        stop_server(process, name=name, log_path=log_path)


def _wait_for(log: Path, line: str) -> None:
    deadline = time.monotonic() + 60
    while line not in log.read_text(errors="replace"):
        assert time.monotonic() < deadline, f"the log never said: {line}"
        time.sleep(0.2)


def _write_a_series(socket_path: str) -> None:
    for context in (bootstrap_context(), request_context()):
        client = SyncMedullaClient.connect(
            socket_path=socket_path, auth_secret=SECRET, verified_context=context
        )
        try:
            if context["scopes"] == ["security:bootstrap"]:
                client.consensus.bootstrap_system_identity(
                    agent_id=TEST_AGENT_ID,
                    signer_id=TEST_AGENT_ID,
                    signer_key=TEST_SIGNER_KEY,
                )
            else:
                client.timeseries.append("pulse", [(1, [60.0]), (2, [61.0])])
        finally:
            client.close()
