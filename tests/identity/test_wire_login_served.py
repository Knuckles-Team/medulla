"""Served wire logins (MEDULLA-ENGINE-PARITY-R007.4).

Grant and revoke ride the served ``Identity`` method as the ``wire_login`` op family.
The test starts its own engine with a loopback pgwire listener and
``wire_login.cache_ttl_s`` set to 1 second, grants a password login, logs in as it over
pgwire, refuses a regrant to another principal, revokes the login, and asserts the next
login after the cache window is refused. Nothing is mocked; Python sends authenticated
RPCs and a real ``psycopg`` connection.

Run against a prebuilt full binary with ``MEDULLA_TEST_BINARY``; the module never
builds.
"""

from __future__ import annotations

import hashlib
import json
import os
import secrets
import select
import socket
import time
import uuid
from http.server import BaseHTTPRequestHandler, HTTPServer
from threading import Thread

import psycopg
import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    bootstrap_context,
    find_server_binary,
    register_commons_agents,
    request_context,
    server_timeout,
    spawn_server,
    stop_server,
    strict_server_env,
    wait_for_server,
)

from medulla.client import EngineResponseError, SyncMedullaClient

SECRET = secrets.token_hex(32)
ADMIN_SCOPES = [
    "identity:admin",
    "identity:read",
    "identity:authenticate",
    "security:check",
]
# The SCRAM iteration count the pgwire listener checks a proof against.
SCRAM_ITERATIONS = 4096
CACHE_TTL_S = 1


def _free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


# The address the engine under test may read rows from.
ROWS_PORT = _free_port()


def _password_verifier(password: str) -> str:
    """The stored form of a password login: ``<salt hex>:<salted password hex>``."""
    salt = os.urandom(16)
    salted = hashlib.pbkdf2_hmac("sha256", password.encode(), salt, SCRAM_ITERATIONS)
    return f"{salt.hex()}:{salted.hex()}"


def _identity(client: SyncMedullaClient, op: dict) -> object:
    return client._send(
        "Identity", {"op": op}, None, idempotency_key=f"wire-login-{uuid.uuid4().hex}"
    )


def _directory(
    client: SyncMedullaClient, family: str, op: str, request: dict
) -> object:
    return _identity(client, {"family": family, "op": op, "request": request})


def _wire_login(client: SyncMedullaClient, op: str, request: dict) -> object:
    return _directory(client, "wire_login", op, request)


def _value(reply: object) -> dict:
    """The payload of an ``IdentityReply`` (``{"kind": ..., "value": ...}``)."""
    assert isinstance(reply, dict), reply
    return reply.get("value", reply)


@pytest.fixture(scope="module")
def engine(tmp_path_factory):
    """One engine with a loopback pgwire listener and a 1 second wire-login cache."""
    binary = find_server_binary()
    assert binary, (
        "supply a prebuilt full MEDULLA_TEST_BINARY; no cold build is attempted"
    )
    runtime = tmp_path_factory.mktemp("wire-login")
    socket_path = str(runtime / "engine.sock")
    persist = runtime / "persist"
    persist.mkdir()
    log_path = runtime / "engine.log"
    pg_port = _free_port()
    env = strict_server_env(
        str(runtime / "security"), auth_secret=SECRET, persist_dir=str(persist)
    )
    env.update(
        MEDULLA_ENCRYPTION_KEY="wire-login-test-encryption-key",
        MEDULLA_PGWIRE_ADDR=f"127.0.0.1:{pg_port}",
        MEDULLA_WIRE_LOGIN_CACHE_TTL_S=str(CACHE_TTL_S),
        MEDULLA_UQL_TEXT_EMBEDDER="hash",
        MEDULLA_FEDERATION_ALLOW=f"127.0.0.1:{ROWS_PORT}",
    )
    process = spawn_server(
        [binary, "--socket-path", socket_path],
        env={**os.environ, **env},
        log_path=log_path,
    )
    try:
        wait_for_server(
            process, socket_path, name="wire login engine", log_path=log_path
        )
        with SyncMedullaClient.connect(
            socket_path=socket_path,
            auth_secret=SECRET,
            verified_context=bootstrap_context(),
        ) as bootstrap:
            bootstrap.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        with SyncMedullaClient.connect(
            socket_path=socket_path,
            auth_secret=SECRET,
            verified_context=request_context(scopes=ADMIN_SCOPES),
            timeout=server_timeout(),
        ) as admin:
            _identity(
                admin,
                {
                    "family": "config",
                    "op": "initialize",
                    "request": {
                        "mode": "local",
                        "admin_username": "wire-login-root",
                        "admin_password": "correct horse battery staple",
                    },
                },
            )
            yield admin, pg_port, socket_path
    finally:
        stop_server(process, name="wire login engine", log_path=log_path)


