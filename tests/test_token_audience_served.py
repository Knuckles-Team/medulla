"""A token for no audience, or for another one, opens no entry of a running server."""

# spec: MEDULLA-IDENTITY-R001.1
from __future__ import annotations

import base64
import contextlib
import hashlib
import http.client
import json
import secrets
import socket
import struct
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from typing import Any
from urllib.parse import quote

import msgpack
import pytest
from conftest import (
    NAMED_ACTIONS,
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    _start_engine,
    bootstrap_context,
    request_context,
    server_timeout,
    stop_server,
    wait_for_server,
)

from medulla.client import SyncMedullaClient

SECRET = "test-medulla-secret"  # sanitizer:ignore — test-only value
ISSUER, AUDIENCE = "https://identity.example.test/realm", "this-engine"
KEY_ID = "test-key"
# No test here speaks to the shared engine of the session.
pytestmark = pytest.mark.no_engine
#: What a token says of its audience, and whether the server may accept it.
AUDIENCES: dict[str, tuple[Any, bool]] = {
    "right": (AUDIENCE, True),
    "right beside others": (["another-engine", AUDIENCE], True),
    "none": (None, False),
    "empty": ("", False),
    "empty list": ([], False),
    "another": ("another-engine", False),
}


def _prime() -> int:
    while True:
        n = secrets.randbits(1024) | (3 << 1022) | 1
        if n % 65537 == 1 or any(n % p == 0 for p in (3, 5, 7, 11, 13, 17, 19, 23)):
            continue
        if all(pow(secrets.randbelow(n - 3) + 2, n - 1, n) == 1 for _ in range(12)):
            return n


def _b64(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


class _Issuer:
    """A key pair made for this run, its public key served over loopback HTTP."""

    def __init__(self) -> None:
        p, q = _prime(), _prime()
        self.n, self.d = p * q, pow(65537, -1, (p - 1) * (q - 1))
        key = {"kty": "RSA", "kid": KEY_ID, "use": "sig", "alg": "RS256"}
        key |= {"n": _b64(self.n.to_bytes(256, "big")), "e": "AQAB"}
        document = json.dumps({"keys": [key]}).encode()

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                self.send_response(200)
                self.send_header("content-length", str(len(document)))
                self.end_headers()
                self.wfile.write(document)

            def log_message(self, *_: Any) -> None:
                pass

        self.server = HTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}/keys"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def token(
        self, audience: Any, *, issuer: str | None = ISSUER, **replaced: Any
    ) -> str:
        claims: dict[str, Any] = {
            "sub": TEST_AGENT_ID,
            "exp": int(time.time()) + 600,
            "tenant_id": TEST_TENANT,
            "roles": ["test"],
            # A context names no scope its token lacks.
            "scope": " ".join(("*", "security:bootstrap", *NAMED_ACTIONS)),
        } | replaced
        if audience is not None:
            claims["aud"] = audience
        if issuer is not None:
            claims["iss"] = issuer
        header = {"alg": "RS256", "typ": "JWT", "kid": KEY_ID}
        signed = ".".join(_b64(json.dumps(part).encode()) for part in (header, claims))
        digest = bytes.fromhex("3031300d060960864801650304020105000420")
        digest += hashlib.sha256(signed.encode()).digest()
        padded = b"\x00\x01" + b"\xff" * (256 - 3 - len(digest)) + b"\x00" + digest
        signature = pow(int.from_bytes(padded, "big"), self.d, self.n)
        return f"{signed}.{_b64(signature.to_bytes(256, 'big'))}"


@pytest.fixture(scope="module")
def issuer():
    made = _Issuer()
    yield made
    made.server.shutdown()
    made.server.server_close()


def _free_ports(count: int) -> list[int]:
    with contextlib.ExitStack() as stack:
        held = [stack.enter_context(socket.socket()) for _ in range(count)]
        for sock in held:
            sock.bind(("127.0.0.1", 0))
        return [sock.getsockname()[1] for sock in held]


