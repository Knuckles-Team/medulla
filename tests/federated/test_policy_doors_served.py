"""Behind which doors a graph with query policies answers, and which doors refuse.

One person asks for the same rows in every query language, by the direct reads and over
the wire protocols. A door that applies the policies answers the rows without what they
hold back; every other door refuses with a code while a policy binds the person
(MEDULLA-FEDERATED-QUERY-R706.13).
"""

from __future__ import annotations

import contextlib
import dataclasses
import hashlib
import hmac
import json
import os
import re
import socket
import time
import uuid
from collections.abc import Callable, Iterator
from dataclasses import dataclass, field
from typing import Any

import msgpack
import psycopg
import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    bootstrap_context,
    find_server_binary,
    register_administrators,
    register_commons_agents,
    request_context,
    spawn_server,
    stop_server,
    strict_server_env,
    wait_for_server,
)
from identity._write_paths import RDF_TYPE, UPDATE, envelope
from identity.row_sight_setup import _text
from identity.test_write_statement_scope_wire_served import Bolt

from medulla.client import SyncMedullaClient

pytestmark = [
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.13"),
    pytest.mark.no_engine,
]

SECRET = "policy-doors-secret"  # sanitizer:ignore — test-only value
#: What a door that does not apply the policies answers.
REFUSED = "POLICY_REWRITE_UNSUPPORTED_QUERY"


def _free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


@dataclass
class Engine:
    socket_path: str
    pg: int
    bolt: int

    def client(self, graph: str, **context: Any) -> SyncMedullaClient:
        return SyncMedullaClient.connect(
            socket_path=self.socket_path,
            auth_secret=SECRET,
            graph_name=graph,
            verified_context=request_context(**context),
        )


@pytest.fixture(scope="module")
def engine(tmp_path_factory: pytest.TempPathFactory) -> Iterator[Engine]:
    binary = find_server_binary()
    assert binary, "supply a prebuilt full MEDULLA_TEST_BINARY"
    runtime = tmp_path_factory.mktemp("doors")
    persist = runtime / "persist"
    persist.mkdir()
    log_path = runtime / "engine.log"
    served = Engine(str(runtime / "engine.sock"), _free_port(), _free_port())
    env = strict_server_env(
        str(runtime / "security"), auth_secret=SECRET, persist_dir=str(persist)
    )
    env.update(
        MEDULLA_ENCRYPTION_KEY="policy-doors-key",
        MEDULLA_PGWIRE_ADDR=f"127.0.0.1:{served.pg}",
        MEDULLA_BOLT_ADDR=f"127.0.0.1:{served.bolt}",
    )
    process = spawn_server(
        [binary, "--socket-path", served.socket_path],
        env={**os.environ, **env},
        log_path=log_path,
    )
    try:
        wait_for_server(
            process, served.socket_path, name="policy doors", log_path=log_path
        )
        with SyncMedullaClient.connect(
            socket_path=served.socket_path,
            auth_secret=SECRET,
            verified_context=bootstrap_context(),
        ) as bootstrap:
            bootstrap.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        yield served
    finally:
        stop_server(process, name="policy doors", log_path=log_path)


@dataclass
class Doors:
    """A graph with two persons in it, and the one who asks."""

    engine: Engine
    graph: str
    who: str
    system: SyncMedullaClient
    reader: SyncMedullaClient
    label: str
    #: The masked value and the free one of each row, by region.
    secret: dict[str, str] = field(default_factory=dict)
    note: dict[str, str] = field(default_factory=dict)

    def native(self, method: str, **params: Any) -> Any:
        answer = self.reader._send(method, params, self.graph)
        if isinstance(answer, (bytes, bytearray)):
            return msgpack.unpackb(answer, raw=False)
        return answer

    def sql(self, statement: str) -> Any:
        return self.native("Sql", query=statement, params_msgpack=b"")

    def pg(self, *statements: str, prepared: bool = False) -> Any:
        key = hmac.new(
            SECRET.encode(), f"pgwire:{self.who}".encode(), hashlib.sha256
        ).hexdigest()
        told: list[Any] = []
        with psycopg.connect(
            host="127.0.0.1",
            port=self.engine.pg,
            user=self.who,
            password=key,
            dbname=self.graph,
            connect_timeout=30,
            autocommit=True,
        ) as link:
            for statement in statements:
                if statement.startswith("COPY"):
                    with link.cursor().copy(statement) as copy:
                        told.append(b"".join(bytes(part) for part in copy))
                    continue
                cursor = link.execute(statement, prepare=prepared)
                if cursor.description:
                    told.append(cursor.fetchall())
        return told

    def bolt(self, *statements: str, transaction: bool = False) -> Any:
        auth = self.reader._client.fresh_bolt_auth_token(self.graph)
        session = _BoltRows(self.engine.bolt, auth)
        try:
            assert session.hello[1] == 0x70, session.hello
            asked: list[tuple[Any, ...]] = [(0x11, {})] if transaction else []
            for statement in statements:
                asked += [(0x10, statement, {}, {}), (0x3F, {"n": -1})]
            for message in asked:
                reply = session.send(*message)
                if reply[1] == 0x7F:
                    raise RuntimeError(reply.decode("utf-8", "replace"))
            return [record.decode("utf-8", "replace") for record in session.records]
        finally:
            session.socket.close()


class _BoltRows(Bolt):
    """The session keeps the records it is sent."""

    def __init__(self, port: int, auth: dict[str, str]) -> None:
        self.records: list[bytes] = []
        super().__init__(port, auth)

    def _message(self) -> bytes:
        body = super()._message()
        if body[1] == 0x71:
            self.records.append(body)
        return body


@pytest.fixture
def doors(engine: Engine) -> Iterator[Doors]:
    word = uuid.uuid4().hex[:10]
    graph, who = f"doors-{word}", f"usr-reader-{word}"
    system = engine.client(graph)
    system.tenants.create(graph)
    register_commons_agents(
        who, socket_path=engine.socket_path, auth_secret=SECRET, graph=graph
    )
    made = Doors(
        engine, graph, who, system, engine.client(graph, agent_id=who), f"Pers{word}"
    )
    for region in ("eu", "us"):
        made.secret[region] = f"secret-{region}-{uuid.uuid4().hex}"
        made.note[region] = f"note-{region}-{uuid.uuid4().hex}"
        system.nodes.add(
            f"{made.label}-{region}",
            {
                "type": made.label,
                "email": made.secret[region],
                "note": made.note[region],
                "region": region,
                "_shared_scope": "org",
            },
        )
    copied = f"copied_{made.label.lower()}"
    made.pg(
        f"CREATE TABLE {copied} (id TEXT PRIMARY KEY, email TEXT)",
        f"INSERT INTO {copied} VALUES ('eu', '{made.secret['eu']}')",
    )
    try:
        yield made
    finally:
        made.reader.close()
        system.close()


def _policy(doors: Doors, column: str, **policy: Any) -> None:
    tag = f"tag.{uuid.uuid4().hex[:8]}"
    shared = {"_shared_scope": "org"}
    doors.system.nodes.add(f"marking:{tag}", {"type": "Marking"})
    doors.system.nodes.add(
        f"claim-{tag}",
        {
            "type": "ClassificationClaim",
            "asset": f"col:{doors.label}.{column}",
            "state": "promoted",
            "categories": [tag],
            **shared,
        },
    )
    doors.system.nodes.add(
        f"policy-{tag}", {"type": "QueryPolicy", "tag": tag, **policy}
    )


