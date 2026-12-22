"""How the engine connects to an external SQL source (MEDULLA-FEDERATED-QUERY-R043.1).

Stand-in PostgreSQL and MySQL servers on loopback present a valid certificate, one for
another name, one of an unknown authority, or no TLS at all. They record whether a login
reached them: a refused server must receive none. No container or database is needed.
"""

from __future__ import annotations

import socket
import ssl
import struct
import subprocess
import threading
import uuid
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import pytest

from medulla.client import EngineResponseError
from medulla.generated.models import HealthReport

REFUSED = "SOURCE_TLS_REQUIRED"
PASSWORD = "stand-in-word"  # sanitizer:ignore - test-only value
SSL_REQUEST = struct.pack(">II", 8, 80877103)
CLIENT_SSL = 0x800
# LONG_PASSWORD, CONNECT_WITH_DB, PROTOCOL_41, TRANSACTIONS, SECURE_CONNECTION and
# PLUGIN_AUTH.
MYSQL_CAPABILITIES = 0x1 | 0x8 | 0x200 | 0x2000 | 0x8000 | 0x80000


def _free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return int(probe.getsockname()[1])


SERVERS = [
    (kind, case)
    for kind in ("postgres", "mysql")
    for case in (
        "valid",
        "other_name",
        "host_other_name",
        "unknown_authority",
        "no_tls",
    )
]
PORTS = {server: _free_port() for server in SERVERS}


def _openssl(folder: Path, *args: str) -> None:
    subprocess.run(["openssl", *args], cwd=folder, check=True, capture_output=True)


def _authority(folder: Path, name: str) -> None:
    _openssl(
        folder,
        *("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2"),
        *("-subj", f"/CN={name}", "-keyout", f"{name}.key", "-out", f"{name}.pem"),
        *("-addext", "basicConstraints=critical,CA:TRUE"),
        *("-addext", "keyUsage=critical,keyCertSign,cRLSign"),
    )


def _certificate(folder: Path, name: str, authority: str, subject: str) -> None:
    _openssl(
        folder,
        *("req", "-newkey", "rsa:2048", "-nodes", "-subj", f"/CN={name}"),
        *("-keyout", f"{name}.key", "-out", f"{name}.csr"),
    )
    (folder / f"{name}.ext").write_text(
        f"subjectAltName={subject}\nbasicConstraints=CA:FALSE\n"
        "extendedKeyUsage=serverAuth\n"
    )
    _openssl(
        folder,
        *("x509", "-req", "-days", "2", "-in", f"{name}.csr", "-out", f"{name}.pem"),
        *("-CA", f"{authority}.pem", "-CAkey", f"{authority}.key", "-CAcreateserial"),
        *("-extfile", f"{name}.ext"),
    )


@pytest.fixture(scope="module")
def certificates(tmp_path_factory: pytest.TempPathFactory) -> Path:
    folder = tmp_path_factory.mktemp("sql-certificates")
    _authority(folder, "known")
    _authority(folder, "unknown")
    _authority(folder, "host")
    _certificate(folder, "valid", "known", "IP:127.0.0.1")
    _certificate(folder, "other_name", "known", "DNS:other.example.invalid")
    _certificate(folder, "host_other_name", "host", "DNS:other.example.invalid")
    _certificate(folder, "unknown_authority", "unknown", "IP:127.0.0.1")
    return folder


@pytest.fixture(scope="module")
def engine_env(certificates: Path) -> dict[str, str]:
    return {
        "MEDULLA_FEDERATION_ALLOW": ",".join(
            f"127.0.0.1:{port}" for port in PORTS.values()
        ),
        "MEDULLA_FOREIGN_SQL_ALLOWED_ROOTS": str(certificates),
        # The authorities that the host of the engine trusts.
        "SSL_CERT_FILE": str(certificates / "host.pem"),
    }


def _exactly(connection: socket.socket, size: int) -> bytes:
    data = b""
    while len(data) < size:
        part = connection.recv(size - len(data))
        if not part:
            raise ConnectionError("closed")
        data += part
    return data


def _mysql_greeting(tls: bool) -> bytes:
    capabilities = MYSQL_CAPABILITIES | (CLIENT_SSL if tls else 0)
    body = (
        b"\x0a8.0.36\0"
        + struct.pack("<I", 7)
        + b"saltsalt\0"
        + struct.pack("<H", capabilities & 0xFFFF)
        + struct.pack("<BH", 45, 2)
        + struct.pack("<H", capabilities >> 16)
        + bytes([21])
        + bytes(10)
        + b"saltsaltsalt\0"
        + b"mysql_native_password\0"
    )
    return struct.pack("<I", len(body))[:3] + b"\0" + body


class StandIn:
    """One server that takes connections up to the login and then closes them."""

    def __init__(self, kind: str, case: str, folder: Path) -> None:
        self.kind = kind
        self.logins: list[bytes] = []
        self.connections = 0
        self.context: ssl.SSLContext | None = None
        if case != "no_tls":
            self.context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            self.context.load_cert_chain(folder / f"{case}.pem", folder / f"{case}.key")
        self.listener = socket.create_server(("127.0.0.1", PORTS[(kind, case)]))
        self.thread = threading.Thread(target=self._serve, daemon=True)
        self.thread.start()

    def _serve(self) -> None:
        while True:
            try:
                connection, _ = self.listener.accept()
            except OSError:
                return
            self.connections += 1
            connection.settimeout(10)
            try:
                self._take(connection)
            except OSError:
                pass  # a client that refuses the certificate closes the connection
            finally:
                connection.close()

    def _take(self, connection: socket.socket) -> None:
        if self.kind == "postgres":
            first = _exactly(connection, 8)
            if first != SSL_REQUEST:
                self.logins.append(first)
                return
            connection.sendall(b"S" if self.context else b"N")
        else:
            connection.sendall(_mysql_greeting(self.context is not None))
            if self.context is not None:
                head = _exactly(connection, 4)
                request = _exactly(connection, int.from_bytes(head[:3], "little"))
                if not struct.unpack("<I", request[:4])[0] & CLIENT_SSL:
                    self.logins.append(request)
                    return
        if self.context is None:
            login = connection.recv(4096)
            if login:
                self.logins.append(login)
            return
        with self.context.wrap_socket(connection, server_side=True) as secured:
            login = secured.recv(4096)
            if login:
                self.logins.append(login)


