"""A copied bundle restores and serves (MEDULLA-DURABLE-KERNEL-R862.3).

The hot-path proof of the recovery rows. A served engine writes two graphs and takes
a backup bundle through the served `Backup` method. The test copies the bundle with
`cp -a`, restores the copy into a new data directory with `medulla-server restore`,
and starts an engine on it: the engine lists both graphs and reads their nodes
(MEDULLA-DURABLE-KERNEL-R862.1). A second case copies the engine's data directory
with `cp -a`, runs `store-upgrade rebind --confirm` on the copy
(MEDULLA-DURABLE-KERNEL-R862.2) and starts an engine on the copy.

A store binds to the device and inode of its files, so every store here is written
in place by this build; nothing is committed as a fixture.
"""

from __future__ import annotations

import json
import os
import socket
import subprocess
from pathlib import Path

import msgpack
import pytest
from conftest import find_server_binary, server_timeout
from test_upgrade_store_listing import (
    AGENT,
    SIGNER_KEY,
    _connect,
    _context,
    _Store,
)

from medulla.generated.cluster import (
    decode_list_graphs,
    send_create_graph,
    send_list_graphs,
)
from medulla.generated.graph import send_add_node, send_get_nodes

pytestmark = [
    pytest.mark.no_engine,  # Each case owns its engines on its own stores.
]

GRAPHS = {
    "copy-restore-a": ["a-1", "a-2"],
    "copy-restore-b": ["b-1"],
}
BUNDLE = "copy-restore-bundle"
BACKUP_ROOT_ENV = "MEDULLA_BACKUP_ROOT"


def _binary() -> str:
    binary = find_server_binary()
    if binary is None:
        pytest.skip("build the full-featured engine binary before this served test")
    return binary


def writer_env() -> dict[str, str]:
    """The environment of an offline command: the key posture of the writer.

    The engines these tests start run on `_env`, which drops every inherited
    `MEDULLA_*` and `GRAPH_SERVICE_*` variable, so the bundles they take carry
    no encryption key reference. The session engine fixture exports its own
    server environment (including `MEDULLA_ENCRYPTION_KEY`) into the process
    that runs the tests: a restore that inherited it would hold a key the
    bundle never had, and the engine refuses that as an ambiguous restore
    ("restore bundle has no encryption key reference but the current
    deployment supplied an encryption key"). The restore therefore runs with
    the same key posture as the engine that took the bundle."""

    return {
        key: value
        for key, value in os.environ.items()
        if not key.startswith(("GRAPH_SERVICE_", "MEDULLA_"))
    }


def _run(*argv: str, env: dict[str, str] | None = None) -> subprocess.CompletedProcess:
    completed = subprocess.run(
        list(argv),
        capture_output=True,
        text=True,
        timeout=server_timeout(),
        env=env,
    )
    assert completed.returncode == 0, completed.stdout + completed.stderr
    return completed


def _private_dir(path: Path) -> Path:
    path.mkdir()
    path.chmod(0o700)
    return path


async def _write_graphs(socket_path: str) -> None:
    """Bootstrap the System identity, then write both graphs and their nodes."""

    client = await _connect(
        socket_path, _context(roles=[], scopes=["security:bootstrap"])
    )
    try:
        await client.consensus.bootstrap_system_identity(
            agent_id=AGENT, signer_id=AGENT, signer_key=SIGNER_KEY
        )
    finally:
        await client.close()
    client = await _connect(socket_path, _context())
    try:
        for graph, nodes in GRAPHS.items():
            await send_create_graph(
                client,
                {"graph_name": graph, "graph_type": "Global"},
                graph,
                idempotency_key=f"copy-restore:create-graph:{graph}",
            )
            for node in nodes:
                await send_add_node(
                    client,
                    {
                        "node_id": node,
                        "properties_msgpack": msgpack.packb(
                            {"graph": graph, "node": node}, use_bin_type=True
                        ),
                    },
                    graph,
                    idempotency_key=f"copy-restore:add-node:{graph}:{node}",
                )
    finally:
        await client.close()


async def _serves_both_graphs(socket_path: str) -> None:
    """The engine lists both graphs and reads every node written into each."""

    client = await _connect(socket_path, _context())
    try:
        listed = {
            listing.name
            for listing in decode_list_graphs(
                await send_list_graphs(client, {}, "__commons__")
            )
        }
        assert set(GRAPHS) <= listed, listed
        for graph, nodes in GRAPHS.items():
            read = {node_id for node_id, _ in await send_get_nodes(client, {}, graph)}
            assert set(nodes) <= read, (graph, read)
    finally:
        await client.close()


def _written_store(root: Path, binary: str, **extra: str) -> _Store:
    root.mkdir()
    store = _Store(root)
    store.run(binary, lambda: _write_graphs(store.socket), **extra)
    return store


def _store_on(root: Path, persist: Path, state: Path) -> _Store:
    """A `_Store` over an existing data directory and security state."""

    root.mkdir()
    store = _Store(root)
    store.persist.rmdir()
    store.persist = persist
    store.state = state
    return store


