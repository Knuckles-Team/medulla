"""MEDULLA-FEDERATED-QUERY-R750 served acceptance: any absolute IRI names a graph, one
connection addresses several graphs, and the native transport secures them.

One engine listens on native TCP with TLS and a required client certificate. Over
one mutual-TLS connection the test creates, writes and reads graphs whose names hold
``#`` and percent-encoded bytes, changing graph only through the per-call ``graph``
argument of each request; then it shows a wrong TLS server name and a missing client
certificate are refused.
"""

from __future__ import annotations

import asyncio
import json
import os
import socket
import ssl
import subprocess
from pathlib import Path

import pytest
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

from medulla.client import MedullaClient, SyncMedullaClient
from medulla.generated import graph as _graph_ops
from medulla.generated import reasoning as _reasoning_ops

RDF_WRITE_EVENT = "rdf_graph_write"
AUTH_SECRET = "test-medulla-secret"  # sanitizer:ignore — test-only value
SERVER_NAME = "medulla.test"

# A graph name is an absolute IRI compared as the exact string: the fragment and the
# percent-encoded space are part of the name, never decoded or stripped.
FRAGMENT_GRAPH = "https://example.test/g#frag%20one"
SECOND_GRAPH = "https://example.test/g#frag%20two"
QUERY_GRAPH = "https://example.test/h?x=1&y=%2F#part"
USERINFO_GRAPH = "https://user@example.test/g@1#a@b"
TRAVERSAL_GRAPHS = (
    "../escape",
    "/etc/passwd",
    "https://example.test/../../etc/passwd",
    "file:///etc/passwd",
)
CONFINED_GRAPH = "https://example.test/%2e%2e/%2e%2e/etc/passwd"

SELECT_ALL = "SELECT ?s ?p ?o WHERE { ?s ?p ?o }"


def _openssl(*args: str, cwd: Path) -> None:
    subprocess.run(["openssl", *args], cwd=cwd, check=True, capture_output=True)


def _issue_certificates(directory: Path) -> None:
    """A CA, a server certificate for SERVER_NAME and a client certificate, all new.

    The CA carries ``basicConstraints`` and ``keyUsage``: a current OpenSSL refuses
    a trust anchor that signs a chain without the certificate-sign key usage, so a
    bare self-signed CA makes the mutual-TLS handshake fail certificate verification
    before the engine is ever reached.
    """
    _openssl(
        *("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2"),
        *("-subj", "/CN=gap-test-ca", "-keyout", "ca.key", "-out", "ca.pem"),
        *("-addext", "basicConstraints=critical,CA:TRUE"),
        *("-addext", "keyUsage=critical,keyCertSign,cRLSign"),
        cwd=directory,
    )
    for name, usage, subject in (
        ("server", "serverAuth", SERVER_NAME),
        ("client", "clientAuth", "gap-test-client"),
    ):
        (directory / f"{name}.ext").write_text(
            f"subjectAltName=DNS:{subject}\nextendedKeyUsage={usage}\n"
        )
        _openssl(
            *("req", "-newkey", "rsa:2048", "-nodes", "-subj", f"/CN={subject}"),
            *("-keyout", f"{name}.key", "-out", f"{name}.csr"),
            cwd=directory,
        )
        _openssl(
            *("x509", "-req", "-in", f"{name}.csr", "-CA", "ca.pem"),
            *("-CAkey", "ca.key", "-CAcreateserial", "-days", "2"),
            *("-extfile", f"{name}.ext", "-out", f"{name}.pem"),
            cwd=directory,
        )
        os.chmod(directory / f"{name}.key", 0o600)


def _free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def _client_context(directory: Path, *, with_certificate: bool) -> ssl.SSLContext:
    context = ssl.create_default_context(cafile=str(directory / "ca.pem"))
    if with_certificate:
        context.load_cert_chain(directory / "client.pem", directory / "client.key")
    return context


def _rows(result) -> set[tuple[str, str, str]]:
    return {tuple(cell.value for cell in row) for row in result.rows}


async def _connect(port: int, directory: Path, *, name: str, certificate: bool):
    return await MedullaClient.connect(
        tcp_addr=f"127.0.0.1:{port}",
        auth_secret=AUTH_SECRET,
        verified_context=request_context(),
        tls=_client_context(directory, with_certificate=certificate),
        tls_server_hostname=name,
        connect_timeout=15.0,
    )


async def _write(client, graph: str, body: str) -> None:
    envelope = json.dumps(
        {"media_type": "application/n-triples", "mode": "replace", "body": body}
    )
    await _graph_ops.send_apply_mutation(
        client, {"event_type": RDF_WRITE_EVENT, "query": envelope}, graph=graph
    )


async def _select(client, graph: str):
    sent = await _reasoning_ops.send_sparql(
        client,
        {"query": SELECT_ALL, "base_iri": "", "type_convention": ""},
        graph=graph,
    )
    return _reasoning_ops.decode_sparql(sent)


async def _refusal(call) -> str | None:
    """The refusal text of an awaited call, or None when it succeeded."""
    try:
        await call
    except Exception as error:  # the refusal is what the caller asserts on
        return f"{type(error).__name__}: {error}"
    return None


