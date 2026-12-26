"""An engine whose storage takes no more bytes goes on, and says so
(MEDULLA-DURABLE-KERNEL-R884.1, MEDULLA-OBSERVE-R007.6).

A limit on the size of files stands in for a full disk: every write to a store of the
running engine fails, as on a full file system, and the test needs no root.
"""

from __future__ import annotations

import asyncio
import json
import os
import resource
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
from typing import Any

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

from medulla.client import EngineResponseError, MedullaClient, SyncMedullaClient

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
    """The engine the suite was given; a test builds none."""
    binary = find_server_binary()
    assert binary is not None, "no built medulla-server was found"
    return binary


@dataclass
class _Engine:
    """A running engine whose disk a test can fill."""

    process: subprocess.Popen[bytes]
    client: SyncMedullaClient
    socket_path: str
    address: str

    def fill_the_disk(self) -> None:
        _, hard = resource.getrlimit(resource.RLIMIT_FSIZE)
        resource.prlimit(self.process.pid, resource.RLIMIT_FSIZE, (1, hard))

    def make_room(self) -> None:
        _, hard = resource.getrlimit(resource.RLIMIT_FSIZE)
        resource.prlimit(self.process.pid, resource.RLIMIT_FSIZE, (hard, hard))

    def readyz(self) -> tuple[int, str]:
        return _probe(self.address, "/readyz")


@contextmanager
def _engine(tmp_path: Path) -> Iterator[_Engine]:
    """A ready engine on the store under `tmp_path`; a second one opens it again."""
    with socket.create_server(("127.0.0.1", 0)) as free:
        address = f"127.0.0.1:{free.getsockname()[1]}"
    persist = tmp_path / "persist"
    first = not persist.exists()
    persist.mkdir(exist_ok=True)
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
        if first:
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
        engine = _Engine(process, client, socket_path, address)
        deadline = time.monotonic() + 60
        while engine.readyz()[0] != 200:
            assert time.monotonic() < deadline, engine.readyz()
            time.sleep(0.1)
        yield engine
    finally:
        for client in clients:
            client.close()
        stop_server(process, name="full-disk engine")


def _grows_the_file(engine: _Engine, _: pytest.MonkeyPatch) -> str:
    """The write asks for more room than the file has, in a step before the commit."""
    engine.fill_the_disk()
    with pytest.raises(EngineResponseError) as refused:
        engine.client.nodes.add("lost", {"text": "x" * (24 << 20)})
    assert "not known" not in str(refused.value), "nothing of it was committed"
    return str(refused.value)


def _fits_the_file(engine: _Engine, _: pytest.MonkeyPatch) -> str:
    """The write fits the room of a deleted row, so the commit meets the fault."""
    if engine.readyz()[0] == 200:
        engine.client.nodes.add("room", {"text": "x" * (4 << 20)})
        engine.client.nodes.remove("room")
        engine.client.nodes.add("small", {"text": "x"})
    engine.fill_the_disk()
    with pytest.raises(EngineResponseError) as refused:
        engine.client.nodes.add("lost", {"text": "x"})
    return str(refused.value)


def _imports_a_pack(engine: _Engine, monkeypatch: pytest.MonkeyPatch) -> str:
    """The pack is bound and uploaded; then the disk is full, then it is imported."""
    folder = str(Path(__file__).resolve().parent / "typed_packs")
    if folder not in sys.path:
        sys.path.insert(0, folder)
    import ontology_pack_support as packs

    key = packs.connector_pack_import_key

    def fill_first(*args: Any) -> str:
        engine.fill_the_disk()
        return key(*args)

    monkeypatch.setattr(packs, "connector_pack_import_key", fill_first)

    async def run() -> dict[str, Any]:
        client = await MedullaClient.connect(
            socket_path=engine.socket_path,
            auth_secret=SECRET,
            verified_context=request_context(),
        )
        turtle = (
            "@prefix owl: <http://www.w3.org/2002/07/owl#> .\n"
            "@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n"
            "<https://example.test/full-disk#Lost> a owl:Class ;\n    rdfs:subClassOf "
            "<https://knuckles-team.github.io/ontology/core#Person> .\n"
        )
        entry = packs.ontology_entry("full-disk", "lost", turtle)
        try:
            return await packs.import_entries(
                client, "full-disk", [entry], refusal=True
            )
        finally:
            await client.close()

    try:
        return str(asyncio.run(run())["error"])
    except EngineResponseError as refused:
        # A store that is latched already refuses the upload before the import.
        return str(refused)


def _appends_an_audit_line(engine: _Engine, _: pytest.MonkeyPatch) -> str:
    engine.fill_the_disk()
    with pytest.raises(EngineResponseError) as refused:
        engine.client.admin.audit_append(
            op="full.disk",
            surface="http",
            params_sha256="ab" * 32,
            status="reserved",
            request_id="full-disk",
            audit_class="event",
        )
    return str(refused.value)


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R884.1", "MEDULLA-OBSERVE-R007.6")
@pytest.mark.parametrize(
    "write",
    [_grows_the_file, _fits_the_file, _imports_a_pack, _appends_an_audit_line],
)
def test_a_full_disk_turns_the_engine_not_ready(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    write: Callable[[_Engine, pytest.MonkeyPatch], str],
) -> None:
    with _engine(tmp_path) as engine:
        # Every write the engine acknowledged up to the fault is there after the new start.
        acknowledged = ["before", *(f"before-{number}" for number in range(20))]
        for node_id in acknowledged:
            engine.client.nodes.add(node_id, {"text": "on the disk"})
        refused_with = write(engine, monkeypatch)
        # The first failed write already turns the engine not ready.
        failed = time.monotonic()
        status, body = engine.readyz()
        assert time.monotonic() - failed < 5
        assert CODE in refused_with, refused_with
        assert status == 503, body
        report = json.loads(body)
        assert report["ready"] is False
        faults = [b for b in report["blockers"] if b["reason_code"] == CODE]
        assert faults, report["blockers"]
        for fault in faults:
            assert fault["graph"].endswith(".redb") and "/" not in fault["graph"]
            assert fault["state"] == "degraded" and fault["since_unix_ms"] > 0
        assert str(tmp_path) not in body

        # A signed read needs the store of the nonces, which is on the same disk. The
        # caller hears of the disk, and not that it is not signed in.
        with pytest.raises(EngineResponseError) as unread:
            engine.client.nodes.has("before")
        assert CODE in str(unread.value), unread.value

        # Liveness stays, so that no supervisor restarts the engine in a loop.
        assert _probe(engine.address, "/healthz") == (200, "ok")
        assert engine.process.poll() is None

        # Room on the disk does not end the state: only a new start does.
        engine.make_room()
        assert engine.readyz()[0] == 503
        monkeypatch.setattr(_Engine, "fill_the_disk", _Engine.make_room)
        assert CODE in write(engine, monkeypatch)
        assert engine.readyz()[0] == 503

    with _engine(tmp_path) as engine:
        for node_id in acknowledged:
            stored = engine.client.nodes.properties(node_id)
            assert stored is not None and stored["text"] == "on the disk", node_id
        if write is _grows_the_file:
            assert not engine.client.nodes.has("lost"), "a refused write left something"
        engine.client.nodes.add("after", {"text": "x"})
        assert engine.client.nodes.has("after")