def _login(port: int, login: str, password: str) -> object:
    with psycopg.connect(
        host="127.0.0.1",
        port=port,
        user=login,
        password=password,
        dbname="__commons__",
        connect_timeout=10,
    ) as connection:
        return connection.execute("SELECT 1").fetchone()


@pytest.mark.spec("MEDULLA-ENGINE-PARITY-R007.4")
def test_grant_login_revoke(engine) -> None:
    admin, port, _ = engine
    tag = uuid.uuid4().hex[:8]
    login = f"bi-{tag}"
    password = secrets.token_hex(16)
    grant = {
        "login": login,
        "kind": "Password",
        "verifier": _password_verifier(password),
        "principal": TEST_AGENT_ID,
    }

    granted = _value(_wire_login(admin, "grant", grant))
    assert granted["login"] == login
    assert granted["kind"] == "Password"
    assert granted["principal"] == TEST_AGENT_ID
    assert granted["tenant"] == request_context()["tenant"]
    assert "verifier" not in granted, "the verifier never leaves the store"

    # An identical grant replays the stored record unchanged.
    assert _value(_wire_login(admin, "grant", grant)) == granted

    assert _login(port, login, password) == (1,)

    with pytest.raises(EngineResponseError) as exists:
        _wire_login(admin, "grant", {**grant, "principal": f"{TEST_AGENT_ID}-other"})
    assert "WIRE_LOGIN_EXISTS" in str(exists.value)

    with pytest.raises(EngineResponseError) as malformed:
        _wire_login(
            admin, "grant", {**grant, "login": f"bad-{tag}", "verifier": "nope"}
        )
    assert "IDENTITY_INVALID" in str(malformed.value)

    revoked = _value(_wire_login(admin, "revoke", {"login": login}))
    assert revoked["login"] == login
    # A revoke of a revoked login returns the stored record unchanged.
    assert _value(_wire_login(admin, "revoke", {"login": login})) == revoked

    time.sleep(CACHE_TTL_S + 0.5)
    with pytest.raises(psycopg.OperationalError) as refused:
        _login(port, login, password)
    assert refused.value.sqlstate in (None, "28000", "28P01"), refused.value
    assert "INVALID_LOGIN" in str(refused.value) or "authentication failed" in str(
        refused.value
    )

    with pytest.raises(EngineResponseError) as unknown:
        _wire_login(admin, "revoke", {"login": f"never-{tag}"})
    assert "WIRE_LOGIN_UNKNOWN" in str(unknown.value)


@pytest.mark.spec("MEDULLA-IDENTITY-R943")
@pytest.mark.parametrize("autocommit", [True, False], ids=["statements", "transaction"])
def test_an_open_sql_session_follows_a_changed_right(engine, autocommit: bool) -> None:
    """The session stays open, the statement stays the same, and nothing is written."""
    admin, port, socket_path = engine
    word = f"w{uuid.uuid4().hex}"
    person, password = f"usr:sql-{word}", secrets.token_hex(16)
    register_commons_agents(person, socket_path=socket_path, auth_secret=SECRET)
    _wire_login(
        admin,
        "grant",
        {
            "login": word,
            "kind": "Password",
            "verifier": _password_verifier(password),
            "principal": person,
        },
    )
    with (
        SyncMedullaClient.connect(
            socket_path=socket_path,
            auth_secret=SECRET,
            verified_context=request_context(),
            timeout=server_timeout(),
        ) as system,
        psycopg.connect(
            host="127.0.0.1",
            port=port,
            user=word,
            password=password,
            dbname="__commons__",
            connect_timeout=10,
            autocommit=autocommit,
        ) as session,
    ):
        system.nodes.add(
            f"row-{word}",
            {
                "type": "SqlSessionNote",
                "word": word,
                "_owner_id": "usr:elsewhere",
                "_shared_scope": "private",
                "_grants": "team:sql-blue",
            },
        )

        # Open by its row, and kept by the principal it belongs to: no answer names it.
        system.nodes.add(
            f"unit-{word}",
            {
                "type": "KnowledgeUnit",
                "word": word,
                "owner": f"usr:else-{word}",
                "owner_tenant": request_context()["tenant"],
                "version": 1,
                "share_scope": "private",
                "_shared_scope": "org",
            },
        )

        def told() -> bool:
            # By id: SQL knows no column that no row of the reader has.
            ids = f"'row-{word}', 'unit-{word}'"
            query = f"SELECT id FROM nodes WHERE id IN ({ids})"
            rows = [session.execute(query).fetchall() for _ in range(2)]
            assert rows[0] == rows[1]
            return rows[0] == [(f"row-{word}",)]

        for _ in range(2):
            for teams in (["sql-blue"], []):
                system.consensus.register_identity(
                    person,
                    "Agent",
                    teams,
                    ["commons-access"],
                    signer_id=TEST_AGENT_ID,
                    signer_key=TEST_SIGNER_KEY,
                )
                assert told() is bool(teams)