def _sql(columns: str = "email, note", where: str = "") -> Callable[[Doors], str]:
    return lambda d: f"SELECT {columns} FROM nodes WHERE type = '{d.label}'{where}"


#: The one form of a SQL read the policies are written into.
PLAIN_SQL = _sql("id, email, note")
#: The same in the spelling the engine reads as the same names.
UPPER_SQL = _sql("ID, EMAIL, NOTE")
#: Every other form a value can leave a SQL read in.
OTHER_SQL: dict[str, Callable[[Doors], str]] = {
    "star": _sql("*"),
    "expression": _sql("note, email || '' AS other"),
    "function": _sql("note, upper(email) AS a, lower(email) AS b"),
    "qualified": lambda d: (
        f"SELECT n.note, n.email AS x FROM nodes n WHERE n.type = '{d.label}'"
    ),
    "upper-case": UPPER_SQL,
    "whole-row": _sql("props"),
    "either": _sql(where=" OR type = 'x' OR 1 = 1"),
    "union": lambda d: (
        f"SELECT note FROM nodes WHERE type = '{d.label}' "
        f"UNION SELECT email FROM nodes WHERE type = '{d.label}'"
    ),
    "subquery": lambda d: (
        "SELECT x, note FROM "
        f"(SELECT email AS x, note FROM nodes WHERE type = '{d.label}') AS t"
    ),
    "with": lambda d: (
        f"WITH t AS (SELECT note, email AS x FROM nodes WHERE type = '{d.label}') "
        "SELECT x, note FROM t"
    ),
}
CYPHER = "MATCH (n) WHERE n.type = '{label}' RETURN n.note AS note, n.email AS other"


def _stream(d: Doors, family: str, **query: Any) -> Any:
    request = {
        "schema_version": 1,
        "query": {"family": family, **query},
        "batch_size": 100,
    }
    return d.native("KnowledgeStream", request=request)


def _uql(d: Doors, text: str) -> Any:
    return d.native("Uql", text=text, params={})


#: The doors that apply the policies and answer.
KEEPING: dict[str, Callable[[Doors], Any]] = {
    "sql": lambda d: d.sql(PLAIN_SQL(d)),
    "sql-upper-case": lambda d: d.sql(UPPER_SQL(d)),
    "uql": lambda d: _uql(d, f"MATCH (:{d.label})"),
    "plan": lambda d: d.native(
        "UnifiedQuery",
        plan={
            "ops": [
                {"Scan": {"label": d.label}},
                {"Project": {"channels": ["id", "email", "note"]}},
            ]
        },
    ),
}
#: The doors that apply none and refuse when one binds the person.
REFUSING: dict[str, Callable[[Doors], Any]] = {
    "cypher": lambda d: d.native(
        "CypherQuery", query=CYPHER.format(label=d.label), mode="read"
    ),
    "graphql": lambda d: d.native(
        "GraphQl", query=f"{{ {d.label} {{ id email note }} }}", variables=None
    ),
    "node": lambda d: d.native("GetNodeProperties", node_id=f"{d.label}-eu"),
    "nodes-by-label": lambda d: d.native(
        "GetNodesByLabel", label=d.label, after=None, limit=10
    ),
    "subgraph": lambda d: d.native("GetSubgraph", node_ids=[f"{d.label}-eu"]),
    "has-node": lambda d: d.native("HasNode", node_id=f"{d.label}-eu"),
    "stream-graph": lambda d: _stream(d, "graph", label=d.label, limit=100),
    "uql-profile": lambda d: _uql(d, f"PROFILE MATCH (:{d.label})"),
    "uql-group": lambda d: _uql(
        d, f"MATCH (:{d.label}) |> GROUP BY email AGGREGATE COUNT AS n"
    ),
    "uql-program": lambda d: _uql(
        d, f"LET a = MATCH (:{d.label}); FROM a |> RETURN email"
    ),
    "uql-knowledge": lambda d: _uql(
        d, f"MATCH (:{d.label}) WITH KNOWLEDGE (email, note)"
    ),
    "explain-provenance": lambda d: d.native(
        "ExplainPlan", plan={"ops": [{"Scan": {"label": d.label}}]}
    ),
    "metrics": lambda d: d.native("Metrics"),
    "plan-as-a-job": lambda d: d.native(
        "UnifiedQuery",
        plan={"ops": [{"Scan": {"label": d.label}}]},
        latency_class="analytical",
    ),
    "bolt": lambda d: d.bolt(CYPHER.format(label=d.label)),
    "bolt-transaction": lambda d: d.bolt(
        CYPHER.format(label=d.label), transaction=True
    ),
    "pg-plain": lambda d: d.pg(PLAIN_SQL(d)),
    "pg-prepared": lambda d: d.pg(PLAIN_SQL(d), prepared=True),
    "pg-copy": lambda d: d.pg(f"COPY copied_{d.label.lower()} TO STDOUT"),
    "pg-transaction": lambda d: d.pg("BEGIN", PLAIN_SQL(d), "COMMIT"),
    **{
        f"sql-{name}": lambda d, s=shape: d.sql(s(d))
        for name, shape in OTHER_SQL.items()
        if shape is not UPPER_SQL
    },
    **{
        f"pg-{name}": lambda d, s=shape: d.pg(s(d)) for name, shape in OTHER_SQL.items()
    },
}
#: The refusing doors that show the value of a column while no policy binds the person.
SHOWING = {
    *("cypher", "graphql", "node", "nodes-by-label", "subgraph"),
    *("bolt", "bolt-transaction", "pg-plain", "pg-prepared", "pg-copy"),
    *("pg-transaction", "uql-program", "uql-knowledge", "sql-star", "pg-star"),
    *(f"{way}-{form}" for way in ("sql", "pg") for form in ("qualified", "union")),
}
#: One policy of each kind that binds the person.
BINDING: dict[str, Callable[[Doors], None]] = {
    "mask": lambda d: _policy(
        d, "email", kind="mask", method="redact", principals_exempt=[]
    ),
    "row_filter": lambda d: _policy(
        d, "region", kind="row_filter", predicate="region = 'eu'"
    ),
}


def _unreadable(doors: Doors) -> None:
    doors.system.nodes.add(
        "policy-unreadable",
        {
            "type": "QueryPolicy",
            "kind": "mask",
            "tag": f"tag.{uuid.uuid4().hex[:8]}",
            "method": "redact",
            "principals_exempt": [],
        },
    )


def _refusal(doors: Doors, ask: Callable[[Doors], Any], code: str) -> None:
    """The door refuses with `code`, and the refusal tells nothing of the rows."""
    with pytest.raises(Exception, match=code) as refused:
        ask(doors)
    for value in (*doors.secret.values(), *doors.note.values()):
        assert value.upper() not in str(refused.value).upper()


@pytest.mark.parametrize("door", list(REFUSING))
def test_a_door_without_policies_answers_until_one_binds_the_person(
    doors: Doors, door: str
) -> None:
    ask = REFUSING[door]
    free = _text(ask(doors))
    if door in SHOWING:
        assert doors.secret["eu"] in free, free
    _policy(doors, "email", kind="mask", method="redact", principals_exempt=[doors.who])
    ask(doors)
    BINDING["mask"](doors)
    _refusal(doors, ask, REFUSED)


@pytest.mark.parametrize("door", list(REFUSING))
def test_a_door_without_policies_refuses_under_a_row_filter(
    doors: Doors, door: str
) -> None:
    BINDING["row_filter"](doors)
    _refusal(doors, REFUSING[door], REFUSED)