@pytest.mark.spec(
    "MEDULLA-DURABLE-KERNEL-R862",
    "MEDULLA-DURABLE-KERNEL-R862.1",
    "MEDULLA-DURABLE-KERNEL-R862.3",
)
def test_copied_bundle_restores_and_serves(tmp_path):
    binary = _binary()
    backup_root = _private_dir(tmp_path / "backups")
    store = _written_store(tmp_path / "source", binary)

    async def back_up() -> None:
        await _serves_both_graphs(store.socket)
        client = await _connect(store.socket, _context())
        try:
            receipt = await client.admin.backup(BUNDLE, label="copy-restore")
        finally:
            await client.close()
        # The answer names the stores on disk that the bundle leaves out.
        held = {path.name for path in store.persist.glob("*.redb")}
        assert set(receipt["excluded_stores"]) <= held, receipt
        assert receipt["stores"]["blob.redb"]["state"] == "contained", receipt
        assert not set(receipt["bundled_stores"]) & set(receipt["excluded_stores"])

    store.run(binary, back_up, **{BACKUP_ROOT_ENV: str(backup_root)})
    bundle = backup_root / BUNDLE
    assert (bundle / "MANIFEST.json").is_file()

    copied = tmp_path / "copied-bundle"
    _run("cp", "-a", str(bundle), str(copied))
    shards = json.loads((copied / "MANIFEST.json").read_text())["shard_count"]
    restored_dir = tmp_path / "restored-data"
    restored_dir.mkdir()
    _run(
        binary,
        "restore",
        "--bundle",
        str(copied),
        "--persist-dir",
        str(restored_dir),
        "--shards",
        str(shards),
        env=writer_env(),
    )

    restored = _store_on(tmp_path / "restored", restored_dir, store.state)
    restored.run(binary, lambda: _serves_both_graphs(restored.socket))


def _all_services() -> dict[str, str]:
    """Listeners for the services that keep stores of their own in subdirectories."""

    with socket.socket() as one, socket.socket() as other:
        one.bind(("127.0.0.1", 0))
        other.bind(("127.0.0.1", 0))
        return {
            "MEDULLA_OBS_ADDR": f"127.0.0.1:{one.getsockname()[1]}",
            "MEDULLA_S3_ADDR": f"127.0.0.1:{other.getsockname()[1]}",
            "MEDULLA_S3_ACCESS_KEY": "copy-restore-access",
            "MEDULLA_S3_SECRET_KEY": "copy-restore-secret",
        }


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R862.2", "MEDULLA-DURABLE-KERNEL-R862.3")
def test_rebound_copy_serves(tmp_path):
    """The commands name every store file of a copy, and every service opens its own.

    A service with a new store file fails this test until the store list knows it."""

    binary = _binary()
    services = _all_services()
    store = _written_store(tmp_path / "source", binary, **services)
    files = {str(f.relative_to(store.persist)) for f in store.persist.rglob("*.redb")}
    assert {"graph-0.redb", "obs/series.redb", "s3-index/kv.redb"} <= files

    copy_dir = tmp_path / "copied-data"
    _run("cp", "-a", str(store.persist), str(copy_dir))
    rebound = _run(
        binary,
        "store-upgrade",
        "rebind",
        str(copy_dir),
        "--copied-from",
        str(store.persist),
        "--confirm",
    )
    checked = _run(binary, "store-upgrade", "inspect", str(copy_dir))
    for answer in (rebound.stdout, checked.stdout):
        assert {name for name in files if name not in answer} == set()

    copy = _store_on(tmp_path / "copy", copy_dir, store.state)
    log = copy.run(binary, lambda: _serves_both_graphs(copy.socket), **services)
    assert "is NOT running" not in log, log
    # The source still serves: the rebind rewrote only the copy.
    store.run(binary, lambda: _serves_both_graphs(store.socket))
    assert os.path.isdir(copy_dir)


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R862.12")
def test_a_copy_opens_without_its_source_and_a_changed_file_is_refused(tmp_path):
    """A copy on another host proves itself; one flipped byte is found and named."""

    binary = _binary()
    store = _written_store(tmp_path / "source", binary)
    copy_dir = tmp_path / "copied-data"
    damaged = tmp_path / "damaged-data"
    for target in (copy_dir, damaged):
        _run("cp", "-a", str(store.persist), str(target))
    store.persist.rename(tmp_path / "out-of-reach")

    marked = b"copy-restore-a"
    holder = next(
        path
        for path in sorted(damaged.glob("graph-*.redb"))
        if marked in path.read_bytes()
    )
    content = bytearray(holder.read_bytes())
    for at in range(len(content) - len(marked)):
        if content[at : at + len(marked)] == marked:
            content[at] ^= 0x01
    holder.write_bytes(content)
    rebind = [binary, "store-upgrade", "rebind", "--confirm"]
    refused = subprocess.run(
        [*rebind, str(damaged)],
        capture_output=True,
        text=True,
        timeout=server_timeout(),
    )
    answer = refused.stdout + refused.stderr
    assert refused.returncode == 1, answer
    assert f"STORE_COPY_NOT_PROVEN: {holder.name}" in answer, answer
    # Nothing was bound: the other stores of the refused copy still carry the old root.
    inspected = subprocess.run(
        [binary, "store-upgrade", "inspect", str(damaged)],
        capture_output=True,
        text=True,
        timeout=server_timeout(),
    )
    assert inspected.returncode == 1, inspected.stdout + inspected.stderr

    # A sound copy is not ready before it is bound either; the answer says what to do.
    unbound = subprocess.run(
        [binary, "store-upgrade", "inspect", str(copy_dir)],
        capture_output=True,
        text=True,
        timeout=server_timeout(),
    )
    assert unbound.returncode == 1, unbound.stdout + unbound.stderr
    assert "STORE_COPY_NOT_BOUND" in unbound.stdout + unbound.stderr

    # The security state holds a store of its own, which moves the same way.
    security = tmp_path / "copied-security"
    _run("cp", "-a", str(store.state), str(security))
    _run(*rebind, str(copy_dir))
    _run(*rebind, str(security))
    _run(binary, "store-upgrade", "inspect", str(copy_dir))
    copy = _store_on(tmp_path / "copy", copy_dir, security)
    copy.run(binary, lambda: _serves_both_graphs(copy.socket))
    # A second run finds every store bound and changes nothing.
    assert "already bound" in _run(*rebind, str(copy_dir)).stdout
