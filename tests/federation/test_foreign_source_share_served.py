"""A shared source stays shared until it is withdrawn (MEDULLA-UNIFIED-DATA-PLANE-R765).

One grantee is a person of the identity store, the other a plain agent. Each step is
read twice, because the identity of a person is rebuilt between two requests. The test
starts its own engine and restarts it on the same data directory; nothing is mocked.
"""

from __future__ import annotations

import contextlib
import os
import secrets
import uuid
from pathlib import Path
from typing import Any

import msgpack
import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    bootstrap_context,
    find_server_binary,
    register_commons_agents,
    request_context,
    spawn_server,
    stop_server,
    strict_server_env,
    wait_for_server,
)

from medulla.client import EngineResponseError, SyncMedullaClient

SECRET = secrets.token_hex(32)
SOURCE = {"Mcp": {"server": "share-test-mcp", "tool": "search"}}
OWNER, PLAIN, PERSON = "svc:share-owner", "svc:share-plain", "usr:share-person"
NAME = "service-map"
QUALIFIED = f"{OWNER}/{NAME}"
ADMIN = ["identity:admin", "identity:read", "identity:authenticate", "security:check"]


@contextlib.contextmanager
def _engine(root: Path):
    binary = find_server_binary()
    assert binary, "supply a prebuilt full MEDULLA_TEST_BINARY; no build is attempted"
    socket_path, log_path = str(root / "engine.sock"), root / "engine.log"
    persist = root / "persist"
    persist.mkdir(exist_ok=True)
    env = strict_server_env(
        str(root / "security"), auth_secret=SECRET, persist_dir=str(persist)
    )
    env["MEDULLA_ENCRYPTION_KEY"] = "share-test-encryption-key"
    Path(socket_path).unlink(missing_ok=True)
    process = spawn_server(
        [binary, "--socket-path", socket_path],
        env={**os.environ, **env},
        log_path=log_path,
    )
    try:
        wait_for_server(process, socket_path, name="share engine", log_path=log_path)
        yield socket_path
    finally:
        stop_server(process, name="share engine", log_path=log_path)


def _call(
    socket_path: str,
    agent: str,
    method: str,
    params: dict[str, Any],
    *,
    write: bool = False,
    scopes: list[str] | None = None,
) -> Any:
    """One request on a connection of its own, as a new sign-in would send it."""
    context = request_context(agent_id=agent, **({"scopes": scopes} if scopes else {}))
    with SyncMedullaClient.connect(
        socket_path=socket_path, auth_secret=SECRET, verified_context=context
    ) as client:
        key = f"share-{uuid.uuid4().hex}" if write else None
        result = client._send(method, params, None, idempotency_key=key)
    if isinstance(result, (bytes, bytearray)):
        return msgpack.unpackb(result, raw=False)
    return result


def _identity(socket_path: str, family: str, op: str, request: dict[str, Any]) -> Any:
    params = {"op": {"family": family, "op": op, "request": request}}
    return _call(
        socket_path, TEST_AGENT_ID, "Identity", params, write=True, scopes=ADMIN
    )


def _seen(socket_path: str, agent: str) -> list[str]:
    """What `agent` sees, twice the same."""
    first, second = (
        [view["name"] for view in _call(socket_path, agent, "ListForeignSources", {})]
        for _ in range(2)
    )
    assert first == second
    return first


def _register(socket_path: str) -> None:
    params = {"name": NAME, "source": SOURCE}
    _call(socket_path, OWNER, "RegisterForeignSource", params, write=True)


def _shares(socket_path: str, method: str, *grantees: str) -> None:
    params = {"name": NAME, "grantees": list(grantees)}
    _call(socket_path, OWNER, method, params, write=True)