@pytest.mark.parametrize("door", [*KEEPING, *REFUSING])
def test_a_policy_nobody_can_read_closes_every_door(doors: Doors, door: str) -> None:
    _unreadable(doors)
    _refusal(doors, {**KEEPING, **REFUSING}[door], "POLICY_TAG_UNKNOWN")


@pytest.mark.parametrize("door", list(KEEPING))
def test_a_door_with_policies_answers_without_what_they_hold_back(
    doors: Doors, door: str
) -> None:
    told = _text(KEEPING[door](doors))
    assert all(f"{doors.label}-{region}" in told for region in ("eu", "us")), told
    _policy(doors, "email", kind="mask", method="redact", principals_exempt=[doors.who])
    exempted = _text(KEEPING[door](doors))
    assert ("email" in told) == ("email" in exempted)
    BINDING["mask"](doors)
    masked = _text(KEEPING[door](doors))
    assert all(f"{doors.label}-{region}" in masked for region in ("eu", "us")), masked
    assert not any(value in masked for value in doors.secret.values()), masked
    BINDING["row_filter"](doors)
    narrowed = _text(KEEPING[door](doors))
    assert f"{doors.label}-eu" in narrowed, narrowed
    assert f"{doors.label}-us" not in narrowed, narrowed
    assert doors.note["us"] not in narrowed, narrowed


@pytest.mark.parametrize(
    ("policy", "code"),
    [("mask", "POLICY_SPARQL_MASK_UNSUPPORTED"), ("row_filter", REFUSED)],
)
def test_sparql_refuses_what_it_cannot_hold_back(
    doors: Doors, policy: str, code: str
) -> None:
    def ask(d: Doors) -> Any:
        return d.native("Sparql", query="SELECT ?other WHERE { ?row ?column ?other }")

    assert doors.secret["eu"] in _text(ask(doors))
    BINDING[policy](doors)
    _refusal(doors, ask, code)


def test_a_condition_on_a_masked_column_does_not_tell_its_value(doors: Doors) -> None:
    guess = f" AND email = '{doors.secret['eu']}'"
    assert f"{doors.label}-eu" in _text(doors.sql(_sql("id", guess)(doors)))
    BINDING["mask"](doors)
    _refusal(doors, lambda d: d.sql(_sql("id", guess)(d)), REFUSED)
    _refusal(
        doors,
        lambda d: _uql(d, f"MATCH (:{d.label}) |> WHERE email = '{d.secret['eu']}'"),
        REFUSED,
    )


def test_a_plain_write_goes_on_and_replaces_no_row_it_cannot_see(doors: Doors) -> None:
    BINDING["mask"](doors)
    row = {"type": doors.label, "note": "written", "_shared_scope": "org"}
    doors.reader.nodes.add(f"{doors.label}-new", row)
    written = doors.system.nodes.properties(f"{doors.label}-new")
    assert written is not None and written["note"] == "written"
    before = doors.system.nodes.properties(f"{doors.label}-eu")
    for write in (
        lambda d: d.reader.nodes.add(f"{d.label}-eu", row),
        lambda d: d.native(
            "BatchUpdate",
            operations_msgpack=msgpack.packb(
                [{"op": "add_node", "id": f"{d.label}-eu", "properties": row}]
            ),
        ),
    ):
        _refusal(doors, write, REFUSED)
    assert doors.system.nodes.properties(f"{doors.label}-eu") == before


@pytest.mark.parametrize("policy", list(BINDING))
def test_a_write_that_reads_rows_is_refused(doors: Doors, policy: str) -> None:
    BINDING[policy](doors)
    label = doors.label
    guess = f"n.email = '{doors.secret['eu']}'"
    copy = f"MATCH (n) WHERE {guess} SET n.copy = 'found'"
    writes: list[Callable[[Doors], Any]] = [
        lambda d: d.native("CypherQuery", query=copy, mode="write"),
        lambda d: d.sql(f"UPDATE nodes SET seen = 1 WHERE {guess[2:]}"),
        lambda d: d.sql(f"DELETE FROM nodes WHERE {guess[2:]}"),
        lambda d: d.sql(f"INSERT INTO nodes (id, text) VALUES ('{label}-eu', 'x')"),
        lambda d: d.bolt(copy),
        lambda d: d.bolt(copy, transaction=True),
        lambda d: d.pg(
            f"UPDATE nodes SET seen = 1 WHERE id = '{label}-eu' RETURNING email"
        ),
        lambda d: d.pg(f"DELETE FROM nodes WHERE id = '{label}-eu' RETURNING email"),
    ]
    before = [doors.system.nodes.properties(f"{label}-{r}") for r in ("eu", "us")]
    for write in writes:
        _refusal(doors, write, REFUSED)
    after = [doors.system.nodes.properties(f"{label}-{r}") for r in ("eu", "us")]
    assert after == before


def test_an_exempted_person_writes_in_every_language(doors: Doors) -> None:
    _policy(doors, "email", kind="mask", method="redact", principals_exempt=[doors.who])
    where = f"id = '{doors.label}-eu'"
    doors.sql(f"UPDATE nodes SET seen = 'sql' WHERE {where}")
    doors.native(
        "CypherQuery",
        query=f"MATCH (n) WHERE n.{where} SET n.copy = 'cypher'",
        mode="write",
    )
    row = doors.system.nodes.properties(f"{doors.label}-eu")
    assert row is not None
    assert (row["seen"], row["copy"]) == ("sql", "cypher")


def test_a_transaction_on_another_graph_meets_its_policies(doors: Doors) -> None:
    BINDING["mask"](doors)
    elsewhere = f"free-{doors.graph}"
    doors.system.tenants.create(elsewhere)
    for action in ("Read", "Write"):
        doors.system.rbac.add_grant(
            f"graph-access:{doors.graph}", {"Graph": elsewhere}, action
        )
    with doors.engine.client(elsewhere, agent_id=doors.who) as free:
        with pytest.raises(Exception, match=REFUSED):
            free._send("BeginTxn", {"graph": doors.graph, "isolation": None}, elsewhere)


def test_the_system_reads_every_door(doors: Doors) -> None:
    BINDING["mask"](doors)
    row = doors.system.nodes.properties(f"{doors.label}-eu")
    assert row is not None and row["email"] == doors.secret["eu"]


#: Names of columns a person can give a row of their own, which hold a clause of SQL.
CLAUSE_NAMES = ["x FROM y", 'x" FROM "y', "SELECT ", "note, x FROM y", "x -- FROM y"]


def _quoted(name: str) -> str:
    return '"' + name.replace('"', '""') + '"'


@pytest.mark.parametrize("name", CLAUSE_NAMES)
def test_the_name_of_a_column_lifts_no_mask(doors: Doors, name: str) -> None:
    doors.reader.nodes.add(
        f"{doors.label}-own", {"type": doors.label, name: "own", "note": "own"}
    )
    statement = _sql(f"id, {_quoted(name)}, email")(doors)
    free = _text(doors.sql(statement))
    assert all(value in free for value in doors.secret.values())
    BINDING["mask"](doors)
    told = _text(doors.sql(statement))
    assert f"{doors.label}-eu" in told, told
    assert "own" in told, told
    assert not any(value in told for value in doors.secret.values()), told


