"""A reopened store lists its graphs
(MEDULLA-DURABLE-KERNEL-R861.2).

A writer engine bootstraps a store, registers an identity with no grants and creates a
`Global` tenant graph the way arbora does. This build then reopens the same store.
Recovery leaves every graph catalog-only until first access, so `ListGraphs` must decide
each graph from its catalog record. Before the fix it read the resident entry, found
none, and dropped every graph without an access decision, on any restart.

The stored policy still decides: the System identity sees both graphs, and the
registered identity with no grants, or an unregistered principal, sees neither.

A store binds to the device and inode of its files, so a copied store cannot be
committed as a fixture; the test writes it in place.
"""

import asyncio
import json
import os
import subprocess
import sys
from pathlib import Path

import pytest
from _earlier_store import answered, contents
from conftest import (
    find_server_binary,
    server_timeout,
    spawn_server,
    stop_server,
    wait_for_server,
)

from medulla.client import MedullaClient
from medulla.generated.cluster import (
    decode_list_graphs,
    send_create_graph,
    send_list_graphs,
)

pytestmark = [
    pytest.mark.no_engine,  # Each case owns its engines on its own store.
    pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R861.2"),
]

AGENT = "service:test-suite"
SIGNER_KEY = "test-operation-signer-key"  # sanitizer:ignore — test-only value
AUTH_SECRET = "test-upgrade-listing-secret"  # sanitizer:ignore — test-only value
TENANT_GRAPH = "tenant__tenant-3atest____commons__"
UNGRANTED = "service:upgrade-ungranted"
UNREGISTERED = "service:upgrade-unregistered"
BOTH = ["__commons__", TENANT_GRAPH]
# The earlier release has no type of its own for the graph of a tenant.
TENANT_TYPE = os.environ.get("TEST_TENANT_GRAPH_TYPE", "Tenant")
PREVIOUS_PATCH_ENV = "MEDULLA_PREVIOUS_PATCH_BINARY"


def _context(agent: str = AGENT, *, roles=None, scopes=None) -> dict[str, object]:
    return {
        "principal": agent,
        "tenant": "tenant:test",
        "audience": "medulla-test",
        "agent_id": agent,
        "roles": list(roles if roles is not None else ["test"]),
        "scopes": list(scopes if scopes is not None else ["*"]),
        "policy_version": "policy:test",
        "delegation": [],
    }


def _env(state_dir: Path) -> dict[str, str]:
    inherited = {
        key: value
        for key, value in os.environ.items()
        if not key.startswith(("GRAPH_SERVICE_", "MEDULLA_"))
    }
    return {
        **inherited,
        "GRAPH_SERVICE_AUTH_SECRET": AUTH_SECRET,
        "MEDULLA_REQUIRE_OIDC": "false",
        "MEDULLA_AUDIENCE": "medulla-test",
        "MEDULLA_TENANT": "tenant:test",
        "MEDULLA_POLICY_VERSION": "policy:test",
        "MEDULLA_SECURITY_STATE_DIR": str(state_dir),
        "MEDULLA_SIGNER_KEYS_JSON": json.dumps(
            {AGENT: {"key": SIGNER_KEY, "allowed_roles": [], "may_grant_system": True}}
        ),
    }


async def _connect(socket_path: str, context: dict[str, object]) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=socket_path, auth_secret=AUTH_SECRET, verified_context=context
    )


async def _populate(socket_path: str) -> None:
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
        await client.consensus.register_identity(
            UNGRANTED, "Agent", [], [], signer_id=AGENT, signer_key=SIGNER_KEY
        )
        await send_create_graph(
            client,
            {"graph_name": TENANT_GRAPH, "graph_type": TENANT_TYPE},
            TENANT_GRAPH,
            idempotency_key=f"arbora:create-graph:{TENANT_GRAPH}",
        )
    finally:
        await client.close()


async def _listed(socket_path: str, agent: str) -> list[str] | str:
    client = await _connect(socket_path, _context(agent))
    try:
        result = await send_list_graphs(client, {}, TENANT_GRAPH)
        return sorted(listing.name for listing in decode_list_graphs(result))
    except Exception as refused:  # an outright refusal also lists nothing
        return f"refused: {refused}"
    finally:
        await client.close()


async def _written(socket_path: str) -> None:
    """Populate a fresh store the way arbora does, and see both graphs."""

    await _populate(socket_path)
    assert await _listed(socket_path, AGENT) == BOTH


async def _lists_both(socket_path: str) -> None:
    assert await _listed(socket_path, AGENT) == BOTH


