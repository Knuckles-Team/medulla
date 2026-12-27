"""One request that writes several stores is never left half written
(MEDULLA-DURABLE-KERNEL-R034.2).

The engine is ended between two parts of one commit, at an exact point of its store.
The next start finishes the rest before it answers its first request, and nobody sends
the request again.
"""

from __future__ import annotations

import hashlib
import os
import secrets
from pathlib import Path
from typing import Any

import psycopg
import pytest
from _killed_engine import Engine, fault
from conftest import TEST_AGENT_ID, request_context

from medulla.client import SyncMedullaClient

pytestmark = [
    pytest.mark.no_engine,  # Each case ends and starts its own engine.
    pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R034.2"),
]

KEY = "one-commit"


@pytest.fixture
def engine(tmp_path: Path) -> Engine:
    return Engine(tmp_path)


@pytest.mark.parametrize("phase", ["before_rows", "before_commit"])
def test_a_commit_over_two_graphs_is_finished_at_the_next_start(
    engine: Engine, phase: str
) -> None:
    with engine.serve() as connect:
        for graph in ("first", "second"):
            connect().tenants.create(graph)
    with engine.serve(fault("graph_snapshot", phase, "second")) as connect:
        client = connect()
        txn = client.txn.begin(graph="first")
        for graph in ("first", "second"):
            client.txn.add_node(txn, "row", {"value": 7}, graph=graph)
        engine.ends_in(lambda: client.txn.commit(txn))
    with engine.serve() as connect:
        client = connect()
        for graph in ("first", "second"):
            row = connect(graph=graph).nodes.properties("row")
            assert row is not None and row["value"] == 7, graph
        [record] = engine.finished(client)
        assert record["evidence"]["finished_by"] == "engine"
        assert record["evidence"]["kind"] == "transaction"
        assert client.txn.commit(txn) is True
    # One more start finds nothing to finish.
    with engine.serve() as connect:
        assert len(engine.finished(connect())) == 1


def test_a_commit_that_can_not_be_finished_ends_and_stops_no_start(
    engine: Engine,
) -> None:
    """Each attempt ends the engine too; after the last one the commit is refused."""
    ends = fault("graph_snapshot", "before_commit", "second")
    ends["MEDULLA_RECEIPT_ATTEMPTS"] = "2"
    with engine.serve() as connect:
        for graph in ("first", "second"):
            connect().tenants.create(graph)
    with engine.serve(ends) as connect:
        client = connect()
        txn = client.txn.begin(graph="first")
        for graph in ("first", "second"):
            client.txn.add_node(txn, "row", {"value": 7}, graph=graph)
        engine.ends_in(lambda: client.txn.commit(txn))
    for _ in range(2):
        engine.ends_at_its_start(ends)
    with engine.serve(ends) as connect:
        client = connect()
        assert client.nodes.count() >= 0
        [record] = engine.audited(client, "receipt.refused")
        assert record["evidence"]["kind"] == "transaction"
        answers = set()
        for _ in range(2):
            with pytest.raises(Exception, match="TRANSACTION_PARTIALLY_COMMITTED") as e:
                client.txn.commit(txn)
            answers.add(str(e.value))
        [answer] = answers
        assert "written: 'first'" in answer and "missing: 'second'" in answer


def test_an_update_of_two_graphs_is_finished_at_the_next_start(engine: Engine) -> None:
    graphs = [f"urn:cross:{name}" for name in ("a", "b")]
    update = "INSERT DATA {{ {} }}".format(
        " ".join(f"GRAPH <{graph}> {{ <urn:s> <urn:p> 7 }}" for graph in graphs)
    )

    def send(client: SyncMedullaClient) -> dict[str, Any]:
        return client.apply_mutation(
            "sparql_http_update_v1", update, idempotency_key=KEY
        )

    with engine.serve():
        pass
    with engine.serve(
        fault("graph_snapshot", "before_commit", "urn~3across~3ab")
    ) as connect:
        client = connect()
        engine.ends_in(lambda: send(client))
    with engine.serve() as connect:
        client = connect()
        for graph in graphs:
            asked = f"SELECT ?o WHERE {{ GRAPH <{graph}> {{ <urn:s> <urn:p> ?o }} }}"
            assert len(client.rdf.sparql(asked).rows) == 1, graph
        [record] = engine.finished(client)
        assert record["evidence"]["kind"] == "sparql_update"
        assert send(client)["inserted"] == 2
        assert len(engine.finished(client)) == 1


def _open_pgwire(client: SyncMedullaClient, password: str) -> None:
    """A login of the test principal for the SQL listener."""
    salt = os.urandom(16)
    salted = hashlib.pbkdf2_hmac("sha256", password.encode(), salt, 4096)
    setup = {
        "mode": "local",
        "admin_username": "cross-store-root",
        "admin_password": secrets.token_hex(16),
    }
    login = {
        "login": "cross-store",
        "kind": "Password",
        "verifier": f"{salt.hex()}:{salted.hex()}",
        "principal": TEST_AGENT_ID,
    }
    for family, op, request in (
        ("config", "initialize", setup),
        ("wire_login", "grant", login),
    ):
        asked = {"op": {"family": family, "op": op, "request": request}}
        client._send("Identity", asked, None, idempotency_key=f"cross-store-{op}")


def test_a_sql_commit_of_rows_and_nodes_is_finished_at_the_next_start(
    engine: Engine,
) -> None:
    password = secrets.token_hex(16)

    def sql(statements: list[str]) -> list[tuple[Any, ...]]:
        with psycopg.connect(
            host="127.0.0.1",
            port=engine.pg_port,
            user="cross-store",
            password=password,
            dbname="__commons__",
            connect_timeout=10,
        ) as connection:
            for statement in statements:
                answer = connection.execute(statement)
            return answer.fetchall() if answer.description else []

    with engine.serve() as connect:
        admin = ["identity:admin", "identity:read", "identity:authenticate"]
        _open_pgwire(connect(request_context(scopes=admin)), password)
        sql(["CREATE TABLE ledger (id INT, amount INT)"])
    with engine.serve(fault("sql_catalog", "before_commit")):
        both = [
            "INSERT INTO nodes (id, type, rank) VALUES ('paid', 'Payment', 7)",
            "INSERT INTO ledger (id, amount) VALUES (1, 7)",
        ]
        engine.ends_in(lambda: sql(both))
    with engine.serve() as connect:
        client = connect()
        assert client.nodes.properties("paid")["rank"] == 7
        # Not through the SQL listener: a session of the owner would finish it.
        read = client.query.sql("SELECT COUNT(*) AS n FROM ledger WHERE amount = 7")
        assert read == [{"n": 1}]
        [record] = engine.finished(client)
        assert record["evidence"]["kind"] == "sql_transaction"