@pytest.mark.parametrize("name", CLAUSE_NAMES)
def test_the_references_of_a_stream_hold_no_masked_value(
    doors: Doors, name: str
) -> None:
    """A stream answers a digest of each row, so a value that shows in it changes it."""
    doors.system.nodes.add(
        f"{doors.label}-own", {"type": doors.label, name: "own", "_shared_scope": "org"}
    )
    statement = _sql(f"id, {_quoted(name)}, email")(doors)

    def told_after(email: str) -> set[bytes]:
        change = {"email": email}
        assert doors.system.nodes.compare_and_set(f"{doors.label}-eu", {}, change)
        rows = _stream(doors, "sql", query=statement)["payload"]
        return set(re.findall(rb"eg:result:[0-9a-f]{64}", rows))

    assert told_after("first") != told_after("second")
    BINDING["mask"](doors)
    masked = told_after("first")
    assert len(masked) == 3 and masked == told_after("second")


@pytest.mark.parametrize("word", ["LIMIT", "ORDER BY", "GROUP BY", "HAVING"])
def test_the_name_of_a_column_lifts_no_row_filter(doors: Doors, word: str) -> None:
    name = f"x FROM y {word} z"
    moved = f"x FROM y AND (region = 'eu') {word} z"
    doors.reader.nodes.add(
        f"{doors.label}-own",
        {"type": doors.label, name: "own", moved: "own", "region": "eu"},
    )
    BINDING["row_filter"](doors)
    told = _text(doors.sql(_sql(f"id, note, {_quoted(name)}")(doors)))
    assert f"{doors.label}-eu" in told, told
    assert f"{doors.label}-us" not in told, told
    assert doors.note["us"] not in told, told


def test_a_view_in_another_case_is_a_view(doors: Doors) -> None:
    name = f"open_{uuid.uuid4().hex[:8]}"
    made = f"CREATE VIEW {name} AS SELECT email AS free FROM nodes"
    doors.system._send("Sql", {"query": made, "params_msgpack": b""}, doors.graph)
    BINDING["mask"](doors)
    for text in (name, name.upper(), f'"{name}"', f"public.{name.upper()}"):
        statement = f"SELECT free FROM {text}"
        _refusal(doors, lambda d, t=statement: d.sql(t), REFUSED)


@pytest.mark.parametrize("space", ["\u00a0", "\u2003", "\u3000"])
@pytest.mark.parametrize("policy", ["mask", "row_filter"])
def test_no_kind_of_space_goes_round_a_policy(
    doors: Doors, space: str, policy: str
) -> None:
    BINDING[policy](doors)
    where = f"id{space}is{space}not{space}null{space}or{space}id = 'x'"
    for text in (
        f"SELECT email{space}note FROM nodes",
        f"SELECT note FROM nodes WHERE {where}",
    ):
        for ask in (
            lambda d, t=text: d.sql(t),
            lambda d, t=text: _stream(d, "sql", query=t),
        ):
            _refusal(doors, ask, REFUSED)


@pytest.mark.parametrize("method", ["null", "hash", "partial", "redact"])
def test_every_kind_of_mask_answers_its_own_value(doors: Doors, method: str) -> None:
    long, short = "a secret value ending in äöüß", "äöü"
    for name, value in (("long", long), ("short", short)):
        doors.system.nodes.add(
            f"{doors.label}-{name}",
            {"type": doors.label, "email": value, "_shared_scope": "org"},
        )
    _policy(doors, "email", kind="mask", method=method, principals_exempt=[])
    answer = doors.sql(_sql("id, email")(doors))
    rows = [msgpack.unpackb(bytes(row)) for row in answer["rows"]]
    told = {row[0]: row[1] for row in rows}
    wanted = {
        "null": [None, None],
        "hash": [hashlib.sha256(value.encode()).hexdigest() for value in (long, short)],
        "partial": ["*" * (len(long) - 4) + "äöüß", "***"],
        "redact": ["[REDACTED]", "[REDACTED]"],
    }[method]
    assert [told[f"{doors.label}-{name}"] for name in ("long", "short")] == wanted


def _numbers(doors: Doors) -> None:
    for at in range(40):
        doors.system.nodes.add(
            f"{doors.label}-n{at}",
            {
                "type": doors.label,
                "pay": 1000 + at,
                "region": "eu" if at < 10 else "us",
                "_shared_scope": "org",
            },
        )


def test_an_explained_statement_tells_no_masked_value(doors: Doors) -> None:
    _numbers(doors)
    _policy(doors, "pay", kind="mask", method="redact", principals_exempt=[])
    for condition in ("pay < 1000", "pay > 1039", "pay >= 1020"):
        text = f"EXPLAIN MATCH (:{doors.label}) |> WHERE {condition}"
        _refusal(doors, lambda d, t=text: _uql(d, t), REFUSED)
        _refusal(
            doors,
            lambda d, t=text: d.native("Uql", text=t[8:], params={}, prepare=True),
            REFUSED,
        )


def test_an_explained_statement_counts_no_hidden_row(doors: Doors) -> None:
    _numbers(doors)
    text = f"EXPLAIN MATCH (:{doors.label}) |> WHERE note = 'x'"
    free = _uql(doors, text)["Explain"]
    assert any(stage["estimated_rows"] > 0 for stage in free["stages"]), free
    BINDING["row_filter"](doors)
    bound = _uql(doors, text)["Explain"]
    assert [stage["estimated_rows"] for stage in bound["stages"]] == [0.0] * len(
        bound["stages"]
    )
    assert any("POLICY_ESTIMATES_WITHHELD" in told for told in bound["warnings"])
    assert [policy["kind"] for policy in bound["applied_policies"]], bound


def test_a_batch_over_many_graphs_meets_the_policies_of_each(doors: Doors) -> None:
    BINDING["mask"](doors)
    elsewhere = f"free-{doors.graph}"
    doors.system.tenants.create(elsewhere)
    for action in ("Read", "Write"):
        doors.system.rbac.add_grant(
            f"graph-access:{doors.graph}", {"Graph": elsewhere}, action
        )
    before = doors.system.nodes.properties(f"{doors.label}-eu")
    row = {"type": doors.label, "note": "taken", "_shared_scope": "org"}
    write = [{"op": "add_node", "id": f"{doors.label}-eu", "properties": row}]
    batches = msgpack.packb([(doors.graph, msgpack.packb(write))])
    with doors.engine.client(elsewhere, agent_id=doors.who) as free:
        for graph, client in ((doors.graph, doors.reader), (elsewhere, free)):
            with pytest.raises(Exception, match=REFUSED):
                client._send(
                    "MultiGraphBatchUpdate", {"batches_msgpack": batches}, graph
                )
    assert doors.system.nodes.properties(f"{doors.label}-eu") == before


def test_the_list_of_graphs_counts_no_row_a_policy_holds_back(doors: Doors) -> None:
    def listed() -> dict[str, Any]:
        graphs = doors.native("ListGraphs")
        return next(graph for graph in graphs if graph["name"] == doors.graph)

    free = listed()["index_manifests"]
    assert any(index["completeness_cursor"]["nodes"] == 2 for index in free), free
    BINDING["row_filter"](doors)
    bound = listed()
    assert bound["completeness_cursor"] is None and bound["index_manifests"] == []
    assert bound["valid"] is True


@pytest.fixture
def elsewhere(doors: Doors) -> Iterator[Callable[..., Any]]:
    """The same person with every scope, asking in a graph that holds no policy."""
    graph = f"free-{doors.graph}"
    doors.system.tenants.create(graph)
    for action in ("Read", "Write"):
        doors.system.rbac.add_grant(
            f"graph-access:{doors.graph}", {"Graph": graph}, action
        )
    # The change streams and the standing patterns are an administrator's.
    register_administrators(
        doors.who,
        socket_path=doors.engine.socket_path,
        auth_secret=SECRET,
        graph=doors.graph,
    )
    admin = doors.engine.client(graph, agent_id=doors.who)

    def ask(method: str, **params: Any) -> Any:
        answer = admin._send(method, params, graph)
        if isinstance(answer, (bytes, bytearray)):
            return msgpack.unpackb(answer, raw=False)
        return answer

    try:
        yield ask
    finally:
        admin.close()


