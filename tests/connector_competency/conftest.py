"""Fixtures of the served connector-competency journeys.

``pg_source`` is a disposable PostgreSQL container the served engine reads as an
external SQL source (MEDULLA-CQ-CONN-R067.5). The engine's outbound allow-list is
read from the environment of the server process, which the session fixture starts
from this process's environment, so the loopback endpoint is named here, at
collection time, and appended to whatever the list already holds.
"""

from __future__ import annotations

import os
import shutil
import socket
import subprocess
import time
import uuid
from collections.abc import Iterator
from dataclasses import dataclass

import pytest


def _free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return int(probe.getsockname()[1])


PG_PORT = _free_port()
PG_PASSWORD = "competency-test"
os.environ["MEDULLA_FEDERATION_ALLOW"] = ",".join(
    part
    for part in (
        os.environ.get("MEDULLA_FEDERATION_ALLOW", ""),
        f"127.0.0.1:{PG_PORT}",
    )
    if part
)


@dataclass(frozen=True)
class PgSource:
    """A running PostgreSQL container and the ways a test reaches it."""

    container: str
    dsn: str

    def execute(self, sql: str) -> str:
        """Run one statement as the superuser and return its output."""
        done = subprocess.run(
            [
                "docker",
                "exec",
                self.container,
                "psql",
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
        )
        return done.stdout.strip()


@pytest.fixture(scope="session")
def pg_source() -> Iterator[PgSource]:
    name = f"medulla-cc-pg-{uuid.uuid4().hex[:8]}"
    # The source is a real PostgreSQL container: a host with no reachable
    # container runtime cannot host it, so the test reports a skip with the
    # reason instead of an error (the tests/federation/conftest.py guard of
    # 7b38a09a10). Hosts that have docker (hosted CI) run it unchanged.
    if shutil.which("docker") is None:
        pytest.skip("docker is not installed: no PostgreSQL source container")
    info = subprocess.run(["docker", "info"], capture_output=True)
    if info.returncode != 0:
        pytest.skip("the docker daemon is unreachable: no PostgreSQL source container")
    started = subprocess.run(
        [
            "docker",
            "run",
            "-d",
            "--rm",
            "--name",
            name,
            "-e",
            f"POSTGRES_PASSWORD={PG_PASSWORD}",
            "-p",
            f"127.0.0.1:{PG_PORT}:5432",
            "postgres:16-alpine",
        ],
        capture_output=True,
    )
    if started.returncode != 0:
        pytest.skip(
            "the PostgreSQL source container did not start: "
            + started.stderr.decode(errors="replace").strip()[-300:]
        )
    try:
        deadline = time.monotonic() + 60
        while True:
            probe = subprocess.run(
                # Over TCP: the image's first-boot init server listens on the socket
                # only, then restarts, so a socket probe can pass too early.
                ["docker", "exec", name, "psql", "-h", "127.0.0.1"]
                + ["-U", "postgres", "-c", "SELECT 1"],
                capture_output=True,
            )
            if probe.returncode == 0:
                break
            if time.monotonic() > deadline:
                raise RuntimeError("the PostgreSQL container did not become ready")
            time.sleep(0.5)
        yield PgSource(
            container=name,
            dsn=f"postgres://postgres:{PG_PASSWORD}@127.0.0.1:{PG_PORT}/postgres",  # sanitizer:ignore - test placeholder DSN  # noqa: E501
        )
    finally:
        subprocess.run(["docker", "rm", "-f", name], capture_output=True)
