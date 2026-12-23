"""Reference-counted graceful shutdown proof (CONCEPT:MEDULLA-KG.backend.tiny-shared).

Two contracts, both proven against the actual compiled binary on a private socket
+ persist dir (self-contained, independent of the session-wide ``full`` fixture):

1. **Idle shutdown** (``--idle-shutdown-secs 1``): the server self-terminates a
   grace period after its last client disconnects. We connect (writing a node so a
   real durable mutation is committed-before-ack), disconnect, then assert the
   process EXITS on its own within ~the grace window — and that the already
   committed durable state reloads with the node intact. A connection during the
   grace period would reset the timer, so we also assert the process is still alive
   immediately after a disconnect (the timer has not elapsed yet).

2. **SIGTERM is graceful**: a long-living (no idle flag) server is sent SIGTERM
   (what a supervisor / ``kill`` / meristem stop uses) and must exit cleanly
   (code 0) without dropping the already committed write, proving the accept loop
   breaks on the signal and the process exits cleanly.

Both use the stock ``full`` build, which is redb-authoritative by default
(CONCEPT:AU-KG.backend.backend-modes) so every ``nodes.add`` is commit-before-ack.
Prefers the shared ``MEDULLA_TEST_BINARY`` (conftest.py's
``_prebuilt_test_binary()``) over its own ``cargo build`` when one is configured.
"""

import os
import signal
import subprocess
import threading
import time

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

from medulla.client import EngineResponseError, SyncMedullaClient

RUST_DIR = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
AUTH_SECRET = "test-graceful-shutdown-secret"

# These tests are self-contained: each launches its OWN server on a private
# socket + persist dir (MEDULLA-CONTRACT-R083.4: "a test that truly needs a
# fresh process keeps one"). Without the marker conftest pulls the shared
# session engine into every selection of this file, and on a loaded host the
# engine's store opens (tens of seconds per shard) race both the session
# fixture's own startup budget and the tests' server-launch budgets.
pytestmark = pytest.mark.no_engine


def _build_full() -> str | None:
    # Prefer the shared `MEDULLA_TEST_BINARY` (see conftest.py's
    # `_prebuilt_test_binary()`) before ever paying for a `cargo build` here.
    prebuilt = _prebuilt_test_binary()
    if prebuilt is not None:
        return prebuilt
    # `--features "full viz-static-export"`, not plain `full`: this module and
    # `test_viz_client.py`/`test_epi_gapfill_roundtrip.py` all build to the SAME
    # shared `target-isolated` output (`.cargo/config.toml`); if they requested
    # different feature strings, whichever ran later would pay a ~40-60s relink
    # of the earlier one's build (see the "cold `cargo run`" comment below) --
    # often enough to blow the 60s pytest-timeout. `viz-static-export` is unused
    # here but a strict superset is always a safe substitute for `full` alone,
    # so requesting the SAME superset as those other modules eliminates the thrash.
    r = subprocess.run(
        ["cargo", "build", "--features", "full viz-static-export"],
        cwd=RUST_DIR,
        capture_output=True,
        text=True,
    )
    if r.returncode != 0:
        print(r.stderr)
        return None
    # `find_server_binary()` honors `CARGO_TARGET_DIR`/the repo's own
    # `.cargo/config.toml` (`target-isolated`) -- the build above lands wherever
    # that resolves, which is NOT necessarily the hardcoded legacy `target/debug`.
    return find_server_binary()


