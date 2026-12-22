"""A restore that was killed in the replay of the archive never serves.

MEDULLA-DURABLE-KERNEL-R862.13. The archive parks one read of the replay, and the
restore is killed there: the stores of the bundle are complete, the archived records are
not all in them.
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
from test_upgrade_store_listing import _env

__all__ = ["journey"]

pytestmark = [
    pytest.mark.no_engine,  # Each case owns its engines on its own stores.
]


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