def test_a_standing_query_answers_no_sum_a_policy_holds_back(
    doors: Doors, elsewhere: Callable[..., Any]
) -> None:
    _numbers(doors)
    spec = {
        "graph": doors.graph,
        "label": doors.label,
        "agg": {"Sum": {"field": "pay"}},
    }
    asked = {"name": "pay", "spec_msgpack": msgpack.packb(spec)}
    elsewhere("RegisterContinuousQuery", **asked)
    assert elsewhere("ReadContinuousQuery", name="pay")["value"] == 40780.0
    feed = {"graph": doors.graph, "from_seq": 0, "limit": 1000}
    assert doors.secret["eu"] in _text(elsewhere("CdcRead", **feed))
    BINDING["mask"](doors)
    for method, params in (
        ("RegisterContinuousQuery", asked),
        ("ReadContinuousQuery", {"name": "pay"}),
        ("CdcRead", feed),
        (
            "AwaitWatermark",
            {"resource": f"graph:{doors.graph}", "at_least": 0, "deadline_ms": 0},
        ),
    ):
        _refusal(doors, lambda _d, m=method, p=params: elsewhere(m, **p), REFUSED)


def test_a_pattern_over_every_graph_tells_nothing_of_a_held_back_row(
    doors: Doors, elsewhere: Callable[..., Any]
) -> None:
    event = {"key": doors.label, "preds": []}
    pattern = {"pattern": {"Sequence": [event]}, "window": {"Sliding": {"size": 0}}}
    asked = {"pattern_msgpack": msgpack.packb(pattern), "buffer": 16}
    standing = elsewhere("CepSubscribe", **asked)
    BINDING["mask"](doors)
    for method, params in (
        ("CepSubscribe", asked),
        ("CepPoll", {"sub_id": standing, "timeout_ms": 10}),
    ):
        _refusal(doors, lambda _d, m=method, p=params: elsewhere(m, **p), REFUSED)
    elsewhere("CepUnsubscribe", sub_id=standing)


def _optimization(graph: str) -> bytes:
    """The least request that decodes, with the scores of `graph` as its corpus."""

    def ref(kind: str) -> str:
        return f"eg:{kind}:{hashlib.sha256(kind.encode()).hexdigest()}"

    def fields(role: str) -> dict[str, Any]:
        return {"name": role, "role": role, "schema_ref": ref("schema")}

    request = {
        "schema_version": 1,
        "request_ref": ref("request"),
        "program": {
            "schema_version": 1,
            "program_ref": ref("program"),
            "revision": 1,
            "parent_ref": None,
            "signature": {
                "signature_ref": ref("signature"),
                "instruction_ref": ref("instruction"),
                "fields": [fields("input"), fields("output")],
            },
            "module": "predict",
            "adapter": "chat",
            "policy": {
                "tenant_ref": ref("tenant"),
                "access_policy_ref": ref("policy"),
                "classification": "internal",
                "retention_policy_ref": ref("retention"),
                "deletion_policy_ref": ref("deletion"),
                "legal_hold_ref": None,
                "purpose_refs": [ref("purpose")],
            },
        },
        "corpus": {
            "corpus_ref": ref("corpus"),
            "snapshot_version": 1,
            "privacy": {
                "scanner_ref": ref("scanner"),
                "policy_version_ref": ref("version"),
                "raw_pii_persisted": False,
                "local_identifiers_persisted": False,
            },
            "examples": [],
        },
        "optimizer": "labeled_few_shot",
        "baseline": {
            "subject_ref": ref("program"),
            "aggregate_score": 0.5,
            "evidence_refs": [ref("evaluation")],
        },
        "score_source": {"graph": graph},
    }
    return msgpack.packb(request)


def test_a_program_learns_from_no_score_a_policy_holds_back(doors: Doors) -> None:
    free = f"free-{doors.graph}"
    doors.system.tenants.create(free)
    for action in ("Read", "Write"):
        doors.system.rbac.add_grant(
            f"graph-access:{doors.graph}", {"Graph": free}, action
        )
    # A score without a value: the refusal that names it shows that the scores are read.
    doors.system.nodes.add(
        f"{doors.label}-score", {"type": "Score", "_shared_scope": "org"}
    )
    person = doors.engine.client(free, agent_id=doors.who)

    def submit(_doors: Doors) -> Any:
        request = _optimization(doors.graph)
        return person.jobs.submit_program_optimization(free, request)

    try:
        with pytest.raises(Exception, match=f"SCORE_OUT_OF_RANGE.*{doors.label}-score"):
            submit(doors)
        BINDING["mask"](doors)
        with pytest.raises(Exception, match=REFUSED) as refused:
            submit(doors)
        assert f"{doors.label}-score" not in str(refused.value)
    finally:
        person.close()


@pytest.mark.parametrize("policy", list(BINDING))
def test_a_branch_keeps_the_policies_of_its_own_graph(
    doors: Doors, policy: str
) -> None:
    """The rows of a branch are in a graph of their own, whose policies bind there."""
    name = f"feature/{doors.label.lower()}"
    branch = {"tenant": TEST_TENANT, "graph": doors.graph, "branch": name}
    held = f"{doors.label}-held"

    def write(client: SyncMedullaClient, method: str, node: str, row: Any) -> Any:
        params = {"node_id": node}
        if row is not None:
            params["properties_msgpack"] = msgpack.packb(row, use_bin_type=True)
        mutation = {"method": method, "params": params}
        return client._send("BranchWrite", {**branch, "mutation": mutation})

    doors.reader._send(
        "CreateBranch", {"tenant": TEST_TENANT, "graph": doors.graph, "name": name}
    )
    row = {"email": doors.secret["us"], "region": "us", "_shared_scope": "org"}
    told = write(doors.system, "AddNode", held, {"type": doors.label, **row})
    target = told["target_graph"]
    for action in ("Read", "Write"):
        doors.system.rbac.add_grant(
            f"graph-access:{doors.graph}", {"Graph": target}, action
        )
    write(doors.reader, "AddNode", "own", {"type": "Note"})
    in_branch = doors.engine.client(target)
    try:
        version = told["commit"]["engine_version"]

        def read(asked: Doors) -> Any:
            at = {**branch, "engine_version": version}
            return asked.reader._send("BranchReadAt", at)

        def diff(asked: Doors) -> Any:
            return asked.reader._send("BranchDiff", branch)

        def merge(asked: Doors) -> Any:
            into = {"source": name, "target": "main"}
            where = {"tenant": TEST_TENANT, "graph": doors.graph}
            return asked.reader._send("BranchMerge", {**where, **into})

        for ask in (read, diff):
            assert held in _text(ask(doors))
        BINDING[policy](dataclasses.replace(doors, system=in_branch))
        for ask in (read, diff):
            _refusal(doors, ask, REFUSED)
        # A merge reads the rows of the branch, and writes over those of its target.
        _refusal(doors, merge, REFUSED)
        for method, node, new in (
            ("RemoveNode", "own", None),
            ("RemoveNode", held, None),
            ("AddNode", held, {"type": doors.label, "email": "mine"}),
        ):
            _refusal(
                doors,
                lambda d, m=method, n=node, r=new: write(d.reader, m, n, r),
                REFUSED,
            )
        kept = in_branch.nodes.properties(held)
        assert kept["email"] == doors.secret["us"]
        write(doors.system, "RemoveNode", "own", None)
    finally:
        in_branch.close()