@pytest.fixture(scope="module")
def stand_ins(certificates: Path) -> Iterator[dict[tuple[str, str], StandIn]]:
    servers = {key: StandIn(*key, certificates) for key in SERVERS}
    yield servers
    for server in servers.values():
        server.listener.close()


def _dsn(kind: str, case: str, query: str) -> str:
    scheme = "postgres" if kind == "postgres" else "mysql"
    address = f"127.0.0.1:{PORTS[(kind, case)]}"
    return f"{scheme}://reader:{PASSWORD}@{address}/sales{query}"


def _register(client: Any, dsn: str) -> tuple[str, str]:
    """Register one source; the answer is its name and the text of the refusal."""
    name = f"sql-{uuid.uuid4().hex[:8]}"
    source = {
        "Sql": {
            "dsn": dsn,
            "query": "SELECT id FROM orders",
            "id_field": "id",
            "columns": [],
        }
    }
    # A stand-in holds no catalog, so also an accepted connection ends in a refusal.
    with pytest.raises(EngineResponseError) as refused:
        client.query.register_foreign_source(name, source)
    return name, str(refused.value)


def _authority_file(kind: str, folder: Path) -> str:
    name = "sslrootcert" if kind == "postgres" else "ssl-ca"
    return f"{name}={folder / 'known.pem'}"


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R043.1")
@pytest.mark.parametrize("kind", ["postgres", "mysql"])
def test_the_certificate_is_checked_by_default(
    kind: str,
    clean_graph: Any,
    stand_ins: dict[tuple[str, str], StandIn],
    certificates: Path,
) -> None:
    authority = _authority_file(kind, certificates)

    valid = stand_ins[(kind, "valid")]
    _, answer = _register(clean_graph, _dsn(kind, "valid", f"?{authority}"))
    assert REFUSED not in answer, answer
    assert valid.logins, "a server with a valid certificate receives the login"

    for case in ("other_name", "unknown_authority", "no_tls"):
        server = stand_ins[(kind, case)]
        name, answer = _register(clean_graph, _dsn(kind, case, f"?{authority}"))
        assert REFUSED in answer and name in answer, (case, answer)
        assert "sslmode" in answer and "sslrootcert" in answer, (case, answer)
        assert PASSWORD not in answer and "127.0.0.1" not in answer, (case, answer)
        assert server.connections and not server.logins, case

    # Without the file of the authority its certificate is unknown to the host.
    before = len(valid.logins)
    _, answer = _register(clean_graph, _dsn(kind, "valid", ""))
    assert REFUSED in answer, answer
    assert len(valid.logins) == before

    # An authority of the host is trusted, but only for the name of the server.
    server = stand_ins[(kind, "host_other_name")]
    _, answer = _register(clean_graph, _dsn(kind, "host_other_name", ""))
    assert REFUSED in answer, answer
    assert server.connections and not server.logins

    # The engine goes on. A refused registration is no source, so nothing is counted,
    # and a strict client reads the report.
    health = clean_graph.health()
    HealthReport.model_validate(health)
    names = [entry["name"] for entry in health["readiness"].get("warmups", [])]
    assert "foreign_sources" not in names, health["readiness"]


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R043.1")
@pytest.mark.parametrize(
    ("kind", "encrypted", "plain", "falls_back"),
    [
        ("postgres", "sslmode=require", "sslmode=disable", "sslmode=prefer"),
        ("mysql", "ssl-mode=REQUIRED", "ssl-mode=DISABLED", "ssl-mode=PREFERRED"),
    ],
)
def test_a_weaker_mode_is_a_word_of_the_source(
    kind: str,
    encrypted: str,
    plain: str,
    falls_back: str,
    clean_graph: Any,
    stand_ins: dict[tuple[str, str], StandIn],
) -> None:
    unchecked = stand_ins[(kind, "unknown_authority")]
    before = len(unchecked.logins)
    _, answer = _register(clean_graph, _dsn(kind, "unknown_authority", f"?{encrypted}"))
    assert REFUSED not in answer, answer
    assert len(unchecked.logins) > before

    open_server = stand_ins[(kind, "no_tls")]
    before = len(open_server.logins)
    _, answer = _register(clean_graph, _dsn(kind, "no_tls", f"?{encrypted}"))
    assert REFUSED in answer, answer
    assert len(open_server.logins) == before
    _, answer = _register(clean_graph, _dsn(kind, "no_tls", f"?{plain}"))
    assert REFUSED not in answer, answer
    assert len(open_server.logins) > before

    seen = open_server.connections
    name, answer = _register(clean_graph, _dsn(kind, "no_tls", f"?{falls_back}"))
    assert REFUSED in answer and name in answer, answer
    assert open_server.connections == seen, "refused before any connection"