class _Server:
    """One running server and the entries that take a token."""

    def __init__(
        self, issuer: _Issuer, socket_path: str, log_path: Path, ports: dict[str, int]
    ):
        self.issuer, self.ports = issuer, ports
        self.socket_path, self.log_path = socket_path, log_path
        self.marker = f"marker{secrets.token_hex(8)}"

    def client(self, token: str, context: dict[str, object]) -> SyncMedullaClient:
        return SyncMedullaClient.connect(
            socket_path=self.socket_path,
            auth_secret=SECRET,
            verified_context={**context, "oidc_token": token},
        )

    def http(self, entry: str, method: str, path: str, token: str, body=None):
        connection = http.client.HTTPConnection(
            "127.0.0.1", self.ports[entry], timeout=30
        )
        try:
            headers = {"Authorization": f"Bearer {token}"}
            connection.request(method, path, body, headers)
            answer = connection.getresponse()
            return answer.status == 200, answer.read()
        finally:
            connection.close()

    def signed(self, token: str, method: str, params: Any) -> dict[str, Any]:
        client = self.client(token, request_context())
        try:
            request = {
                "id": secrets.randbelow(1 << 30) + 1,
                "graph": "__commons__",
                "auth_token": "",
                "method": method,
                "agent_id": TEST_AGENT_ID,
            }
            if params is not None:
                request["params"] = params
            request["auth_token"] = client._client._compute_verified_token(
                request, None
            )
            return request
        finally:
            client.close()

    def native(self, token: str) -> tuple[bool, bytes]:
        client = self.client(token, request_context())
        try:
            return True, repr(client.nodes.properties("probe")).encode()
        except Exception as refused:
            return False, str(refused).encode()
        finally:
            client.close()

    def sqlite(self, token: str) -> tuple[bool, bytes]:
        query = "SELECT id FROM nodes"
        request = self.signed(token, "Sql", {"query": query, "params_msgpack": b""})
        line = {k: request[k] for k in ("id", "graph", "auth_token", "agent_id")}
        line["sql"] = query
        address = ("127.0.0.1", self.ports["SQLITE"])
        with socket.create_connection(address, timeout=30) as stream:
            stream.sendall(json.dumps(line).encode() + b"\n")
            answer = stream.makefile("rb").readline()
        return b'"rows"' in answer, answer

    def bolt(self, token: str) -> tuple[bool, bytes]:
        def pack(value: Any) -> bytes:
            if isinstance(value, dict):
                body = b"".join(pack(k) + pack(v) for k, v in value.items())
                return bytes([0xA0 + len(value)]) + body
            raw = value.encode()
            return b"\xd2" + struct.pack(">I", len(raw)) + raw

        request = msgpack.packb(self.signed(token, "Health", None), use_bin_type=True)
        hello = b"\xb1\x01" + pack(
            {
                "user_agent": "test/1.0",
                "scheme": "epistemic",
                "principal": "test",
                "credentials": request.hex(),
            }
        )
        parts = [hello[i : i + 60000] for i in range(0, len(hello), 60000)]
        framed = b"".join(struct.pack(">H", len(part)) + part for part in parts)
        address = ("127.0.0.1", self.ports["BOLT"])
        with socket.create_connection(address, timeout=30) as stream:
            versions = bytes([0, 0, 4, 4]) + bytes(12)
            stream.sendall(b"\x60\x60\xb0\x17" + versions)
            stream.recv(4, socket.MSG_WAITALL)
            stream.sendall(framed + b"\x00\x00")
            answer = stream.recv(4096)
        return answer[3:4] == b"\x70", answer

    def ask(self, entry: str, token: str) -> tuple[bool, bytes]:
        if entry == "sparql":
            path = "/sparql?query=" + quote("SELECT * WHERE { ?s ?p ?o }")
            return self.http("SPARQL", "GET", path, token)
        if entry == "graph store":
            return self.http("SPARQL", "GET", "/rdf-graphs/service?default", token)
        if entry == "kv cache":
            return self.http("KVCACHE", "GET", "/kv/probe", token)
        return getattr(self, entry)(token)