def test_a_statement_tells_nothing_of_a_row_the_filter_hides(doors: Doors) -> None:
    """Not by an error, nor by the type or the name of a column."""
    hidden = f"zip-{uuid.uuid4().hex}"
    for at in range(40):
        doors.system.nodes.add(
            f"{doors.label}-zip-{at}",
            {"type": "Z", "region": "eu", "zip": "5", "_shared_scope": "org"},
        )
    row = {"type": "Z", "region": "us", "zip": hidden, "hidden_key": "x"}
    doors.system.nodes.add(f"{doors.label}-hidden", {**row, "_shared_scope": "org"})
    # No index answers this filter, so the engine reads the hidden row too.
    _policy(doors, "region", kind="row_filter", predicate="region <> 'us'")
    told = []
    for statement in (
        "SELECT id, zip FROM nodes WHERE type = 'Z' AND zip = 5",
        "SELECT id, zip FROM nodes WHERE zip = 5",
        "SELECT id, zip FROM nodes WHERE zip < 6",
    ):
        with contextlib.suppress(Exception):
            told.append(_text(doors.sql(statement)))
            continue
        with pytest.raises(Exception) as refused:
            doors.sql(statement)
        assert hidden not in str(refused.value), statement
    assert len(told) == 3, told
    errors = set()
    for statement in (
        "SELECT hidden_key FROM nodes",
        "SELECT never_there FROM nodes",
        "SELECT id FROM nodes WHERE note = 1",
        "SELECT id FROM nodes WHERE id = 1",
    ):
        with pytest.raises(Exception) as refused:
            doors.sql(statement)
        errors.add(str(refused.value))
    assert len(errors) == 1, errors
    for held in (doors.label, "note-", "Valid", hidden):
        assert held not in str(errors)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.13")
def test_a_filter_that_cannot_work_is_refused_when_it_is_stored(doors: Doors) -> None:
    read = _sql("id, note", " ORDER BY id")(doors)
    before = _text(doors.sql(read))
    for predicate, code, named in (
        ("Region IS NULL", "POLICY_NAME_UNKNOWN", "'region'"),
        ("regoin = 'eu' OR id = 'x'", "POLICY_NAME_UNKNOWN", "'region'"),
        ('region <> "us"', "INVALID_ARGUMENT", "single quotes"),
        ("lower(region) = 'eu'", "INVALID_ARGUMENT", "policy-"),
    ):
        with pytest.raises(Exception) as refused:
            _policy(doors, "region", kind="row_filter", predicate=predicate)
        assert code in str(refused.value), refused.value
        assert named in str(refused.value), refused.value
    # None of them was stored, so none of them binds.
    assert _text(doors.sql(read)) == before


#: Each way a writer stores the properties of one node, by name.
STORES: dict[str, Callable[[Doors, str, dict[str, Any]], object]] = {
    "node": lambda d, n, row: d.system.nodes.add(n, row),
    "batch": lambda d, n, row: d.system.lifecycle.batch_update(
        [{"op": "upsert_node", "id": n, "properties": row}]
    ),
    "envelope": lambda d, n, row: d.system.changes.apply(
        envelope(
            d.graph,
            ("AddNode", {"node_id": n, "properties_msgpack": msgpack.packb(row)}),
        )
    ),
    "transaction": lambda d, n, row: _committed(
        d, lambda txn: d.system.txn.add_node(txn, n, row)
    ),
    "cypher": lambda d, n, row: d.system.query.cypher_write(
        "CREATE (n:QueryPolicy {"
        + ", ".join(f"{key}: {json.dumps(value)}" for key, value in row.items())
        + "})"
    ),
}
#: Each way a writer changes some fields of a stored node.
TURNS: dict[str, Callable[[Doors, str, dict[str, Any]], object]] = {
    "node": lambda d, n, to: d.system.nodes.compare_and_set(n, {}, to),
    "batch": STORES["batch"],
    "envelope": lambda d, n, to: d.system.changes.apply(
        envelope(d.graph, ("CompareAndSetNodeFields", _turn(n, to)))
    ),
    "transaction": lambda d, n, to: _committed(
        d, lambda txn: d.system.txn.cas(txn, n, {}, to)
    ),
    "envelope-in-two": lambda d, n, to: d.system.changes.apply(
        envelope(
            d.graph,
            ("CompareAndSetNodeFields", _turn(n, {"note": "first"})),
            ("CompareAndSetNodeFields", _turn(n, to)),
            ("CompareAndSetNodeFields", _turn(n, {"note": "last"})),
        )
    ),
}


def _turn(node: str, to: dict[str, Any]) -> dict[str, Any]:
    return {
        "node_id": node,
        "conditions_msgpack": msgpack.packb({}),
        "updates_msgpack": msgpack.packb(to),
    }


def _committed(doors: Doors, stage: Callable[[Any], object]) -> object:
    txn = doors.system.txn.begin(graph=doors.graph)
    stage(txn)
    return doors.system.txn.commit(txn)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.13")
