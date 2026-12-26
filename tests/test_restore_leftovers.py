"""What a restore leaves behind when it is killed or refused.

MEDULLA-DURABLE-KERNEL-R862.13: a restore that was killed in the replay of the archive
never serves. The archive parks one read of the replay, and the restore is killed there:
the stores of the bundle are complete, the archived records are not all in them.
MEDULLA-DURABLE-KERNEL-R862.11: a served restore of a changed bundle names the check.
"""

from __future__ import annotations

import subprocess
from pathlib import Path

import pytest
from conftest import server_timeout
from test_pitr_served import (
    AFTER_TARGET,
    BEFORE_TARGET,
    IN_BUNDLE,
    _Journey,
    _read_nodes,
    journey,
)
from test_store_copy_restore import (
    BACKUP_ROOT_ENV,
    BUNDLE,
    GRAPHS,
    _binary,
    _private_dir,
    _written_store,
)
from test_upgrade_store_listing import _connect, _context, _env

from medulla.client import EngineResponseError, MedullaClient

__all__ = ["journey"]

pytestmark = [
    pytest.mark.no_engine,  # Each case owns its engines on its own stores.
]


@pytest.mark.engine_feature("object-store")
@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R862.13")
def test_a_cut_replay_never_serves(journey: _Journey, tmp_path: Path) -> None:
    destination = tmp_path / "restored-data"
    destination.mkdir()
    target = ("--to-time", journey.target_time)
    replay_reads: list[str] = []

    def second_read_of_the_replay(key: str) -> bool:
        # The bounds of the archive are read before the restore writes anything.
        if key.endswith(".seg") and any(destination.glob("graph*.redb")):
            replay_reads.append(key)
        return len(replay_reads) == 2

    hold = journey.store.hold_read(second_read_of_the_replay)
    restore = subprocess.Popen(
        journey.restore_command(destination, *target),
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        env=journey.restore_env(),
    )
    try:
        reached = hold.reached.wait(timeout=server_timeout())
    finally:
        restore.kill()
        output, _ = restore.communicate()
        hold.release()
    assert reached, output
    assert "replay OK" not in output, output

    store = journey.restored(tmp_path / "restored", destination)
    start = subprocess.run(
        [
            journey.binary,
            "--socket-path",
            store.socket,
            "--persist-dir",
            str(destination),
        ],
        capture_output=True,
        text=True,
        timeout=server_timeout(),
        env=_env(store.state),
    )
    said = start.stdout + start.stderr
    assert start.returncode != 0, said
    assert "RESTORE_INCOMPLETE" in said, said
    again = " ".join(journey.restore_command(destination, *target)[1:])
    assert f"medulla-server {again}" in said, said

    done = journey.restore(destination, *target)
    assert done.returncode == 0, done.stdout + done.stderr
    assert "replay OK: segments=" in done.stdout, done.stdout
    seen: set[str] = set()

    async def read() -> None:
        seen.update(await _read_nodes(store.socket))

    store.run(journey.binary, read)
    assert set(IN_BUNDLE + BEFORE_TARGET) <= seen, seen
    assert not set(AFTER_TARGET) & seen, seen


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R862.11")
def test_a_served_refusal_names_the_failed_check_and_no_path(tmp_path: Path) -> None:
    binary = _binary()
    backups = _private_dir(tmp_path / "backups")
    store = _written_store(tmp_path / "source", binary)
    settings = {BACKUP_ROOT_ENV: str(backups)}

    async def refused(client: MedullaClient) -> str:
        with pytest.raises(EngineResponseError) as refusal:
            await client.admin.restore(BUNDLE, target_shards=1)
        return str(refusal.value)

    async def refuse_a_changed_bundle() -> None:
        client = await _connect(store.socket, _context())
        try:
            await client.admin.backup(BUNDLE)
            await client.admin.restore(BUNDLE, target_shards=1)
            shard = backups / BUNDLE / "graph-0.redb"
            whole = shard.read_bytes()
            middle = len(whole) // 2
            changed = bytes([whole[middle] ^ 0xFF])
            shard.write_bytes(whole[:middle] + changed + whole[middle + 1 :])
            answers = [await refused(client), await refused(client)]
        finally:
            await client.close()
        for answer in answers:
            assert "BACKUP_REFUSED" in answer, answer
            assert "MANIFEST.json" in answer, answer
            assert str(tmp_path) not in answer, answer
            assert not any(graph in answer for graph in GRAPHS), answer
        # The refused restore left no folder of its own beside the store.
        restored = list(store.persist.parent.glob(f"{store.persist.name}.restored-*"))
        assert len(restored) == 1, restored

    store.run(binary, refuse_a_changed_bundle, **settings)
