"""MEDULLA-IDENTITY-R610.5: a read is audited or refused, and nobody waits for others.

A caller whose names do not fit into an audit line is named by digests. A store file
that does not take its audit lines stops the audited reads whose lines go there, and no
others, until it takes them again.
"""

from __future__ import annotations

import contextlib
import hashlib
import os
import subprocess
import time
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import Any

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    find_server_binary,
    stop_server,
    strict_server_env,
    tenant_request_context,
    wait_for_server,
)

from medulla.client import EngineResponseError, SyncMedullaClient

pytestmark = [pytest.mark.no_engine, pytest.mark.spec("MEDULLA-IDENTITY-R610.5")]

SECRET = "test-medulla-secret"  # sanitizer:ignore - test-only value
STORE_FILES = 8
GRAPHS = ["notes", *(f"notes-{number}" for number in range(2 * STORE_FILES))]
READ = "MATCH (:KnowledgeUnit)"


def _key(name: str) -> str:
    """The durable key of a logical name."""
    return "".join(
        chr(byte) if chr(byte).isalnum() or byte in b"-_." else f"~{byte:02x}"
        for byte in name.encode()
    )


def _store_file(graph: str) -> int:
    """The index of the store file with the audit chain of the reads of a graph."""
    value = 0xCBF29CE484222325
    for byte in _key(f"read-audit:{TEST_TENANT}/{graph}").encode():
        value = ((value ^ byte) * 0x100000001B3) % 2**64
    return value % STORE_FILES


class _Engine:
    def __init__(self, socket_path: str, tenant: str) -> None:
        self.socket_path, self.tenant = socket_path, tenant

    @contextlib.contextmanager
    def client(
        self, graph: str = "__commons__", **claims: Any
    ) -> Iterator[SyncMedullaClient]:
        client = SyncMedullaClient.connect(
            socket_path=self.socket_path,
            auth_secret=SECRET,
            verified_context=tenant_request_context(self.tenant, **claims),
            graph_name=graph,
        )
        with contextlib.closing(client):
            yield client


@contextlib.contextmanager
def _engine(
    folder: Path, persist: Path, *, first: bool = True, tenant: str = TEST_TENANT
) -> Iterator[_Engine]:
    binary = find_server_binary()
    assert binary is not None, "no built medulla-server was found"
    persist.mkdir(exist_ok=True)
    env = strict_server_env(
        str(folder / "security"), auth_secret=SECRET, persist_dir=str(persist)
    )
    env.setdefault("MEDULLA_ENCRYPTION_KEY", "test-medulla-encryption-key")
    env["MEDULLA_REDB_SHARDS"] = str(STORE_FILES)
    env["MEDULLA_TENANT"] = tenant
    socket_path = str(folder / "engine.sock")
    process = subprocess.Popen(
        [binary, "--socket-path", socket_path],
        env={**os.environ, **env},
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    try:
        wait_for_server(process, socket_path, name="audit engine")
        engine = _Engine(socket_path, tenant)
        if first:
            with engine.client(roles=[], scopes=["security:bootstrap"]) as bootstrap:
                bootstrap.consensus.bootstrap_system_identity(
                    agent_id=TEST_AGENT_ID,
                    signer_id=TEST_AGENT_ID,
                    signer_key=TEST_SIGNER_KEY,
                )
            with engine.client() as system:
                for graph in GRAPHS:
                    system.tenants.create(graph, graph_type="Global")
        yield engine
    finally:
        stop_server(process, name="audit engine")


def _until(holds: Callable[[], bool], what: str) -> None:
    deadline = time.monotonic() + 45
    while not holds():
        assert time.monotonic() < deadline, what
        time.sleep(0.1)


def _lines(client: SyncMedullaClient) -> list[dict[str, str]]:
    """The audit lines of the reads of the graph, in their order."""
    records = client.admin.audit_list(chain="read")["records"]
    lines = [
        dict(part.split("=", 1) for part in record["event_line"].split("|")[2:])
        for record in records
    ]
    return [line for line in lines if line["op"].startswith("SegmentReadAudit")]


def test_a_caller_whose_names_fit_no_audit_line_is_audited_by_digest(
    tmp_path: Path,
) -> None:
    odd = "jo.müller|ops@example.org"
    tenant = "Müller & Co"
    with (
        _engine(tmp_path, tmp_path / "persist", tenant=tenant) as engine,
        engine.client("notes", principal=odd) as reader,
        engine.client("notes", principal="usr:b") as other,
    ):
        reader.query.uql(READ)
        other.query.uql(READ)
        _until(lambda: len(_lines(other)) >= 4, "a read has no line")
        lines = _lines(other)
        digest = hashlib.sha256(odd.encode()).hexdigest()
        names = [f"principal:sha256:{digest}"] * 2 + ["usr:b"] * 2
        assert [line["principal"] for line in lines] == names
        assert [line["status"] for line in lines] == ["reserved", "ok"] * 2
        assert all(line["tenant"].startswith("carrier-tenant:") for line in lines)
        warmups = other.health()["readiness"].get("warmups", [])
        assert "audit_chain" not in [entry["name"] for entry in warmups]


def test_a_store_file_that_takes_no_line_stops_only_the_reads_that_go_there(
    tmp_path: Path,
) -> None:
    persist = tmp_path / "persist"
    with _engine(tmp_path, persist):
        pass
    with _engine(tmp_path, persist, first=False) as engine:
        # A store file that has taken no write since its start still has the marker of
        # its clean stop. The first write removes it, and fails while it can not.
        marker = {
            index: persist / f"graph-{index}.redb.clean" for index in range(STORE_FILES)
        }
        waiting = next(g for g in GRAPHS if marker[_store_file(g)].is_file())
        blocked = _store_file(waiting)
        going_on = next(g for g in GRAPHS if _store_file(g) != blocked)
        marker[blocked].unlink()
        (marker[blocked] / "held").mkdir(parents=True)

        with (
            engine.client(waiting, principal="usr:a") as reader,
            engine.client(going_on, principal="usr:b") as other,
        ):

            def refused() -> bool:
                try:
                    reader.query.uql(READ)
                except EngineResponseError as error:
                    assert "AUDIT_UNAVAILABLE" in str(error), str(error)
                    return True
                return False

            def entry() -> dict[str, object]:
                warmups = other.health()["readiness"].get("warmups", [])
                return {e["name"]: e for e in warmups}.get("audit_chain", {})

            _until(refused, "the read is not refused")
            assert refused(), "the refusal holds while the store file takes no line"
            other.query.uql(READ)
            _until(lambda: len(_lines(other)) == 2, "the other reader has no line")
            assert entry()["state"] == "failed", entry()
            assert f"store file {blocked} " in str(entry()["reason"]), entry()

            (marker[blocked] / "held").rmdir()
            marker[blocked].rmdir()
            _until(lambda: not refused(), "the read is still refused")
            _until(lambda: entry()["state"] == "ready", "the refusal is still listed")
            _until(lambda: len(_lines(reader)) >= 3, "the queue is not written")
            lines = _lines(reader)
            # The first line is the one that waited. A read is reserved, then closed.
            assert lines[0]["status"] == "reserved", lines
            assert lines[-1]["status"] == "ok", lines
            for before, line in zip(lines, lines[1:], strict=False):
                if line["status"] != "reserved":
                    assert before["request_id"] == line["request_id"], lines
                    assert before["status"] == "reserved", lines