def _connect(port: int, login: str, password: str, autocommit: bool):
    return psycopg.connect(
        host="127.0.0.1",
        port=port,
        user=login,
        password=password,
        dbname="__commons__",
        connect_timeout=10,
        autocommit=autocommit,
    )


@pytest.mark.spec("MEDULLA-IDENTITY-R789.1")
@pytest.mark.parametrize("own_name", [True, False], ids=["own name", "other name"])
@pytest.mark.parametrize("ends", ["revoked", "disabled"])
def test_an_open_sql_session_ends_with_its_login(
    engine, own_name: bool, ends: str
) -> None:
    """Three sessions of one login: one asks again, one has a write open, one waits."""
    admin, port, socket_path = engine
    word = f"w{uuid.uuid4().hex}"
    person, password = f"usr:{word}", secrets.token_hex(16)
    login = person if own_name else word
    # The person is of the engine's own directory: an administrator can disable it.
    reach = [
        {"resource": {"Graph": "__commons__"}, "action": action, "effect": "Allow"}
        for action in ("Read", "Write")
    ]
    role = {"role_id": word, "name": word, "scopes": [], "graph_grants": reach}
    _directory(admin, "access", "upsert_role", role)
    member = {"principal_id": person, "username": word, "kind": "service"}
    _directory(admin, "user", "create", {**member, "roles": [word]})
    grant = {
        "login": login,
        "kind": "Password",
        "verifier": _password_verifier(password),
        "principal": person,
    }
    _wire_login(admin, "grant", grant)
    with (
        SyncMedullaClient.connect(
            socket_path=socket_path,
            auth_secret=SECRET,
            verified_context=request_context(),
            timeout=server_timeout(),
        ) as system,
        _connect(port, login, password, True) as asks,
        _connect(port, login, password, False) as writes,
        _connect(port, login, password, True) as waits,
    ):
        for session in (asks, waits):
            assert session.execute("SELECT 1").fetchone() == (1,)
        writes.execute(f"INSERT INTO nodes (id, type) VALUES ('{word}', 'Note')")

        if ends == "revoked":
            _wire_login(admin, "revoke", {"login": login})
        else:
            gone = {"principal_id": person, "status": "disabled"}
            _directory(admin, "user", "set_status", gone)
        for statement in (lambda: asks.execute("SELECT 1"), writes.commit):
            with pytest.raises(psycopg.Error) as refused:
                statement()
            assert "SESSION_REVOKED" in str(refused.value), refused.value
            assert refused.value.sqlstate == "28000"
        for session in (asks, writes):
            session.close()
        # The third one sends nothing: the engine ends it, with the reason.
        told, _, _ = select.select([waits.fileno()], [], [], CACHE_TTL_S + 10)
        assert told, "the engine keeps a session whose login has ended"
        with pytest.raises(psycopg.Error) as closed:
            waits.execute("SELECT 1")
        waits.close()
        assert "SESSION_REVOKED" in str(closed.value), closed.value
        assert waits.closed
        assert not system.nodes.has(word), "a write of an ended login is stored"


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R942")
def test_a_source_written_into_a_wire_query_needs_the_right(engine) -> None:
    admin, port, _ = engine
    connections: list[str] = []

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            connections.append(self.path)
            payload = json.dumps({"data": [{"id": "wire-1"}]}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

        def log_message(self, *args: object) -> None:
            return

    def read(scopes: list[str]) -> list[tuple]:
        login = f"rows-{uuid.uuid4().hex[:8]}"
        password = secrets.token_hex(16)
        _wire_login(
            admin,
            "grant",
            {
                "login": login,
                "kind": "Password",
                "verifier": _password_verifier(password),
                "principal": TEST_AGENT_ID,
                "scopes": scopes,
            },
        )
        with psycopg.connect(
            host="127.0.0.1",
            port=port,
            user=login,
            password=password,
            dbname="__commons__",
            connect_timeout=10,
        ) as connection:
            url = f"http://127.0.0.1:{ROWS_PORT}/rows"
            return connection.execute(
                f"UQL FOREIGN HTTP '{url}' PATH 'data' ID 'id'"
            ).fetchall()

    server = HTTPServer(("127.0.0.1", ROWS_PORT), Handler)
    thread = Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        with pytest.raises(psycopg.Error) as refused:
            read(["kg:read", "kg:write"])
        assert "INLINE_SOURCE_FORBIDDEN" in str(refused.value)
        assert connections == []
        # No login over the wire is given the right, so none reads such a source.
        with pytest.raises(EngineResponseError) as administrative:
            read(["kg:read", "kg:write", "federation:admin"])
        assert administrative.value.code == "IDENTITY_CLASS_VIOLATION"
        assert connections == []
    finally:
        server.shutdown()
        server.server_close()
        thread.join()
