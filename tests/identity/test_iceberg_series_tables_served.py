"""Only an administrator reads the table the engine makes from a time series.

The sweep that makes the tables runs once a second. The reader waits for its log
line, so the catalog is not empty merely because the sweep has not run yet.
"""

# spec: MEDULLA-UNIFIED-DATA-PLANE-R039
from __future__ import annotations

import http.client
import time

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


def _get(port: int, path: str, token: str | None) -> tuple[int, str]:
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
    headers = {} if token is None else {"Authorization": f"Bearer {token}"}
    try:
        connection.request("GET", path, headers=headers)
        answer = connection.getresponse()
        return answer.status, answer.read().decode()
    finally:
        connection.close()


def test_only_an_administrator_reads_the_table_of_a_series(tmp_path) -> None:
    issuer = _Issuer()
    (port,) = _free_ports(1)
    env = {
        "MEDULLA_ICEBERG_ADDR": f"127.0.0.1:{port}",
        "MEDULLA_ICEBERG_JWT_ISSUER": ISSUER,
        "MEDULLA_ICEBERG_JWT_AUDIENCE": AUDIENCE,
        "MEDULLA_ICEBERG_JWKS_URL": issuer.url,
        "MEDULLA_LAKE_MATERIALIZE_INTERVAL_SECS": "1",
    }
    process, socket_path, log_path = _start_engine(tmp_path, "series-tables", env)
    try:
        wait_for_server(process, socket_path, name="series-tables", log_path=log_path)
        _write_a_series(socket_path)
        deadline = time.monotonic() + 60
        while DRAINED not in log_path.read_text(errors="replace"):
            assert time.monotonic() < deadline, "the sweep made no table"
            time.sleep(0.2)
        reader = issuer.token(AUDIENCE, sub="usr:reader", roles=[], scope="kg:read")
        status, namespaces = _get(port, "/v1/namespaces", reader)
        assert (status, '"engine"' in namespaces) == (200, False), namespaces
        status, tables = _get(port, "/v1/namespaces/engine/tables", reader)
        assert "pulse" not in tables and status in (200, 404), tables
        admin = issuer.token(AUDIENCE, sub="usr:admin", roles=[], scope="kg:admin")
        status, tables = _get(port, "/v1/namespaces/engine/tables", admin)
        assert (status, "pulse" in tables) == (200, True), tables
        foreign = issuer.token(AUDIENCE, scope="kg:admin", tenant_id="tenant:other")
        only_role = issuer.token(AUDIENCE, roles=["kg:admin"], scope="kg:read")
        for token in (None, foreign):
            assert _get(port, "/v1/namespaces", token)[0] == 403
        assert "engine" not in _get(port, "/v1/namespaces", only_role)[1]
    finally:
        stop_server(process, name="series-tables", log_path=log_path)
        issuer.server.shutdown()
        issuer.server.server_close()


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