def _launch(
    binary: str, socket_path: str, persist_dir: str, extra_env: dict
) -> subprocess.Popen:
    env = {
        **os.environ,
        **strict_server_env(
            os.path.join(persist_dir, "security"), auth_secret=AUTH_SECRET
        ),
        **extra_env,
    }
    if os.path.exists(socket_path):
        os.remove(socket_path)
    proc = subprocess.Popen(
        [binary, "--socket-path", socket_path, "--persist-dir", persist_dir],
        cwd=RUST_DIR,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    for _ in range(120):
        if os.path.exists(socket_path):
            return proc
        time.sleep(0.25)
    proc.kill()
    raise RuntimeError("server did not bind its socket in time")


def _bootstrap(socket_path: str) -> None:
    client = SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret=AUTH_SECRET,
        verified_context=bootstrap_context(),
    )
    try:
        client.consensus.bootstrap_system_identity(
            agent_id=TEST_AGENT_ID,
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
    finally:
        client.close()


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R006.6")
@pytest.mark.concept("CONCEPT:MEDULLA-KG.backend.tiny-shared")
def test_idle_shutdown_self_terminates_and_checkpoints(tmp_path):
    binary = _build_full()
    if binary is None:
        pytest.skip("cargo build --features full failed in this environment")
    assert binary is not None  # narrow for the type checker (skip raises above)

    socket_path = str(tmp_path / "idle.sock")
    persist_dir = str(tmp_path / "persist")
    os.makedirs(persist_dir, exist_ok=True)

    proc = _launch(
        binary,
        socket_path,
        persist_dir,
        {"MEDULLA_IDLE_SHUTDOWN_SECS": "1"},
    )
    # MEDULLA-DURABLE-KERNEL-R006.6 regression: the idle watcher used to count
    # "zero active connections" from spawn — which precedes the listener bind —
    # so an engine whose first client arrived after a slow startup under load
    # self-terminated before it ever served, and the next client met a closed
    # connection. The spawn-measured window (~2x the grace) is long past: the
    # engine must still be alive and listening before its first client.
    time.sleep(3.0)
    assert proc.poll() is None, "idle-shutdown engine died before its first client"
    assert os.path.exists(socket_path), "idle-shutdown engine unbound its socket"
    try:
        # The write connection opens FIRST and stays live across the bootstrap
        # hop. The idle watcher fires only once the active-connection count has
        # been 0 for the whole grace window, and on a loaded host the bootstrap
        # connect/disconnect alone can spend that window: the grace expires in
        # the gap, the server self-terminates, and the next request meets a
        # closed connection. A live connection holds the watcher's timer
        # cancelled for the whole sequence, so the grace is only ever measured
        # from this test's own final disconnect.
        client = SyncMedullaClient.connect(
            socket_path=socket_path,
            graph_name="idle:test",
            auth_secret=AUTH_SECRET,
            verified_context=request_context(),
        )
        _bootstrap(socket_path)
        # Write an acked durable node, then disconnect.
        client.tenants.create("idle:test")
        client.nodes.add("survivor", {"type": "Node"})
        client.close()

        # Immediately after disconnect the 1s idle timer has NOT yet elapsed, so the
        # daemon must still be alive (a connection during the grace period resets it).
        assert proc.poll() is None, "server died before the idle grace period elapsed"

        # Within the grace window + slack the daemon must self-terminate.
        try:
            rc = proc.wait(timeout=4)
        except subprocess.TimeoutExpired:
            pytest.fail("idle-shutdown server did not self-terminate within 4s")
        assert rc == 0, f"idle shutdown exited non-zero: {rc}"
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()

    # Restart from the SAME persist dir (no idle flag): the committed node reloads.
    proc2 = _launch(binary, socket_path, persist_dir, {})
    try:
        client = SyncMedullaClient.connect(
            socket_path=socket_path,
            graph_name="idle:test",
            auth_secret=AUTH_SECRET,
            verified_context=request_context(),
        )
        props = client.nodes.properties("survivor")
        assert props is not None, "acked node lost across idle shutdown"
        client.close()
    finally:
        proc2.terminate()
        try:
            proc2.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc2.kill()
            proc2.wait()
    if os.path.exists(socket_path):
        os.remove(socket_path)


@pytest.mark.concept("CONCEPT:MEDULLA-KG.backend.tiny-shared")
def test_sigterm_is_graceful(tmp_path):
    binary = _build_full()
    if binary is None:
        pytest.skip("cargo build --features full failed in this environment")
    assert binary is not None  # narrow for the type checker (skip raises above)

    socket_path = str(tmp_path / "sigterm.sock")
    persist_dir = str(tmp_path / "persist")
    os.makedirs(persist_dir, exist_ok=True)

    # No idle flag → long-living/persistent mode; SIGTERM must still be graceful.
    proc = _launch(binary, socket_path, persist_dir, {})
    _bootstrap(socket_path)
    try:
        client = SyncMedullaClient.connect(
            socket_path=socket_path,
            graph_name="sigterm:test",
            auth_secret=AUTH_SECRET,
            verified_context=request_context(),
        )
        client.tenants.create("sigterm:test")
        client.nodes.add("survivor", {"type": "Node"})
        client.close()

        # A persistent server stays up while idle.
        time.sleep(1.0)
        assert proc.poll() is None, "persistent server self-terminated while idle"

        # SIGTERM → clean exit (code 0).
        proc.send_signal(signal.SIGTERM)
        try:
            rc = proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            pytest.fail("server did not shut down within 10s of SIGTERM")
        assert rc == 0, f"SIGTERM shutdown exited non-zero: {rc}"
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()

    # The acked node survived graceful SIGTERM.
    proc2 = _launch(binary, socket_path, persist_dir, {})
    try:
        client = SyncMedullaClient.connect(
            socket_path=socket_path,
            graph_name="sigterm:test",
            auth_secret=AUTH_SECRET,
            verified_context=request_context(),
        )
        props = client.nodes.properties("survivor")
        assert props is not None, "acked node lost across SIGTERM"
        client.close()
    finally:
        proc2.terminate()
        try:
            proc2.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc2.kill()
            proc2.wait()
    if os.path.exists(socket_path):
        os.remove(socket_path)


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R006.7")
def test_sigterm_with_the_background_sweeps_running_stops_them_before_the_flush(
    tmp_path,
):
    """Verifies MEDULLA-DURABLE-KERNEL-R006.7: with the background sweeps running,
    SIGTERM exits within the bound and no sweep reaches a closed writer."""
    binary = _build_full()
    if binary is None:
        pytest.skip("cargo build --features full failed in this environment")
    assert binary is not None

    socket_path = str(tmp_path / "sweeps.sock")
    persist_dir = str(tmp_path / "persist")
    os.makedirs(persist_dir, exist_ok=True)
    proc = _launch(binary, socket_path, persist_dir, {})
    _bootstrap(socket_path)
    try:
        client = SyncMedullaClient.connect(
            socket_path=socket_path,
            graph_name="sweeps:test",
            auth_secret=AUTH_SECRET,
            verified_context=request_context(),
        )
        client.tenants.create("sweeps:test")
        for index in range(20):
            client.nodes.add(f"n{index}", {"type": "Node"})
        client.close()
        # The sweeps tick every second or less: let several turns run.
        time.sleep(3.0)
        assert proc.poll() is None, "the engine exited before the SIGTERM"

        proc.send_signal(signal.SIGTERM)
        try:
            output, error = proc.communicate(timeout=10)
        except subprocess.TimeoutExpired:
            pytest.fail("the engine did not shut down within 10s of SIGTERM")
        assert proc.returncode == 0, f"SIGTERM shutdown exited {proc.returncode}"
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
    log = (output + error).decode(errors="replace")
    _, _, after_signal = log.partition("Received SIGTERM")
    assert after_signal, "the engine logged no SIGTERM"
    for closed in ("redb writer thread is gone", "Database already open"):
        assert closed not in after_signal, (
            f"a background loop reached the closed writer ({closed}):\n"
            + after_signal[:2000]
        )


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R006.10")
def test_clients_that_keep_sending_during_a_stop_are_told_to_retry(tmp_path):
    """Verifies MEDULLA-DURABLE-KERNEL-R006.10: at a stop a request is answered or told
    to retry, never refused for another reason, and no answered write is lost."""
    graph = "stop:clients"
    binary, socket_path, persist_dir, proc = _written_engine(tmp_path, graph)
    answered: list[str] = []
    refused: list[str] = []

    def send(number: int) -> None:
        client = _client(socket_path, graph)
        turn = 0
        while proc.poll() is None:
            node = f"c{number}-{turn}"
            turn += 1
            try:
                if number % 2:
                    client.nodes.add(node, {"type": "Node"})
                    answered.append(node)
                else:
                    client.query.sql("SELECT * FROM kept")
            except EngineResponseError as error:
                refused.append(str(error))
                time.sleep(0.01)
            except (OSError, RuntimeError):
                return  # the engine is gone

    threads = [threading.Thread(target=send, args=(n,), daemon=True) for n in range(6)]
    try:
        for thread in threads:
            thread.start()
        time.sleep(2.0)
        assert refused == [], "a request was refused before the stop"
        proc.send_signal(signal.SIGTERM)
        output, error = proc.communicate(timeout=60)
        for thread in threads:
            thread.join(30)
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
    log = (output + error).decode(errors="replace")
    assert proc.returncode == 0, log[-3000:]
    assert [r for r in refused if not r.startswith("BUSY")] == []
    assert "writer thread is gone" not in log

    proc2 = _launch(binary, socket_path, str(persist_dir), {})
    try:
        client = _client(socket_path, graph)
        assert answered, "no write was answered before the stop"
        lost = [node for node in answered if client.nodes.properties(node) is None]
        client.close()
        assert lost == []
    finally:
        proc2.kill()
        proc2.communicate()


def _client(socket_path: str, graph: str) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=socket_path,
        graph_name=graph,
        auth_secret=AUTH_SECRET,
        verified_context=request_context(),
    )


