"""A read over HTTP gives a person what that person may read, and nothing else.

Two people of one tenant, one of another, a graph one of them may not read, a private
and a marked row, over the query route and the graph store route of a running server.
"""

# spec: MEDULLA-FEDERATED-QUERY-R740.7
from __future__ import annotations

import http.client
import json
import secrets
import time
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any
from urllib.parse import quote

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    _start_engine,
    bootstrap_context,
    request_context,
    stop_server,
    wait_for_server,
)
from test_token_audience_served import AUDIENCE, ISSUER, SECRET, _free_ports, _Issuer

from identity.row_sight_setup import register_marking
from medulla.client import SyncMedullaClient

pytestmark = pytest.mark.no_engine
EX = "http://example.test/"
XSD_STRING = "http://www.w3.org/2001/XMLSchema#string"
COMMONS, CLOSED = "__commons__", f"{EX}closed"
MARKING = "http-person"
ALICE, BOB = "usr:http-alice", "usr:http-bob"
SHARED_TOKEN = "shared-read-token"  # sanitizer:ignore — test-only value


@dataclass
class Running:
    port: int
    log_path: Path
    issuer: _Issuer
    client: Callable[..., SyncMedullaClient]
    #: One secret per row, by kind.
    told_by: dict[str, str] = field(default_factory=dict)

    def token(self, person: str, scope: str = "kg:read", **claims: Any) -> str:
        claims = {"roles": []} | claims
        return self.issuer.token(AUDIENCE, sub=person, scope=scope, **claims)

    def get(self, path: str, token: str | None, method: str = "GET") -> tuple[int, str]:
        connection = http.client.HTTPConnection("127.0.0.1", self.port, timeout=30)
        headers = {"Accept": "*/*"}
        if token is not None:
            headers["Authorization"] = f"Bearer {token}"
        try:
            connection.request(method, path, headers=headers)
            answer = connection.getresponse()
            return answer.status, answer.read().decode()
        finally:
            connection.close()

    def query(self, text: str, token: str | None) -> tuple[int, str]:
        return self.get(f"/sparql?query={quote(text)}", token)

    def graph(self, name: str, token: str | None, method: str = "GET"):
        return self.get(f"/rdf-graphs/{quote(name, safe='')}", token, method)

    def told(self, answer: str) -> set[str]:
        return {kind for kind, secret in self.told_by.items() if secret in answer}


ROUTES = {
    "query": lambda running, token: running.query("SELECT * WHERE { ?s ?p ?o }", token),
    "graph store": lambda running, token: running.graph(COMMONS, token),
}


@contextmanager
def _started(directory: Path, issuer: _Issuer, env: dict[str, str]):
    (port,) = _free_ports(1)
    env = {"MEDULLA_SPARQL_ADDR": f"127.0.0.1:{port}"} | env
    process, socket_path, log_path = _start_engine(directory, "http-reads", env)

    def client(person: str = TEST_AGENT_ID, graph: str = COMMONS, *, scopes=None):
        return SyncMedullaClient.connect(
            socket_path=socket_path,
            auth_secret=SECRET,
            graph_name=graph,
            verified_context=request_context(
                agent_id=person, scopes=scopes or ["*", f"marking:{MARKING}"]
            ),
        )

    try:
        wait_for_server(process, socket_path, name="http-reads", log_path=log_path)
        running = Running(port, log_path, issuer, client)
        boot = SyncMedullaClient.connect(
            socket_path=socket_path,
            auth_secret=SECRET,
            verified_context=bootstrap_context(),
        )
        try:
            boot.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        finally:
            boot.close()
        _write_rows(running, client)
        yield running
    finally:
        stop_server(process, name="http-reads", log_path=log_path)


