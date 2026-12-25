"""The files with copies of rows end with the engine, however it ends
(MEDULLA-DURABLE-KERNEL-R959).

A SQL read builds a projection of the rows its caller may see. The test ends the engine
with SIGKILL while such reads run, and then looks for what is left on the disk.
"""

from __future__ import annotations

import os
import subprocess
import threading
from collections.abc import Iterator
from contextlib import contextmanager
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

from medulla.client import SyncMedullaClient

SECRET = "test-medulla-secret"  # sanitizer:ignore - test-only value
NAMES = ("medulla_root_sql_", "medulla-plan-spill-", "medulla-query-sql-spill-")


def _client(socket_path: str, context: Any) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=socket_path, auth_secret=SECRET, verified_context=context
    )


@contextmanager
def _engine(
    tmp_path: Path, persist: Path, temporary: Path
) -> Iterator[tuple[subprocess.Popen[bytes], str]]:
    binary = find_server_binary()
    assert binary is not None, "no built medulla-server was found"
    env = strict_server_env(
        str(tmp_path / "security"), auth_secret=SECRET, persist_dir=str(persist)
    )
    env.setdefault("MEDULLA_ENCRYPTION_KEY", "test-medulla-encryption-key")
    env["TMPDIR"] = str(temporary)
    socket_path = str(tmp_path / "engine.sock")
    process = subprocess.Popen(
        [binary, "--socket-path", socket_path],
        env={**os.environ, **env},
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    try:
        wait_for_server(process, socket_path, name="ephemeral files engine")
        yield process, socket_path
    finally:
        stop_server(process, name="ephemeral files engine")


def _copies(*directories: Path) -> list[str]:
    return [
        str(path)
        for directory in directories
        for path in directory.rglob("*")
        if path.is_file()
        and (path.name.startswith(NAMES) or "medulla-ephemeral-" in path.name)
    ]


def _open_without_a_name(process: subprocess.Popen[bytes]) -> list[str]:
    links = []
    for descriptor in Path(f"/proc/{process.pid}/fd").iterdir():
        try:
            links.append(os.readlink(descriptor))
        except FileNotFoundError:
            continue
    return [link for link in links if "/.ephemeral/" in link and "(deleted)" in link]


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R959")
def test_a_killed_engine_leaves_no_copy_of_rows(tmp_path: Path) -> None:
    persist, temporary = tmp_path / "persist", tmp_path / "temporary"
    persist.mkdir()
    temporary.mkdir()
    with _engine(tmp_path, persist, temporary) as (process, socket_path):
        bootstrap = _client(socket_path, bootstrap_context())
        bootstrap.consensus.bootstrap_system_identity(
            agent_id=TEST_AGENT_ID,
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
        client = _client(socket_path, request_context())
        client.query.sql("CREATE TABLE people (id INTEGER, name TEXT)")
        client.query.sql("INSERT INTO people VALUES (1, 'a person')")
        read = client.query.sql("SELECT name FROM people")
        assert "a person" in str(read), read
        assert _open_without_a_name(process), "the read made no projection file"
        assert (persist / ".ephemeral").stat().st_mode & 0o777 == 0o700

        def reads() -> None:
            reader = _client(socket_path, request_context())
            try:
                while True:
                    reader.query.sql("SELECT count(*) FROM people")
            except (OSError, EOFError, RuntimeError):
                return

        readers = [threading.Thread(target=reads) for _ in range(4)]
        for reader in readers:
            reader.start()
        for number in range(20):
            client.query.sql(f"INSERT INTO people VALUES ({number}, 'another')")
        process.kill()
        process.wait(timeout=30)
        for reader in readers:
            reader.join(timeout=30)
            assert not reader.is_alive()
    assert _copies(persist, temporary) == []

    # Files of an earlier release, and one of a kill before it lost its name. No process
    # has the id in the first name; the id in the second one is alive on every host.
    ended = temporary / "medulla_root_sql_tables_4294967295_1_0.redb"
    alive = temporary / "medulla_root_sql_tables_1_1_0.redb"
    named = persist / ".ephemeral" / "medulla-ephemeral-1-0.redb"
    for path in (ended, alive, named):
        path.write_bytes(b"rows")
    with _engine(tmp_path, persist, temporary) as (_, socket_path):
        client = _client(socket_path, request_context())
        assert "a person" in str(client.query.sql("SELECT name FROM people"))
        assert _copies(persist, temporary) == [str(alive)]