@pytest.mark.parametrize("way", sorted(STORES))
def test_every_way_to_store_a_filter_refuses_one_that_cannot_work(
    doors: Doors, way: str
) -> None:
    before = _text(doors.sql(_sql("id, note", " ORDER BY id")(doors)))
    row = {"type": "QueryPolicy", "kind": "row_filter", "tag": "t"}
    node = f"policy-{uuid.uuid4().hex}"
    with pytest.raises(Exception, match="POLICY_NAME_UNKNOWN") as refused:
        STORES[way](doors, node, {**row, "predicate": "regoin IS NULL"})
    assert "schema of the graph" in str(refused.value), refused.value
    assert not doors.system.nodes.has(node)
    assert _text(doors.sql(_sql("id, note", " ORDER BY id")(doors))) == before
    STORES[way](doors, node, {**row, "predicate": "region = 'eu'"})


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.13")
@pytest.mark.parametrize("way", sorted(TURNS))
def test_a_mask_does_not_turn_into_a_filter_that_cannot_work(
    doors: Doors, way: str
) -> None:
    node = f"policy-{uuid.uuid4().hex}"
    row = {"type": "QueryPolicy", "kind": "mask", "tag": "t", "transform": "nullify"}
    doors.system.nodes.add(node, {**row, "predicate": "regoin IS NULL"})
    with pytest.raises(Exception, match="POLICY_NAME_UNKNOWN"):
        TURNS[way](doors, node, {"kind": "row_filter"})
    assert doors.system.nodes.properties(node)["kind"] == "mask"
    TURNS[way](doors, node, {"kind": "row_filter", "predicate": "region = 'eu'"})


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.13")
@pytest.mark.parametrize("way", ["sparql-insert", "rdf-staged"])
def test_rdf_has_no_word_for_a_policy(doors: Doors, way: str) -> None:
    before = _text(doors.sql(_sql("id, note", " ORDER BY id")(doors)))
    word, node = "http://example.org/", f"urn:policy:{uuid.uuid4().hex}"
    row = {"kind": "row_filter", "tag": "t", "predicate": "regoin IS NULL"}
    triples = f"<{node}> <{RDF_TYPE}> <{word}QueryPolicy> .\n" + "".join(
        f'<{node}> <{word}{key}> "{value}" .\n' for key, value in row.items()
    )
    if way == "rdf-staged":
        doors.system.rdf.add_triples_chunked(
            [triples.encode()],
            graph=doors.graph,
            media_type="application/n-triples",
            mode="merge",
        )
    else:
        doors.system.apply_mutation(UPDATE, f"INSERT DATA {{ {triples} }}")
    stored = doors.system.nodes.properties(f"<{node}>")
    assert stored["type"] != "QueryPolicy" and not row.keys() & stored.keys(), stored
    assert _text(doors.sql(_sql("id, note", " ORDER BY id")(doors))) == before


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.5")
def test_an_explained_statement_does_not_tell_the_row_filter(doors: Doors) -> None:
    hidden = f"{doors.label}-us"
    _policy(doors, "region", kind="row_filter", predicate=f"id NOT IN ('{hidden}')")
    told = _uql(doors, f"EXPLAIN MATCH (:{doors.label})")["Explain"]
    assert [one["kind"] for one in told["applied_policies"]] == ["row_filter"], told
    assert hidden not in str(told), told


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.13")
@pytest.mark.parametrize("more", [0, 1200], ids=["few-rows", "over-a-thousand"])
def test_a_plan_tells_nothing_of_a_row_the_filter_hides(
    doors: Doors, more: int
) -> None:
    """Not by a row, nor by an error, nor by the type of a column only it widens."""
    label, hidden = f"{doors.label}Zip", f"zip-{uuid.uuid4().hex}"
    row = {"type": label, "region": "eu", "zip": "7", "size": 7, "_shared_scope": "org"}
    told = {"region": "us", "zip": hidden, "size": hidden, "hidden_key": hidden}
    rows = [(f"{label}-{at}", row) for at in range(40 + more)]
    for name, properties in [*rows, (f"{label}-hidden", row | told)]:
        doors.system.nodes.add(name, properties)

    def asks(prop: str) -> list[Callable[[], Any]]:
        above = {"Filter": {"preds": [{"GtNum": {"prop": prop, "n": 5.0}}]}}
        of_label = {"Filter": {"preds": [{"Eq": {"prop": "type", "value": label}}]}}
        scan = {"Scan": {"label": label}}
        plans = ([scan, above], [above], [of_label, above], [above, of_label, above])
        return [
            lambda: _uql(doors, f"MATCH (:{label}) |> WHERE {prop} > 5"),
            lambda: _uql(doors, f"MATCH (:{label}) WHERE {prop} > 5"),
            lambda: _uql(doors, f"WHERE {prop} > 5 |> LIMIT 5000"),
            *(
                lambda ops=ops: doors.native("UnifiedQuery", plan={"ops": ops})
                for ops in plans
            ),
        ]

    # Without the policy the text of that row refuses the comparison, and says so.
    with pytest.raises(Exception, match=hidden):
        asks("zip")[0]()
    BINDING["row_filter"](doors)
    for prop, found in (("zip", True), ("size", True), ("hidden_key", False)):
        for ask in asks(prop):
            answer = _text(ask())
            assert hidden not in answer and f"{label}-hidden" not in answer
            assert (f"{label}-39" in answer) is found, (prop, answer[:300])


def _shape(doors: Doors, label: str) -> None:
    """A shape that drops the drafts of this label from every result."""
    shape = f"""
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix : <https://knuckles-team.github.io/ontology/core#> .
:NoDraft a sh:NodeShape ;
    sh:targetClass :{label} ;
    sh:not [ sh:property [ sh:path :status ; sh:hasValue "draft" ] ] .
"""
    doors.system.nodes.add(
        f"shape-{uuid.uuid4().hex[:8]}",
        {
            "type": "QueryPolicy",
            "kind": "shape",
            "shape_turtle": shape,
            "effect": "filter",
        },
    )


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.13")
def test_an_error_under_a_shape_quotes_no_value(doors: Doors) -> None:
    """A shape judges the result, so a condition meets the row and quotes nothing."""
    label, held = f"{doors.label}Zip", f"zip-{uuid.uuid4().hex}"
    row = {"type": label, "zip": held, "_shared_scope": "org"}
    doors.system.nodes.add(f"{label}-draft", row | {"status": "draft"})
    asks: tuple[Callable[[], Any], ...] = (
        lambda: _uql(doors, f"MATCH (:{label}) |> WHERE zip > 5"),
        lambda: doors.native(
            "UnifiedQuery",
            plan={
                "ops": [
                    {"Scan": {"label": label}},
                    {"Filter": {"preds": [{"GtNum": {"prop": "zip", "n": 5.0}}]}},
                ]
            },
        ),
    )
    for ask in asks:
        with pytest.raises(Exception, match=held):
            ask()
    _shape(doors, label)
    assert f"{label}-draft" not in _text(_uql(doors, f"MATCH (:{label})"))
    for ask in asks:
        with pytest.raises(Exception, match="cannot be judged") as refused:
            ask()
        assert held not in str(refused.value)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R022")
def test_as_of_alone_keeps_the_rules_of_a_row(doors: Doors) -> None:
    """It reads what `MATCH ()` reads, less the rows out of their time. Of a marked row
    both tell the id and nothing it holds."""
    label, now = doors.label, int(time.time() * 1000)
    tag = f"tag.{uuid.uuid4().hex[:8]}"
    doors.system.nodes.add(f"marking:{tag}", {"type": "Marking"})
    for name, properties in {
        "marked": {"_markings": [tag], "status": "draft"},
        "ended": {"valid_from": 0, "valid_until": now - 60_000},
        "coming": {"valid_from": now + 60_000},
        "draft": {"status": "draft"},
        "plain": {},
    }.items():
        row = {"type": label, "_shared_scope": "org"} | properties
        doors.system.nodes.add(f"{label}-{name}", row)

    def told() -> set[str]:
        text = _text(_uql(doors, f"AS OF @{now}"))
        names = ("marked", "ended", "coming", "draft", "plain")
        return {name for name in names if f"{label}-{name}" in text}

    assert told() == {"marked", "draft", "plain"}
    drafts = _text(_uql(doors, "WHERE status = 'draft'"))
    assert f"{label}-draft" in drafts and f"{label}-marked" not in drafts
    _shape(doors, label)
    assert told() == {"marked", "plain"}
    BINDING["row_filter"](doors)
    with pytest.raises(Exception, match=REFUSED):
        told()


