"""An engine whose storage takes no more bytes goes on, and says so
(MEDULLA-DURABLE-KERNEL-R884.1, MEDULLA-OBSERVE-R007.6).

A limit on the size of files stands in for a full disk: every write to a store of the
running engine fails, as on a full file system, and the test needs no root.
"""

from __future__ import annotations

import json
import os
import resource
import socket
import subprocess
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    _prebuilt_test_binary,
    bootstrap_context,
    request_context,
    stop_server,
    strict_server_env,
    wait_for_server,
)

from medulla.client import EngineResponseError, SyncMedullaClient

CODE = "STORAGE_FAULT_LATCHED"
SECRET = "test-medulla-secret"  # sanitizer:ignore - test-only value


def _probe(address: str, path: str) -> tuple[int, str]:
    try:
        with urllib.request.urlopen(f"http://{address}{path}", timeout=10) as answer:
            return answer.status, answer.read().decode()
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode()
    except OSError as error:
        return 0, str(error)


def _binary() -> str:
    prebuilt = _prebuilt_test_binary()
    if prebuilt is not None:
        return prebuilt
    root = Path(__file__).resolve().parents[1]
    subprocess.run(["cargo", "build", "--features", "full"], cwd=root, check=True)
    target = os.environ.get("CARGO_TARGET_DIR", "target")
    return str(root / target / "debug" / "medulla-server")


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R884.1", "MEDULLA-OBSERVE-R007.6")
def test_a_full_disk_turns_the_engine_not_ready(tmp_path: Path) -> None:
    with socket.create_server(("127.0.0.1", 0)) as free:
        address = f"127.0.0.1:{free.getsockname()[1]}"
    persist = tmp_path / "persist"
    persist.mkdir()
    env = strict_server_env(
        str(tmp_path / "security"), auth_secret=SECRET, persist_dir=str(persist)
    )
    env.setdefault("MEDULLA_ENCRYPTION_KEY", "test-medulla-encryption-key")
    env["MEDULLA_OBS_ADDR"] = address
    socket_path = str(tmp_path / "engine.sock")
    # Python ignores SIGXFSZ. The engine inherits that, so a write over the limit fails
    # with an error in place of ending the process.
    process = subprocess.Popen(
        [_binary(), "--socket-path", socket_path],
        env={**os.environ, **env},
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        restore_signals=False,
    )
    clients: list[Any] = []
    try:
        wait_for_server(process, socket_path, name="full-disk engine")
        bootstrap = SyncMedullaClient.connect(
            socket_path=socket_path,
            auth_secret=SECRET,
            verified_context=bootstrap_context(),
        )
        clients.append(bootstrap)
        bootstrap.consensus.bootstrap_system_identity(
            agent_id=TEST_AGENT_ID,
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
        client = SyncMedullaClient.connect(
            socket_path=socket_path,
            auth_secret=SECRET,
            verified_context=request_context(),
        )
        clients.append(client)
        client.nodes.add("before", {"text": "on the disk"})
        deadline = time.monotonic() + 60
        while _probe(address, "/readyz")[0] != 200:
            assert time.monotonic() < deadline, _probe(address, "/readyz")
            time.sleep(0.1)

        _, hard = resource.getrlimit(resource.RLIMIT_FSIZE)
        resource.prlimit(process.pid, resource.RLIMIT_FSIZE, (1, hard))
        failed = time.monotonic()
        for node in ("first", "second"):
            with pytest.raises(EngineResponseError) as refused:
                client.nodes.add(node, {"text": "x" * 4096})
            assert CODE in str(refused.value), str(refused.value)

        status, body = _probe(address, "/readyz")
        assert time.monotonic() - failed < 5
        assert status == 503, body
        report = json.loads(body)
        assert report["ready"] is False
        faults = [b for b in report["blockers"] if b["reason_code"] == CODE]
        assert faults, report["blockers"]
        for fault in faults:
            assert fault["graph"].endswith(".redb") and "/" not in fault["graph"]
            assert fault["state"] == "degraded" and fault["since_unix_ms"] > 0
        assert str(tmp_path) not in body

        # Liveness stays, so that no supervisor restarts the engine in a loop.
        assert _probe(address, "/healthz") == (200, "ok")
        assert process.poll() is None

        # Room on the disk does not end the state: only a new start does.
        resource.prlimit(process.pid, resource.RLIMIT_FSIZE, (hard, hard))
        with pytest.raises(EngineResponseError) as refused:
            client.nodes.add("third", {"text": "x"})
        assert CODE in str(refused.value), str(refused.value)
        assert _probe(address, "/readyz")[0] == 503
    finally:
        for client in clients:
            client.close()
        stop_server(process, name="full-disk engine")