def _set_up(socket_path: str) -> None:
    with SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret=SECRET,
        verified_context=bootstrap_context(),
    ) as bootstrap:
        bootstrap.consensus.bootstrap_system_identity(
            agent_id=TEST_AGENT_ID, signer_id=TEST_AGENT_ID, signer_key=TEST_SIGNER_KEY
        )
    _identity(
        socket_path,
        "config",
        "initialize",
        {
            "mode": "local",
            "admin_username": "share-root",
            "admin_password": secrets.token_urlsafe(24),
        },
    )
    register_commons_agents(OWNER, PLAIN, socket_path=socket_path, auth_secret=SECRET)
    commons = [
        {"resource": {"Graph": "__commons__"}, "action": action, "effect": "Allow"}
        for action in ("Read", "Write")
    ]
    role = {"role_id": "commons", "name": "commons", "graph_grants": commons}
    _identity(socket_path, "access", "upsert_role", {**role, "scopes": []})
    person = {"username": "person", "kind": "human", "principal_id": PERSON}
    _identity(socket_path, "user", "create", {**person, "roles": ["commons"]})


def _set_status(socket_path: str, status: str) -> None:
    request = {"principal_id": PERSON, "status": status}
    _identity(socket_path, "user", "set_status", request)


def _refused(socket_path: str, agent: str) -> None:
    with pytest.raises(EngineResponseError, match="SOURCE_NOT_FOUND"):
        _call(socket_path, agent, "GetForeignSource", {"name": QUALIFIED})


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R765")
def test_a_share_lasts_until_it_is_withdrawn(tmp_path) -> None:
    with _engine(tmp_path) as socket_path:
        _set_up(socket_path)
        _register(socket_path)
        assert _seen(socket_path, PERSON) == _seen(socket_path, PLAIN) == []

        # One unknown name refuses the whole share.
        with pytest.raises(EngineResponseError, match="INVALID_ARGUMENT"):
            _shares(socket_path, "ShareForeignSource", PERSON, PLAIN, "svc:nobody")
        assert _seen(socket_path, PERSON) == _seen(socket_path, PLAIN) == []

        _shares(socket_path, "ShareForeignSource", PERSON, PLAIN)
        assert _seen(socket_path, PERSON) == _seen(socket_path, PLAIN) == [QUALIFIED]

        # The audit trail names the grantee and the source.
        page = _identity(socket_path, "config", "audit", {"limit": 200})
        for grantee in (PERSON, PLAIN):
            line = f"foreign source {QUALIFIED} shared with {grantee}"
            assert repr(page).count(line) == 1, page

        # A disabled person uses nothing, and has its shares again when enabled.
        _set_status(socket_path, "disabled")
        with pytest.raises(EngineResponseError):
            _call(socket_path, PERSON, "GetForeignSource", {"name": QUALIFIED})
        _set_status(socket_path, "active")
        assert _seen(socket_path, PERSON) == [QUALIFIED]

    # A registration is kept in memory: the owner registers again after a restart.
    with _engine(tmp_path) as socket_path:
        _register(socket_path)
        assert _seen(socket_path, PERSON) == _seen(socket_path, PLAIN) == [QUALIFIED]
        for grantee in (PERSON, PLAIN):
            _shares(socket_path, "UnshareForeignSource", grantee)
            _refused(socket_path, grantee)
            assert _seen(socket_path, grantee) == []


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R769")
def test_a_source_registered_anew_has_no_earlier_grantee(tmp_path) -> None:
    with _engine(tmp_path) as socket_path:
        _set_up(socket_path)
        _register(socket_path)
        _shares(socket_path, "ShareForeignSource", PERSON, PLAIN)
        assert _seen(socket_path, PERSON) == _seen(socket_path, PLAIN) == [QUALIFIED]
        _call(socket_path, OWNER, "ForeignSourceDetach", {"name": NAME}, write=True)
        _register(socket_path)
        for grantee in (PERSON, PLAIN):
            assert _seen(socket_path, grantee) == []
            _refused(socket_path, grantee)
        _shares(socket_path, "ShareForeignSource", PERSON, PLAIN)

    # Removed while the engine has not loaded the source again: the shares end as well.
    with _engine(tmp_path) as socket_path:
        _call(socket_path, OWNER, "ForeignSourceDetach", {"name": NAME}, write=True)
        _register(socket_path)
        assert _seen(socket_path, PERSON) == _seen(socket_path, PLAIN) == []
