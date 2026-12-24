"""The grants of a graph end with the graph (MEDULLA-IDENTITY-R778)."""

import os

from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    bootstrap_context,
    find_server_binary,
    request_context,
    spawn_server,
    stop_server,
    strict_server_env,
    wait_for_server,
)

from medulla.client import SyncMedullaClient

SECRET = "test-graph-grants-secret"  # sanitizer:ignore
GRAPH = "grant-end"
HOLDER = "service:grant-end-holder"
# The signer of the suite grants the roles of a graph and a closed list of others.
ROLE = f"graph-access:{GRAPH}"


def _client(sock, graph_name="__commons__"):
    return SyncMedullaClient.connect(
        socket_path=sock,
        auth_secret=SECRET,
        graph_name=graph_name,
        verified_context=request_context(agent_id=TEST_AGENT_ID),
    )


def _start(runtime, name):
    """A server over the store under `runtime`, with its own socket and log."""
    sock = str(runtime / f"{name}.sock")
    persist_dir = str(runtime / "persist")
    os.makedirs(persist_dir, exist_ok=True)
    log_path = runtime / f"{name}.log"
    env = strict_server_env(
        str(runtime / "security"), auth_secret=SECRET, persist_dir=persist_dir
    )
    proc = spawn_server(
        [find_server_binary(), "--socket-path", sock],
        env={**os.environ, **env},
        log_path=log_path,
    )
    wait_for_server(proc, sock, name=name, log_path=log_path)
    return sock, proc, log_path


def _holder_may(sock):
    client = _client(sock, GRAPH)
    try:
        return [
            client.consensus.check_access(HOLDER, access)
            for access in ("read", "write")
        ]
    finally:
        client.close()


# spec: MEDULLA-IDENTITY-R778
def test_a_graph_created_again_gives_the_old_holder_nothing(tmp_path):
    sock, proc, log_path = _start(tmp_path, "first")
    try:
        bootstrap = SyncMedullaClient.connect(
            socket_path=sock, auth_secret=SECRET, verified_context=bootstrap_context()
        )
        try:
            bootstrap.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        finally:
            bootstrap.close()
        system = _client(sock)
        try:
            system.tenants.create(GRAPH)
            system.rbac.add_role(ROLE)
            for access in ("Read", "Write"):
                system.rbac.add_grant(ROLE, {"Graph": GRAPH}, access)
            system.consensus.register_identity(
                HOLDER,
                "Agent",
                [],
                [ROLE],
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
            assert _holder_may(sock) == [True, True]
            system.tenants.delete(GRAPH)
        finally:
            system.close()
    finally:
        stop_server(proc, name="first", log_path=log_path)

    sock, proc, log_path = _start(tmp_path, "second")
    try:
        system = _client(sock)
        try:
            system.tenants.create(GRAPH)
            assert _holder_may(sock) == [False, False]
            assert [
                grant
                for grant in system.rbac.list()["grants"]
                if grant["resource"] == {"Graph": GRAPH}
            ] == []
        finally:
            system.close()
    finally:
        stop_server(proc, name="second", log_path=log_path)