class _Store:
    """One store on disk, served by a fresh engine process per `run`."""

    def __init__(self, root: Path):
        self.persist = root / "persist"
        self.state = root / "security"
        self.socket = str(root / "engine.sock")
        self.log = root / "engine.log"
        self.persist.mkdir()

    def start(self, binary: str) -> list[str]:
        """The command that serves this store."""

        return [
            binary,
            "--socket-path",
            self.socket,
            "--persist-dir",
            str(self.persist),
        ]

    def run(self, binary: str, check, *, hard: bool = False, **extra: str) -> str:
        """Serve the store once with `extra` environment; return the engine log.

        `hard` ends the process with SIGKILL, so the next start checks every record."""

        if os.path.exists(self.socket):
            os.remove(self.socket)
        process = spawn_server(
            self.start(binary),
            env={**_env(self.state), **extra},
            log_path=self.log,
        )
        try:
            wait_for_server(
                process, self.socket, name="upgrade engine", log_path=self.log
            )
            asyncio.run(check())
            if hard:
                process.kill()
                process.wait()
        finally:
            stop_server(process, name="upgrade engine", log_path=self.log)
        return self.log.read_text(errors="replace")


async def _by_release(binary: str, what: str, *args: str) -> None:
    """Run the coroutine `what` of this file with the client of the release of `binary`.

    A request of this client is none of that engine's."""

    here = str(Path(__file__).resolve().parent)
    package = str(Path(binary).resolve().parents[2])
    code = (
        "import asyncio, sys, test_upgrade_store_listing as of\n"
        "asyncio.run(getattr(of, sys.argv[1])(*sys.argv[2:]))"
    )
    done = await asyncio.to_thread(
        subprocess.run,
        [sys.executable, "-P", "-c", code, what, *args],
        capture_output=True,
        text=True,
        timeout=server_timeout(),
        env={
            **os.environ,
            "PYTHONPATH": os.pathsep.join([package, here]),
            "TEST_TENANT_GRAPH_TYPE": "Global",
        },
    )
    assert done.returncode == 0, done.stderr[-4000:]


async def _backed_up(socket_path: str, name: str) -> None:
    client = await _connect(socket_path, _context())
    try:
        await client.admin.backup(name)
    finally:
        await client.close()


def _previous_patch() -> str:
    return os.environ.get(PREVIOUS_PATCH_ENV, "").strip()


def _writers() -> list:
    """This build, and the release that `MEDULLA_PREVIOUS_PATCH_BINARY` names."""

    previous = _previous_patch()
    return [
        pytest.param("", id="written-by-this-build"),
        pytest.param(
            previous,
            id="written-by-previous-patch",
            marks=pytest.mark.skipif(
                not previous,
                reason=f"set {PREVIOUS_PATCH_ENV} to a previous-patch engine",
            ),
        ),
    ]


def _binary() -> str:
    binary = find_server_binary()
    if binary is None:
        pytest.skip("build the full-featured engine binary before this served test")
    return binary


def test_reopened_store_lists_graphs_for_the_stored_policy(tmp_path):
    binary = _binary()
    store = _Store(tmp_path)

    async def reopened() -> None:
        await _lists_both(store.socket)
        for stranger in (UNGRANTED, UNREGISTERED):
            listed = await _listed(store.socket, stranger)
            assert not isinstance(listed, list) or listed == [], (stranger, listed)

    store.run(binary, lambda: _written(store.socket))
    store.run(binary, reopened)
    # A second restart still lists both graphs.
    store.run(binary, reopened)


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R070.10")
def test_a_store_of_this_format_passes_inspect_and_apply_unchanged(tmp_path):
    """Later releases carry this format over, so the commands that do it stay proven."""

    binary = _binary()
    store = _Store(tmp_path)
    store.run(binary, lambda: _written(store.socket))
    before = contents(store.persist)
    for verb in (["inspect"], ["apply", "--confirm"], ["inspect"]):
        code, output = answered(
            [binary, "store-upgrade", verb[0], str(store.persist), *verb[1:]]
        )
        assert code == 0, (verb, output)
        assert contents(store.persist) == before, verb
    assert "result: ready" in output, output
    store.run(binary, lambda: _lists_both(store.socket))


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R862.20")
def test_a_store_that_lost_its_engine_record_is_held(tmp_path):
    binary = _binary()
    store = _Store(tmp_path)
    record = store.persist / "ENGINE_STATE.json"
    held: list[bool] = []

    async def asks() -> None:
        client = await _connect(store.socket, _context())
        try:
            held.append((await client.admin.release_hold())["held"])
        finally:
            await client.close()

    store.run(binary, lambda: _written(store.socket))
    store.run(binary, asks)
    assert json.loads(record.read_text())["state"] == "serving"
    # The layout of the graph store shows that there was a record.
    record.unlink()
    store.run(binary, asks)
    assert held == [False, True]
