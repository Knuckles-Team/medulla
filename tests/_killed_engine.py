"""An engine that a test ends at an exact point of its store and starts again."""

from __future__ import annotations

import json
import os
import socket
import subprocess
import time
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from pathlib import Path
from typing import Any

import psycopg
import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    bootstrap_context,
    find_server_binary,
    request_context,
    stop_server,
    strict_server_env,
    wait_for_server,
)

from medulla.client import SyncMedullaClient

SECRET = "test-medulla-secret"  # sanitizer:ignore - test-only value


def fault(domain: str, phase: str, graph: str | None = None) -> dict[str, str]:
    """End the engine at `phase` of its first write to `domain`, of `graph` if given."""
    target: dict[str, object] = {"batch_kind": "operation", "ordinal": 1}
    if graph is not None:
        target["graph"] = graph
    fault = {
        "schema_version": 2,
        "nonce": "a" * 64,
        "target": target,
        "domain": domain,
        "phase": phase,
    }
    return {
        "MEDULLA_CERTIFICATION_FAULT": json.dumps(fault),
        "MEDULLA_EXACT_CERTIFICATION": "1",
    }


def _fields(text: str, between: str) -> dict[str, Any]:
    """The `name=value` parts of an audit line."""
    return dict(part.split("=", 1) for part in text.split(between) if "=" in part)


class Engine:
    """One store, served by one process after the other."""

    def __init__(self, root: Path) -> None:
        self.root = root
        self.log = root / "engine.log"
        self.path = str(root / "engine.sock")
        self.process: subprocess.Popen[bytes]

    @contextmanager
    def serve(
        self, more: dict[str, str] | None = None
    ) -> Iterator[Callable[..., SyncMedullaClient]]:
        persist = self.root / "persist"
        first = not persist.exists()
        persist.mkdir(exist_ok=True)
        env = strict_server_env(
            str(self.root / "security"), auth_secret=SECRET, persist_dir=str(persist)
        )
        with socket.create_server(("127.0.0.1", 0)) as free:
            self.pg_port = free.getsockname()[1]
        env |= {
            "MEDULLA_ENCRYPTION_KEY": "cross-store-test-encryption-key",
            "MEDULLA_PGWIRE_ADDR": f"127.0.0.1:{self.pg_port}",
            **(more or {}),
        }
        binary = find_server_binary()
        assert binary is not None, "no built medulla-server was found"
        clients: list[SyncMedullaClient] = []

        def connect(
            context: dict[str, Any] | None = None, graph: str = "__commons__"
        ) -> SyncMedullaClient:
            clients.append(
                SyncMedullaClient.connect(
                    socket_path=self.path,
                    auth_secret=SECRET,
                    verified_context=context or request_context(),
                    graph_name=graph,
                )
            )
            return clients[-1]

        with self.log.open("ab") as log:
            self.process = subprocess.Popen(
                [binary, "--socket-path", self.path],
                env={**os.environ, **env},
                stdout=log,
                stderr=log,
            )
        try:
            wait_for_server(
                self.process, self.path, name="cross-store engine", log_path=self.log
            )
            if first:
                connect(bootstrap_context()).consensus.bootstrap_system_identity(
                    agent_id=TEST_AGENT_ID,
                    signer_id=TEST_AGENT_ID,
                    signer_key=TEST_SIGNER_KEY,
                )
            yield connect
        finally:
            for client in clients:
                client.close()
            stop_server(self.process, name="cross-store engine")

    def ends_at_its_start(self, more: dict[str, str]) -> None:
        """The armed engine ends before it answers anybody."""
        with pytest.raises(pytest.fail.Exception), self.serve(more):
            pass
        assert "MEDULLA_CERTIFICATION_FAULT " in self.log.read_text()

    def ends_in(self, act: Callable[[], object]) -> None:
        """`act` gets no answer: the armed engine ends in the middle of it."""
        try:
            answer = act()
        except (OSError, RuntimeError, psycopg.Error):
            answer = None
        assert answer is None, self.log.read_text()[-3000:]
        deadline = time.monotonic() + 30
        while self.process.poll() is None:
            assert time.monotonic() < deadline, self.log.read_text()[-3000:]
            time.sleep(0.05)

    def audited(self, client: SyncMedullaClient, op: str) -> list[dict[str, Any]]:
        """What the engine did with open commits, as an administrator lists it."""
        page = client.admin.audit_list(chain="read", op=op)
        # Each step has the line that reserved it and the line that says how it ended.
        lines = [_fields(record["event_line"], "|") for record in page["records"]]
        for line in lines:
            line["evidence"] = _fields(line["evidence"], ";")
        return [line for line in lines if line["status"] != "reserved"]

    def finished(self, client: SyncMedullaClient) -> list[dict[str, Any]]:
        return self.audited(client, "receipt.finish")
