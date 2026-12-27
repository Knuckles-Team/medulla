"""A first start that is ended early never bars the next (DURABLE-KERNEL-R006.13).

Each round starts the engine on an empty directory, ends it at a random moment of its
first 300 ms, and starts it again on what is left. The second start must serve and keep
a write.
"""

import os
import random
import signal
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    _prebuilt_test_binary,
    bootstrap_context,
    find_server_binary,
    request_context,
    strict_server_env,
)

from medulla.client import SyncMedullaClient

pytestmark = pytest.mark.no_engine

AUTH_SECRET = "test-first-start-secret"
ROUNDS = 200
WINDOW_SECONDS = 0.3
SIDE_BY_SIDE = 4


def _start(binary, home, log):
    env = {
        **os.environ,
        **strict_server_env(str(home / "security"), auth_secret=AUTH_SECRET),
    }
    socket_path = home / "engine.sock"
    socket_path.unlink(missing_ok=True)
    return subprocess.Popen(
        [
            binary,
            "--socket-path",
            str(socket_path),
            "--persist-dir",
            str(home / "data"),
        ],
        env=env,
        stdout=log,
        stderr=log,
    )


def _serves(proc, home):
    """Whether the engine writes and reads a node before it ends or a minute is over."""
    socket_path = str(home / "engine.sock")
    until = time.monotonic() + 60
    while not os.path.exists(socket_path):
        if proc.poll() is not None or time.monotonic() > until:
            return False
        time.sleep(0.02)
    first = SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret=AUTH_SECRET,
        verified_context=bootstrap_context(),
    )
    first.consensus.bootstrap_system_identity(
        agent_id=TEST_AGENT_ID, signer_id=TEST_AGENT_ID, signer_key=TEST_SIGNER_KEY
    )
    first.close()
    client = SyncMedullaClient.connect(
        socket_path=socket_path,
        graph_name="first:start",
        auth_secret=AUTH_SECRET,
        verified_context=request_context(),
    )
    client.tenants.create("first:start")
    client.nodes.add("kept", {"type": "Node"})
    kept = client.nodes.properties("kept")
    client.close()
    return bool(kept)


def _round(binary, home, after, how):
    home.mkdir()
    (home / "data").mkdir()
    with open(home / "log", "wb") as log:
        proc = _start(binary, home, log)
        time.sleep(after)
        proc.send_signal(how)
        proc.wait(timeout=60)
        left = {path.name for path in (home / "data").iterdir()}
        log.flush()
        again = _start(binary, home, log)
        try:
            served = _serves(again, home)
        finally:
            again.kill()
            again.wait()
    said = (home / "log").read_text(errors="replace")[-600:]
    return (
        served,
        f"{how.name} after {after * 1000:.0f} ms left {sorted(left)}: {said}",
        left,
    )


@pytest.mark.timeout(1200)
@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R006.13")
def test_a_first_start_that_is_ended_early_never_bars_the_next(tmp_path):
    binary = _prebuilt_test_binary() or find_server_binary()
    if binary is None:
        pytest.skip("no engine binary")
    seed = random.randrange(2**32)
    moments = random.Random(seed)
    plan = [
        (
            tmp_path / f"round-{number}",
            moments.uniform(0, WINDOW_SECONDS),
            signal.SIGKILL if number % 2 else signal.SIGTERM,
        )
        for number in range(ROUNDS)
    ]
    with ThreadPoolExecutor(SIDE_BY_SIDE) as pool:
        rounds = list(pool.map(lambda planned: _round(binary, *planned), plan))
    barred = [told for served, told, _ in rounds if not served]
    assert not barred, f"seed {seed}: {len(barred)} of {ROUNDS} barred; {barred[:3]}"
    # Without a round that ended inside the creation the test would prove nothing.
    inside = sum(
        any(name.endswith(".creating") for name in left) for *_, left in rounds
    )
    assert inside, f"seed {seed}: no round ended inside the creation"