async def _prove(port: int, directory: Path) -> None:
    triple_a = '<https://example.test/s> <https://example.test/p> "in fragment graph" .'
    triple_b = '<https://example.test/s> <https://example.test/p> "in second graph" .'
    triple_q = '<https://example.test/s> <https://example.test/p> "in query graph" .'
    triple_u = '<https://example.test/s> <https://example.test/p> "in userinfo graph" .'

    client = await _connect(port, directory, name=SERVER_NAME, certificate=True)
    try:
        # Statement 1: a name with a fragment and a percent-encoded byte is created,
        # written and read by that exact string.
        graphs = (FRAGMENT_GRAPH, SECOND_GRAPH, QUERY_GRAPH, USERINFO_GRAPH)
        for graph in graphs:
            await client.tenants.create(graph, "Global")
        listed = {entry["name"] for entry in await client.tenants.list()}
        assert set(graphs) <= listed

        # Statement 2: one connection writes graph A and then graph B (and a third)
        # through the per-call graph argument, never reconnecting.
        await _write(client, FRAGMENT_GRAPH, triple_a)
        await _write(client, SECOND_GRAPH, triple_b)
        await _write(client, QUERY_GRAPH, triple_q)
        await _write(client, USERINFO_GRAPH, triple_u)

        def literal(rows):
            return {row[2] for row in rows}

        assert literal(_rows(await _select(client, FRAGMENT_GRAPH))) == {
            "in fragment graph"
        }
        assert literal(_rows(await _select(client, SECOND_GRAPH))) == {
            "in second graph"
        }
        assert literal(_rows(await _select(client, QUERY_GRAPH))) == {"in query graph"}
        assert literal(_rows(await _select(client, USERINFO_GRAPH))) == {
            "in userinfo graph"
        }
        # A name that is a path is refused outright; a percent-encoded dot segment is
        # an ordinary IRI name, kept as written and stored under an encoded key, so it
        # can never reach a file outside the store.
        for graph in TRAVERSAL_GRAPHS:
            assert await _refusal(client.tenants.create(graph, "Global")) is not None
        await client.tenants.create(CONFINED_GRAPH, "Global")
        await _write(client, CONFINED_GRAPH, triple_a)
        assert literal(_rows(await _select(client, CONFINED_GRAPH))) == {
            "in fragment graph"
        }
        # The encoded and the decoded spellings are different names: the decoded one
        # does not exist, so a name is never normalized into another.
        decoded = FRAGMENT_GRAPH.replace("%20", " ")
        refusal = await _refusal(_select(client, decoded))
        assert refusal is not None and "not found" in refusal.lower()
    finally:
        await client.close()

    # Statement 3a: a wrong TLS server name is refused, the right one succeeds above.
    wrong_name = _connect(port, directory, name="wrong.test", certificate=True)
    refusal = await _refusal(wrong_name)
    assert refusal is not None and "certificate" in refusal.lower(), refusal

    # Statement 3b: the server holds a client CA, so a client with no certificate is
    # refused; the handshake may complete and the first request then fails.
    async def without_certificate() -> None:
        bare = await _connect(port, directory, name=SERVER_NAME, certificate=False)
        try:
            await bare.ping()
        finally:
            await bare.close()

    assert await _refusal(without_certificate()) is not None


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R750")
def test_fragment_and_percent_encoded_graph_names_and_mutual_tls_hold(tmp_path):
    """Verifies MEDULLA-FEDERATED-QUERY-R750: graph names with ``#`` and
    percent-encoding, several graphs per connection, TLS server-name checking and
    required client certificates, all on one TLS server."""
    binary = find_server_binary()
    assert binary, "no medulla-server binary is available"
    certs = tmp_path / "certs"
    certs.mkdir()
    _issue_certificates(certs)
    runtime = tmp_path / "runtime"
    persist = runtime / "persist"
    persist.mkdir(parents=True)
    socket_path = str(runtime / "engine.sock")
    log_path = runtime / "engine.log"
    port = _free_port()
    env = strict_server_env(
        str(runtime / "security"), auth_secret=AUTH_SECRET, persist_dir=str(persist)
    )
    env.setdefault("MEDULLA_ENCRYPTION_KEY", "test-medulla-encryption-key")
    command = [
        binary,
        *("--socket-path", socket_path),
        *("--tcp-addr", f"127.0.0.1:{port}"),
        *("--tcp-tls-cert", str(certs / "server.pem")),
        *("--tcp-tls-key", str(certs / "server.key")),
        *("--tcp-tls-client-ca", str(certs / "ca.pem")),
    ]
    process = spawn_server(
        command, cwd=str(tmp_path), env={**os.environ, **env}, log_path=log_path
    )
    try:
        wait_for_server(process, socket_path, name="tls engine", log_path=log_path)
        bootstrap = SyncMedullaClient.connect(
            socket_path=socket_path,
            auth_secret=AUTH_SECRET,
            verified_context=bootstrap_context(),
        )
        try:
            bootstrap.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        finally:
            bootstrap.close()
        asyncio.run(_prove(port, certs))
    finally:
        stop_server(process, name="tls engine", log_path=log_path)
