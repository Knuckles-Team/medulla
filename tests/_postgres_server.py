"""A disposable PostgreSQL server with no container runtime.

The served federation journeys read a real PostgreSQL server as an external SQL
source (MEDULLA-UNIFIED-DATA-PLANE-R038.3.6, MEDULLA-CQ-CONN-R067.5,
MEDULLA-ENGINE-PARITY-R019.3). The build hosts are cluster nodes with no container
runtime, so the server comes from the ``pixeltable-pgserver`` wheel (the ``test``
extra): a relocatable PostgreSQL 16 install the fixture initialises and runs under its
own temporary directory, bound to loopback only.

The engine's outbound allow-list is read from the environment of the server process,
which the session fixture starts from this process's environment, so the loopback
endpoint is named at import time (``PG_PORT``) and appended to whatever the list
already holds.
"""

from __future__ import annotations

import importlib.util
import os
import shutil
import socket
import subprocess
import tempfile
import time
from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path

PG_PASSWORD = "medulla-pg-source"
READY_SECONDS = 60


def _free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return int(probe.getsockname()[1])


PG_PORT = _free_port()


def allow_in_federation_environment(port: int) -> None:
    """Name ``127.0.0.1:<port>`` in the engine's outbound allow-list (idempotent)."""
    entry = f"127.0.0.1:{port}"
    parts = [p for p in os.environ.get("MEDULLA_FEDERATION_ALLOW", "").split(",") if p]
    if entry not in parts:
        parts.append(entry)
    os.environ["MEDULLA_FEDERATION_ALLOW"] = ",".join(parts)


allow_in_federation_environment(PG_PORT)


def _install_bin() -> Path:
    spec = importlib.util.find_spec("pixeltable_pgserver")
    assert spec is not None and spec.origin is not None, (
        "pixeltable-pgserver is not installed: the PostgreSQL source fixture needs the "
        "`test` extra (uv pip install -e '.[test]')"
    )
    bin_dir = Path(spec.origin).parent / "pginstall" / "bin"
    assert (bin_dir / "postgres").is_file(), f"no PostgreSQL install under {bin_dir}"
    return bin_dir


@dataclass(frozen=True)
class PostgresServer:
    """A running PostgreSQL server and the ways a test reaches it."""

    dsn: str
    port: int
    _psql: Path

    def execute(self, sql: str) -> str:
        """Run one statement as the superuser and return its output."""
        done = subprocess.run(
            [
                str(self._psql),
                "-h",
                "127.0.0.1",
                "-p",
                str(self.port),
                "-U",
                "postgres",
                "-v",
                "ON_ERROR_STOP=1",
                "-tA",
                "-c",
                sql,
            ],
            check=True,
            capture_output=True,
            text=True,
            env={**os.environ, "PGPASSWORD": PG_PASSWORD},
        )
        return done.stdout.strip()


@contextmanager
def provisioned_postgres(port: int = PG_PORT) -> Iterator[PostgresServer]:
    """Initialise and run one PostgreSQL server on loopback ``port``, then remove it."""
    bins = _install_bin()
    for name in ("postgres", "initdb", "psql"):
        executable = bins / name
        if not os.access(executable, os.X_OK):
            executable.chmod(executable.stat().st_mode | 0o111)
    root = Path(tempfile.mkdtemp(prefix="medulla-pg-"))
    data = root / "data"
    pwfile = root / "pw"
    pwfile.write_text(PG_PASSWORD)
    subprocess.run(
        [
            str(bins / "initdb"),
            "-D",
            str(data),
            "-U",
            "postgres",
            "-A",
            "scram-sha-256",
            f"--pwfile={pwfile}",
            "-E",
            "UTF8",
            "--no-sync",
        ],
        check=True,
        capture_output=True,
    )
    log = root / "postgres.log"
    with log.open("wb") as sink:
        server = subprocess.Popen(
            [
                str(bins / "postgres"),
                "-D",
                str(data),
                "-p",
                str(port),
                "-c",
                "listen_addresses=127.0.0.1",
                "-c",
                f"unix_socket_directories={root}",
                "-c",
                "fsync=off",
                "-c",
                "shared_buffers=32MB",
            ],
            stdout=sink,
            stderr=subprocess.STDOUT,
        )
    try:
        handle = PostgresServer(
            dsn=f"postgres://postgres:{PG_PASSWORD}@127.0.0.1:{port}/postgres",
            port=port,
            _psql=bins / "psql",
        )
        deadline = time.monotonic() + READY_SECONDS
        while True:
            try:
                handle.execute("SELECT 1")
                break
            except subprocess.CalledProcessError:
                if server.poll() is not None:
                    raise RuntimeError(
                        "the PostgreSQL server exited during start: "
                        + log.read_text(errors="replace")[-600:]
                    ) from None
                if time.monotonic() > deadline:
                    raise RuntimeError(
                        "the PostgreSQL server did not become ready: "
                        + log.read_text(errors="replace")[-600:]
                    ) from None
                time.sleep(0.25)
        yield handle
    finally:
        server.terminate()
        try:
            server.wait(timeout=30)
        except subprocess.TimeoutExpired:
            server.kill()
            server.wait()
        shutil.rmtree(root, ignore_errors=True)