def test_no_step_of_a_plan_meets_a_row_the_filter_hides(doors: Doors) -> None:
    """A step that fails on an empty input counts the rows that remain."""
    doors.system.nodes.add(
        f"{doors.label}-alone",
        {"type": f"{doors.label}Alone", "region": "us", "_shared_scope": "org"},
    )
    BINDING["row_filter"](doors)
    for last in ("", " |> WHERE region = 'eu'"):
        text = f"MATCH (:{doors.label}Alone) |> REQUIRE NONEMPTY 'NOTHING_HERE'{last}"
        with pytest.raises(Exception, match="NOTHING_HERE"):
            _uql(doors, text)
        text = f"MATCH (:{doors.label}) |> REQUIRE NONEMPTY 'NOTHING_HERE'{last}"
        assert f"{doors.label}-eu" in _text(_uql(doors, text))


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R022")
@pytest.mark.parametrize("bound", [False, True], ids=["no-policy", "row-filter"])
def test_an_empty_step_makes_no_later_step_read_the_graph(
    doors: Doors, bound: bool
) -> None:
    """A step behind another one narrows what it is given, also when that is nothing."""
    label = doors.label
    hidden = {"type": f"{label}Alone", "region": "us", "note": "kept"}
    doors.system.nodes.add(f"{label}-alone", hidden | {"_shared_scope": "org"})
    one, alone = f"MATCH (:{label})", f"MATCH (:{label}Alone)"
    where, eu = "WHERE note IS NOT NULL", "WHERE region = 'eu'"
    # What a cut left is filtered no more under a policy: such a plan refuses.
    cuts = [
        f"{one} |> LIMIT 0 |> {where}",
        f"{one} |> SKIP 90000 |> {where}",
        f"{one} |> LIMIT 0 |> {eu} |> {where}",
        f"{one} |> LIMIT 0 |> {where} |> ORDER BY region |> LIMIT 5",
        f"{one} |> LIMIT 0 |> AS OF @4000000000",
    ]
    empty = [
        f"{alone} |> {eu} |> {where}",
        f"MATCH (:{label}None) |> {where}",
        f"{one} |> WHERE region = 'nowhere' |> {where}",
        f"{one} |> WHERE region = 'nowhere' |> {where} |> ORDER BY region |> LIMIT 5",
    ]
    if bound:
        BINDING["row_filter"](doors)
        # The policy leaves nothing of this label.
        empty += [f"{alone} |> {where}", f"{alone} |> {where} |> {where}"]
        for text in cuts:
            with pytest.raises(Exception, match=REFUSED):
                _uql(doors, text)
    else:
        assert f"{label}-alone" in _text(_uql(doors, f"{alone} |> {where}"))
        empty += cuts
    for text in empty:
        told = _text(_uql(doors, text))
        assert f"{label}-" not in told, (text, told)
        with pytest.raises(Exception, match="NOTHING_HERE"):
            _uql(doors, f"{text} |> REQUIRE NONEMPTY 'NOTHING_HERE'")
    scan, any_row = {"Scan": {"label": f"{label}Alone"}}, {"Filter": {"preds": []}}
    of_eu = {"Filter": {"preds": [{"Eq": {"prop": "region", "value": "eu"}}]}}
    told = _text(doors.native("UnifiedQuery", plan={"ops": [scan, of_eu, any_row]}))
    assert f"{label}-" not in told, told
    # The first step of a plan still reads the graph.
    first = _text(doors.native("UnifiedQuery", plan={"ops": [any_row]}))
    assert f"{label}-eu" in first and (f"{label}-us" in first) is not bound


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R022")
def test_a_text_begins_with_any_step_that_can_read_the_graph(doors: Doors) -> None:
    """Alone and before another step, each one reads the graph as the first step."""
    label = doors.label
    rows = {
        "claim": {"type": f"{label}Claim", "confidence": 0.5},
        "for": {"type": f"{label}Evidence", "confidence": 0.9},
        "against": {"type": f"{label}Evidence", "confidence": 0.9},
    }
    for name, row in rows.items():
        doors.system.nodes.add(f"{label}-{name}", row | {"_shared_scope": "org"})
    for name, relation in (("for", "SUPPORTS"), ("against", "CONTRADICTS")):
        doors.system.edges.add(
            f"{label}-{name}", f"{label}-claim", {"relationship": relation}
        )
    ahead = int(time.time() * 1000) + 3_600_000
    for text, found in {
        "WHERE region = 'us'": "us",
        f"AS OF @{ahead}": "us",
        f"VALID AS OF @{ahead}": "us",
        f"AS OF TX @{ahead}": "us",
        f"REASON <http://example.org/{label}Claim>": "claim",
        f"EVIDENCE FOR '{label}-claim'": "for",
        f"CONTRADICTS '{label}-claim'": "against",
        f"SUPPORTED BY '{label}-for'": "claim",
        f"EXPLAIN BELIEF '{label}-claim'": "claim",
        f"BELIEF AS OF @{ahead}": "claim",
    }.items():
        for asked in (text, f"{text} |> LIMIT 1000"):
            told = _text(_uql(doors, asked))
            assert f"{label}-{found}" in told, (asked, told)
            assert "UQL_W_" not in told, (asked, told)
    # Behind an empty step, SQL and the rules infer nothing either.
    for statement in (
        f"SELECT id FROM (SELECT id FROM nodes WHERE type = '{label}' LIMIT 0) AS none"
        " WHERE id IS NOT NULL",
        f"WITH none AS (SELECT id FROM nodes WHERE type = '{label}None')"
        " SELECT id FROM none WHERE id IS NOT NULL",
    ):
        assert f"{label}-" not in _text(doors.sql(statement))
    chain = [("NoSuchRelation", "SUPPORTS", "inferred")]
    told = doors.system.reasoning.reason(property_chains=chain)
    assert told["inferred_count"] == 0


def test_no_later_scan_of_a_plan_lifts_the_row_filter(doors: Doors) -> None:
    """A scan drops the rows it is given and reads the graph again."""
    label = doors.label
    alone = f"{label}-alone"
    doors.system.nodes.add(
        alone, {"type": f"{label}Alone", "region": "us", "_shared_scope": "org"}
    )
    one, hidden = f"MATCH (:{label})", f"MATCH (:{label}Alone)"
    eu, us = f"{label}-eu", f"{label}-us"
    where, first = " |> WHERE region = 'eu'", " |> WHERE note IS NOT NULL"
    scan, every = {"Scan": {"label": label}}, {"ScanAll": {}}
    limit = {"Limit": {"k": 1000}}
    texts = (
        f"{one} |> {one}",
        f"{one}{first} |> {one}",
        f"{one}{first} |> {one}{first}",
        f"{one} |> LIMIT 5 |> {one}",
        f"{one} |> {one} |> {one}",
        "MATCH ()",
        f"{one} |> MATCH ()",
        f"{one}{first} |> MATCH ()",
    )
    plans = ([scan, scan], [every], [scan, every], [every, scan], [scan, limit, every])
    asks: list[Callable[[], Any]] = [
        *(lambda t=text: _uql(doors, t) for text in texts),
        *(lambda p=ops: doors.native("UnifiedQuery", plan={"ops": p}) for ops in plans),
    ]
    sources = (
        {"ScanEdges": {"rel": None, "preds": []}},
        {"Expand": {"rel": None, "dir": "Out", "min": 1, "max": 2, "edge_preds": []}},
        {"FuseRrf": {"branches": [[every], [scan]], "k": 60}},
    )
    lets = (
        f"LET a = {one}; LET b = {one}; UNION (a, b)",
        f"LET a = {one}; FROM a |> {one}",
    )
    opening: list[Callable[[], Any]] = [
        *(
            lambda s=step: doors.native("UnifiedQuery", plan={"ops": [scan, s]})
            for step in sources
        ),
        *(lambda t=text: _uql(doors, t) for text in lets),
    ]
    for ask in asks:
        assert us in _text(ask())
    # Each is answered while no policy binds, so it is the policy that refuses it.
    for ask in opening:
        ask()
    BINDING["row_filter"](doors)
    for at, ask in enumerate(asks):
        told = _text(ask())
        assert eu in told and us not in told and alone not in told, (at, told)
    # A step that fails on an empty input counts the rows of the scan before it.
    for text in (
        f"{one} |> {hidden} |> REQUIRE NONEMPTY 'NOTHING_HERE'",
        f"{one}{first} |> {hidden} |> REQUIRE NONEMPTY 'NOTHING_HERE'{where}",
        f"{one} |> REQUIRE NONEMPTY 'A' |> {hidden} |> REQUIRE NONEMPTY 'NOTHING_HERE'",
    ):
        with pytest.raises(Exception, match="NOTHING_HERE"):
            _uql(doors, text)
    # A step that opens a source of its own is refused.
    for ask in opening:
        with pytest.raises(Exception, match=REFUSED) as refused:
            ask()
        assert us not in str(refused.value)