def _written_engine(tmp_path, graph: str):
    """A served engine with a node, a job and a SQL table: several written stores."""
    binary = _build_full()
    if binary is None:
        pytest.skip("cargo build --features full failed in this environment")
    assert binary is not None
    socket_path = str(tmp_path / "stop.sock")
    persist_dir = tmp_path / "persist"
    persist_dir.mkdir()
    proc = _launch(binary, socket_path, str(persist_dir), {})
    _bootstrap(socket_path)
    client = SyncMedullaClient.connect(
        socket_path=socket_path,
        graph_name=graph,
        auth_secret=AUTH_SECRET,
        verified_context=request_context(),
    )
    client.tenants.create(graph)
    client.nodes.add("survivor", {"type": "Node"})
    client.query.sql("CREATE TABLE kept (id INT PRIMARY KEY, v TEXT)")
    client.jobs.submit(
        graph,
        {
            "MineAssociate": {
                "transactions": [["a", "b"], ["a", "c"], ["a", "b", "c"]],
                "min_support": 0.2,
                "min_confidence": 0.1,
                "algorithm": "apriori",
            }
        },
    )
    client.close()
    return binary, socket_path, persist_dir, proc


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R006.9")
def test_sigterm_closes_every_store(tmp_path):
    """Verifies MEDULLA-DURABLE-KERNEL-R006.9: exit 0 means every store is closed."""
    _, _, persist_dir, proc = _written_engine(tmp_path, "stop:every-store")
    try:
        proc.send_signal(signal.SIGTERM)
        output, error = proc.communicate(timeout=60)
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
    log = (output + error).decode(errors="replace")
    assert proc.returncode == 0, log[-3000:]
    assert "Shutdown complete" in log
    stores = sorted(persist_dir.rglob("*.redb"))
    names = {store.name for store in stores}
    assert "jobs.redb" in names and any(n.endswith(".tables.redb") for n in names)
    unmarked = [s.name for s in stores if not s.with_name(s.name + ".clean").exists()]
    assert unmarked == [], log[-3000:]


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R006.9")
def test_a_second_signal_ends_the_stop_and_loses_no_answered_write(tmp_path):
    """Verifies MEDULLA-DURABLE-KERNEL-R006.9: a stop that is cut off is no success,
    and the next start serves what was answered before it."""
    graph = "stop:cut-off"
    binary, socket_path, persist_dir, proc = _written_engine(tmp_path, graph)
    try:
        while proc.poll() is None:
            proc.send_signal(signal.SIGTERM)
            time.sleep(0.02)
        output, error = proc.communicate(timeout=60)
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
    log = (output + error).decode(errors="replace")
    # A fast stop may be complete before the second signal is seen.
    cut_off = "SHUTDOWN_CUT_OFF" in log
    assert proc.returncode == (75 if cut_off else 0), log[-3000:]
    assert ("Shutdown complete" in log) is not cut_off

    proc2 = _launch(binary, socket_path, str(persist_dir), {})
    try:
        client = SyncMedullaClient.connect(
            socket_path=socket_path,
            graph_name=graph,
            auth_secret=AUTH_SECRET,
            verified_context=request_context(),
        )
        assert client.nodes.properties("survivor") is not None
        client.close()
    finally:
        proc2.terminate()
        proc2.wait(timeout=60)