@pytest.fixture(scope="module")
def server(issuer, tmp_path_factory):
    names = ("SPARQL", "KVCACHE", "BOLT", "SQLITE")
    ports = dict(zip(names, _free_ports(len(names)), strict=True))
    env = {f"MEDULLA_{name}_ADDR": f"127.0.0.1:{port}" for name, port in ports.items()}
    env["MEDULLA_REQUIRE_OIDC"] = "true"
    for surface, keys in (
        ("OIDC", "OIDC"),
        ("SPARQL", "SPARQL"),
        ("KVCACHE", "KVCACHE"),
    ):
        env[f"MEDULLA_{surface}_JWT_ISSUER"] = ISSUER
        env[f"MEDULLA_{surface}_JWT_AUDIENCE"] = AUDIENCE
        env[f"MEDULLA_{keys}_JWKS_URL"] = issuer.url
    directory = tmp_path_factory.mktemp("token-audience")
    process, socket_path, log_path = _start_engine(directory, "audience", env)
    try:
        wait_for_server(process, socket_path, name="audience", log_path=log_path)
        running = _Server(issuer, socket_path, log_path, ports)
        right = issuer.token(AUDIENCE)
        boot = running.client(right, bootstrap_context())
        try:
            boot.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        finally:
            boot.close()
        writer = running.client(right, request_context())
        try:
            writer.nodes.add("probe", {"type": "Probe", "text": running.marker})
            writer.nodes.add(running.marker, {"type": "Probe"})
        finally:
            writer.close()
        body = running.marker.encode()
        running.http("KVCACHE", "PUT", "/kv/probe", right, body)
        yield running
    finally:
        stop_server(process, name="audience", log_path=log_path)


#: Every kind of entry, and whether its answer carries stored data.
ENTRIES = {
    "native": True,
    "sparql": True,
    "graph store": False,
    "kv cache": True,
    "sqlite": True,
    "bolt": False,
}


@pytest.mark.parametrize("entry", ENTRIES)
@pytest.mark.parametrize("audience", AUDIENCES)
def test_an_entry_opens_only_for_its_own_audience(server, entry, audience):
    named, accepted = AUDIENCES[audience]
    opened, answer = server.ask(entry, server.issuer.token(named))
    assert opened is accepted, answer
    if not accepted:
        assert server.marker.encode() not in answer
    elif ENTRIES[entry]:
        assert server.marker.encode() in answer


@pytest.mark.parametrize("entry", ENTRIES)
def test_an_entry_refuses_a_token_without_an_issuer(server, entry):
    token = server.issuer.token(AUDIENCE, issuer=None)
    opened, answer = server.ask(entry, token)
    assert not opened, answer
    assert server.marker.encode() not in answer


def test_the_log_names_the_reason_and_never_the_token(server):
    token = server.issuer.token(None)
    assert not server.ask("sparql", token)[0]
    log = server.log_path.read_text(errors="replace")
    assert "the token names no audience" in log
    assert not any(part in log for part in token.split("."))


@pytest.mark.parametrize("surface", ["OIDC", "SPARQL", "KVCACHE"])
@pytest.mark.parametrize("empty", ["ISSUER", "AUDIENCE"])
def test_a_server_with_keys_but_an_empty_setting_does_not_start(
    tmp_path, surface, empty
):
    settings = {
        f"MEDULLA_{surface}_JWT_ISSUER": ISSUER,
        f"MEDULLA_{surface}_JWT_AUDIENCE": AUDIENCE,
        f"MEDULLA_{surface}_JWKS_URL": "http://127.0.0.1:9/keys",
        "OIDC_ISSUER": "",
        "OIDC_AUDIENCE": "",
    }
    settings[f"MEDULLA_{surface}_JWT_{empty}"] = ""
    process, _, log_path = _start_engine(tmp_path, "refused", settings)
    try:
        process.wait(timeout=server_timeout())
    finally:
        process.kill()
        process.wait()
    assert process.returncode != 0
    assert f"MEDULLA_{surface}_JWT_{empty}" in log_path.read_text(errors="replace")