def _write_rows(running: Running, client) -> None:
    system = client()
    try:
        for graph in (COMMONS, CLOSED):
            system.rbac.add_role(f"graph-access:{graph}")
            for action in ("Read", "Write"):
                system.rbac.add_grant(f"graph-access:{graph}", {"Graph": graph}, action)
        for person, graphs in ((ALICE, (COMMONS, CLOSED)), (BOB, (COMMONS,))):
            system.consensus.register_identity(
                person,
                "Agent",
                [],
                [f"graph-access:{graph}" for graph in graphs],
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        register_marking(system, MARKING)
        body = f'<{EX}seed> <{EX}label> "seed" .'
        write = {"media_type": "application/n-triples", "mode": "replace", "body": body}
        closed = client(graph=CLOSED)
        try:
            closed.apply_mutation("rdf_graph_write", json.dumps(write))
        finally:
            closed.close()
    finally:
        system.close()
    rows: dict[str, tuple[str, dict[str, Any]]] = {
        "shared": (COMMONS, {"_shared_scope": "org"}),
        "private": (COMMONS, {"_shared_scope": "private"}),
        "marked": (COMMONS, {"_shared_scope": "org", "_markings": [MARKING]}),
        "closed": (CLOSED, {"_shared_scope": "org"}),
        "foreign": (COMMONS, {"_shared_scope": "org", "tenant": "tenant:other"}),
    }
    for kind, (graph, keys) in rows.items():
        secret = running.told_by[kind] = f"secret{secrets.token_hex(8)}"
        # The engine takes a row of another tenant from its System identity only.
        writer = client(TEST_AGENT_ID if "tenant" in keys else ALICE, graph)
        try:
            # A graph store answers RDF statements: a value with its datatype is one.
            cell = {"value": secret, "datatype": XSD_STRING}
            writer.nodes.add(f"<{EX}{kind}>", {f"{EX}secret": cell, **keys})
        finally:
            writer.close()


@pytest.fixture(scope="module")
def issuer() -> Iterator[_Issuer]:
    made = _Issuer()
    yield made
    made.server.shutdown()
    made.server.server_close()


@pytest.fixture(scope="module")
def running(issuer, tmp_path_factory) -> Iterator[Running]:
    env = {
        "MEDULLA_SPARQL_JWT_ISSUER": ISSUER,
        "MEDULLA_SPARQL_JWT_AUDIENCE": AUDIENCE,
        "MEDULLA_SPARQL_JWKS_URL": issuer.url,
        "MEDULLA_SPARQL_BEARER_TOKEN": SHARED_TOKEN,
    }
    with _started(tmp_path_factory.mktemp("http-person"), issuer, env) as server:
        yield server


@pytest.mark.parametrize("route", ROUTES)
def test_a_person_reads_the_rows_that_person_may_see(running, route) -> None:
    marked = f"kg:read marking:{MARKING}"
    for person, scope, seen in (
        (ALICE, "kg:read", {"shared", "private"}),
        (ALICE, marked, {"shared", "private", "marked"}),
        (BOB, "kg:read", {"shared"}),
        (BOB, marked, {"shared", "marked"}),
        (BOB, "*", {"shared"}),
    ):
        status, answer = ROUTES[route](running, running.token(person, scope))
        assert status == 200, answer
        assert running.told(answer) == seen, (person, scope)
        every = "SELECT * WHERE { GRAPH ?g { ?s ?p ?o } }"
        status, answer = running.query(every, running.token(person, scope))
        assert status == 200, answer
        assert running.told(answer) - {"closed"} == seen, (person, scope)
        assert ("closed" in running.told(answer)) == (person == ALICE)


@pytest.mark.parametrize("route", ROUTES)
def test_a_role_of_the_token_is_no_marking(running, route) -> None:
    client = {"another-client": {"roles": [f"marking:{MARKING}", "kg:admin", "*"]}}
    token = running.token(BOB, resource_access=client)
    status, answer = ROUTES[route](running, token)
    assert status == 200, answer
    assert running.told(answer) == {"shared"}


def test_a_graph_that_left_memory_answers_with_every_row(running) -> None:
    alice = running.token(ALICE)
    named = f"SELECT * WHERE {{ GRAPH <{CLOSED}> {{ ?s ?p ?o }} }}"
    reads = (
        lambda: running.query(named, alice),
        lambda: running.graph(CLOSED, alice),
    )
    for read in reads:
        before = read()
        assert running.told(before[1]) == {"closed"}
        assert _leaves_memory(running, CLOSED)
        status, answer = read()
        assert status == 200, answer
        assert sorted(answer) == sorted(before[1])


def _leaves_memory(running: Running, graph: str) -> bool:
    """Take the graph out of memory; whoever still uses it lets go within the time."""
    system = running.client(graph=graph)
    try:
        for _ in range(100):
            if system.lifecycle.evict_lru(0) > 0:
                return True
            time.sleep(0.1)
        return False
    finally:
        system.close()


@pytest.mark.parametrize("route", ROUTES)
def test_a_read_without_a_right_to_read_is_refused(running, route) -> None:
    for name, token in {
        "nobody": None,
        "another tenant": running.token(BOB, tenant_id=f"not-{TEST_TENANT}"),
        "no tenant": running.token(BOB, tenant_id=None),
        "no scope to read": running.token(BOB, "profile"),
        "the right only as a role": running.token(BOB, "profile", roles=["kg:read"]),
        "the shared token beside an issuer": SHARED_TOKEN,
    }.items():
        status, answer = ROUTES[route](running, token)
        assert status == 403, (name, answer)
        assert not running.told(answer), name


def test_a_graph_without_a_right_answers_as_one_that_does_not_exist(running) -> None:
    alice, bob = running.token(ALICE), running.token(BOB)
    missing = f"{EX}missing"
    for method in ("GET", "HEAD"):
        assert running.graph(CLOSED, alice, method)[0] == 200
        status, answer = running.graph(CLOSED, bob, method)
        other_status, other = running.graph(missing, bob, method)
        assert (status, answer.replace(CLOSED, missing)) == (other_status, other)
        assert status == 404
    named = "SELECT * WHERE {{ GRAPH <{}> {{ ?s ?p ?o }} }}"
    assert running.told(running.query(named.format(CLOSED), alice)[1]) == {"closed"}
    assert running.query(named.format(CLOSED), bob) == running.query(
        named.format(missing), bob
    )
    default = f"/sparql?query={quote('SELECT * WHERE { ?s ?p ?o }')}&default-graph-uri="
    assert running.get(default + quote(CLOSED), bob) == running.get(
        default + quote(missing), bob
    )
    every = "SELECT DISTINCT ?g WHERE { GRAPH ?g { ?s ?p ?o } }"
    assert CLOSED in running.query(every, alice)[1]
    status, answer = running.query(every, bob)
    assert status == 200
    assert CLOSED not in answer


def test_the_shared_token_reads_what_everybody_may_and_the_log_says_so(
    issuer, tmp_path
) -> None:
    with _started(
        tmp_path, issuer, {"MEDULLA_SPARQL_BEARER_TOKEN": SHARED_TOKEN}
    ) as server:
        for read in ROUTES.values():
            status, answer = read(server, SHARED_TOKEN)
            assert status == 200, answer
            assert server.told(answer) == {"shared"}
            assert read(server, server.token(ALICE))[0] == 403
        every = server.query("SELECT * WHERE { GRAPH ?g { ?s ?p ?o } }", SHARED_TOKEN)
        assert every[0] == 200, every[1]
        assert server.told(every[1]) == {"shared", "closed"}
        assert server.told(server.graph(CLOSED, SHARED_TOKEN)[1]) == {"closed"}
        # The way the upgrade note names to share a record with the organization.
        system = server.client()
        try:
            private = f"<{EX}private>"
            assert system.nodes.compare_and_set(private, {}, {"_shared_scope": "org"})
        finally:
            system.close()
        for read in ROUTES.values():
            answer = read(server, SHARED_TOKEN)[1]
            assert server.told(answer) == {"shared", "private"}
        log = server.log_path.read_text(errors="replace")
        assert "shared with the whole organization" in log
        assert SHARED_TOKEN not in log


def test_without_a_credential_every_read_is_refused(issuer, tmp_path) -> None:
    with _started(tmp_path, issuer, {}) as server:
        for read in ROUTES.values():
            for token in (None, SHARED_TOKEN, server.token(ALICE)):
                assert read(server, token)[0] == 403
