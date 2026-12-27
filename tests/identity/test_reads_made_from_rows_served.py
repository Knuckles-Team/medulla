"""An answer the engine makes from rows holds only what its caller may read.

A status, a skeleton, a count, a stream and a list are no rows themselves, and each is
made from rows somebody can have closed (MEDULLA-IDENTITY-R944). The policies of a graph
bind every plan of it, also for a caller who does not see the row of the policy
(MEDULLA-FEDERATED-QUERY-R706).
"""

from __future__ import annotations

import hashlib
import os
import re
import time
import uuid
from collections.abc import Callable, Iterator
from dataclasses import dataclass
from typing import Any

import msgpack
import pytest
from conftest import NAMED_ACTIONS, register_commons_agents, request_context

from identity.row_sight_setup import MARKING, _text, register_marking
from medulla.client import EngineResponseError, SyncMedullaClient

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R944")

COMMONS = "__commons__"
#: The keys that close a row to the reader, by the leg of the rule that closes it.
CLOSED: dict[str, dict[str, Any]] = {
    "private": {"_shared_scope": "private"},
    "marked": {"_shared_scope": "org", "_markings": [MARKING]},
    "sourced": {
        "_shared_scope": "org",
        "source_access_public": False,
        "source_access_read_roles": ["nobody"],
    },
}
OPEN = {"_shared_scope": "org"}


def _connect(graph: str, **context: Any) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(**context),
    )


@dataclass
class People:
    """A graph with a writer and a reader of it, and a stranger to it."""

    graph: str
    system: SyncMedullaClient
    author: SyncMedullaClient
    reader: SyncMedullaClient
    stranger: SyncMedullaClient

    def ask(self, client: SyncMedullaClient, method: str, **params: Any) -> Any:
        answer = client._send(method, params, self.graph)
        if isinstance(answer, (bytes, bytearray)):
            return msgpack.unpackb(answer, raw=False)
        return answer


@pytest.fixture
def people(start_medulla_server: object) -> Iterator[People]:
    word = uuid.uuid4().hex[:12]
    graph = f"made-from-rows-{word}"
    names = [f"usr:{who}-{word}" for who in ("author", "reader", "stranger")]
    marked = ["*", *NAMED_ACTIONS, f"marking:{MARKING}"]
    system = _connect(graph, scopes=marked)
    system.tenants.create(graph)
    register_marking(system, MARKING)
    register_commons_agents(*names[:2], graph=graph)
    register_commons_agents(names[2])
    others = [
        _connect(graph, agent_id=names[0], scopes=marked),
        _connect(graph, agent_id=names[1]),
        _connect(graph, agent_id=names[2]),
    ]
    try:
        yield People(graph, system, *others)
    finally:
        for client in (system, *others):
            client.close()


def _close(client: SyncMedullaClient, node: str) -> None:
    """The owner of a row closes it to everybody else."""
    row = client.nodes.properties(node)
    assert row is not None
    # Transaction time is the engine's to say.
    own = {key: value for key, value in row.items() if not key.startswith("tx_")}
    client.nodes.add(node, {**own, "_shared_scope": "private"})


def _projected(people: People) -> int:
    """The version of the graph, once the projection that follows the writes has it."""
    read = people.ask(people.system, "Uql", text="MATCH (:Claim)", params={})
    newest = read["Rows"]["snapshot_revision"]
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        try:
            told = people.ask(people.system, "StaleMaterializations")
        except EngineResponseError as early:
            assert "ENGINE_UNAVAILABLE" in str(early)
        else:
            if told["source_graph_version"] >= newest:
                return told["source_graph_version"]
        time.sleep(0.05)
    raise AssertionError(f"the projection did not reach version {newest}")


def _opaque(node: str) -> str:
    return f"eg:reasoning:{hashlib.sha256(node.encode()).hexdigest()}"


def _derive(people: People, name: str, base: str, keys: dict[str, Any]) -> None:
    """A summary made from `base`, stale since `base` was written again."""
    people.author.nodes.add(name, {"type": "Summary", "text": name, **keys})
    people.author.edges.add(name, base, {"relationship": "DERIVED_FROM"})


@pytest.mark.parametrize("closed", list(CLOSED))
def test_a_materialization_of_a_closed_row_is_told_to_nobody_else(
    people: People, closed: str
) -> None:
    """Neither by the id of the row nor by the opaque identity of it."""
    people.author.nodes.add("base", {"type": "Claim", "text": "a", **OPEN})
    _derive(people, "open", "base", OPEN)
    _derive(people, "shut", "base", CLOSED[closed])
    people.author.nodes.add("base", {"type": "Claim", "text": "b", **OPEN})
    ids = {name: _opaque(name) for name in ("open", "shut")}
    version = _projected(people)

    def stale(client: SyncMedullaClient) -> set[str]:
        return set(people.ask(client, "StaleMaterializations")["ids"])

    def status(client: SyncMedullaClient, node: str) -> Any:
        return people.ask(client, "MaterializationStatus", id=node)["status"]

    assert set(ids.values()) <= stale(people.system)
    seen = stale(people.reader)
    # The content of a marked row is withheld; that the row is there is not.
    there = closed == "marked"
    assert ids["open"] in seen
    assert (ids["shut"] in seen) == there
    for name in ("shut", ids["shut"]):
        assert status(people.system, name) == status(people.system, "open")
        assert status(people.system, name) is not None
        assert (status(people.reader, name) is not None) == there
        assert status(people.reader, f"never-{name}") is None
    if there:
        return
    for name in ("shut", ids["shut"]):
        answers = []
        for asked in (name, "never"):
            try:
                answer = people.ask(
                    people.reader,
                    "RecomputeMaterialization",
                    derived_id=asked,
                    expected_source_graph_version=version,
                )
            except EngineResponseError as refused:
                answer = str(refused)
                assert "INTERNAL" not in answer
            assert ids["shut"] not in _text(answer)
            answers.append(_text(answer).replace(_opaque("never"), ""))
        assert answers[0] == answers[1]


def test_a_recompute_names_no_hidden_dependency(people: People) -> None:
    people.author.nodes.add("seen", {"type": "Claim", **OPEN})
    people.author.nodes.add("hidden", {"type": "Claim", **CLOSED["private"]})
    _derive(people, "open", "seen", OPEN)
    people.author.edges.add("open", "hidden", {"relationship": "DERIVED_FROM"})

    def refs(client: SyncMedullaClient, change: str) -> str:
        # A changed premise makes the row stale, which a recompute needs.
        people.author.nodes.add("seen", {"type": "Claim", "text": change, **OPEN})
        version = _projected(people)
        return _text(
            people.ask(
                client,
                "RecomputeMaterialization",
                derived_id="open",
                expected_source_graph_version=version,
            )
        )

    told = refs(people.reader, "b")
    assert _opaque("seen") in told
    assert _opaque("hidden") not in told
    assert _opaque("hidden") in refs(people.system, "c")


LEVELS = (None, "Full", "Skeleton", "ExistenceOnly")


@pytest.mark.parametrize("level", LEVELS)
@pytest.mark.parametrize("closed", list(CLOSED))
def test_an_explanation_names_no_closed_premise(
    people: People, closed: str, level: str | None
) -> None:
    """A closed premise is counted at most, and a closed root is no belief."""
    word = f"premise-{uuid.uuid4().hex}"
    people.author.nodes.add("root", {"type": "Claim", "text": "root", **OPEN})
    people.author.nodes.add("plain", {"type": "Claim", "text": "plain", **OPEN})
    people.author.nodes.add(
        word, {"type": "Claim", "text": f"text of {word}", **CLOSED[closed]}
    )
    for source in ("plain", word):
        people.author.edges.add(source, "root", {"relationship": "SUPPORTS"})
        people.author.edges.add("root", source, {"relationship": "DERIVED_FROM"})

    def explain(client: SyncMedullaClient, node: str) -> str:
        return _text(
            people.ask(client, "ExplainBelief", node_id=node, disclosure_level=level)
        )

    told = explain(people.reader, "root")
    assert f"text of {word}" not in told
    if closed == "marked":
        return
    assert word not in told
    absent = f"never-{uuid.uuid4().hex}"
    asked = explain(people.reader, word).replace(word, absent)
    assert asked == explain(people.reader, absent)


def test_a_count_of_classes_counts_the_rows_of_the_caller(people: People) -> None:
    term = "http://purl.obolibrary.org/obo/BFO_0000001"
    for index, keys in enumerate((OPEN, CLOSED["private"], CLOSED["sourced"])):
        people.author.nodes.add(f"n{index}", {"type": term, **keys})

    def counted(client: SyncMedullaClient) -> int:
        page = people.ask(
            client, "GraphSchemaClasses", kind="class", cursor=None, limit=500
        )
        (found,) = (t["node_count"] for t in page["terms"] if t["iri"] == term)
        return found

    assert counted(people.system) == 3
    assert counted(people.reader) == 1


def _stream(query: dict[str, Any]) -> dict[str, Any]:
    return {"request": {"schema_version": 1, "query": query, "batch_size": 100}}


def _streamed(answer: dict[str, Any]) -> int:
    """The rows of a stream that ends in one page: its rows carry opaque result ids."""
    cursor = answer["cursor"]
    assert cursor["exhausted"]
    refs = set(re.findall(rb"eg:result:[0-9a-f]{64}", bytes(answer["payload"])))
    assert len(refs) == cursor["row_offset"]
    return cursor["row_offset"]


#: The reads that run a plan over the rows of a graph.
PLANS: dict[str, Callable[[str], tuple[str, dict[str, Any]]]] = {
    "uql": lambda label: ("Uql", {"text": f"MATCH (:{label})", "params": {}}),
    "plan": lambda label: (
        "UnifiedQuery",
        {"plan": {"ops": [{"Scan": {"label": label}}]}},
    ),
    "stream-plan": lambda label: (
        "KnowledgeStream",
        _stream({"family": "cross_modal", "text": f"MATCH (:{label})"}),
    ),
    "stream-sql": lambda label: (
        "KnowledgeStream",
        _stream(
            {"family": "sql", "query": f"SELECT id FROM nodes WHERE type = '{label}'"}
        ),
    ),
}


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.4")
@pytest.mark.parametrize("way", list(PLANS))
def test_a_policy_binds_a_caller_who_does_not_see_its_row(
    people: People, way: str
) -> None:
    """A policy whose tag nobody registered refuses every plan, the row of it closed."""
    label = f"Bound{uuid.uuid4().hex[:8]}"
    people.author.nodes.add("n0", {"type": label, "region": "eu", **OPEN})
    method, params = PLANS[way](label)
    people.ask(people.reader, method, **params)
    people.system.nodes.add(
        "policy-closed",
        {
            "type": "QueryPolicy",
            "kind": "mask",
            "tag": f"pii.{uuid.uuid4().hex[:8]}",
            "method": "redact",
            "principals_exempt": [],
            **CLOSED["private"],
        },
    )
    with pytest.raises(EngineResponseError, match="POLICY_TAG_UNKNOWN"):
        people.reader.nodes.properties("policy-closed")
    with pytest.raises(EngineResponseError, match="POLICY_TAG_UNKNOWN"):
        people.ask(people.reader, method, **params)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.2")
@pytest.mark.parametrize("way", ["uql", "plan", "stream-plan"])
def test_a_row_filter_binds_every_plan(people: People, way: str) -> None:
    label = f"Filtered{uuid.uuid4().hex[:8]}"
    for region in ("eu", "us"):
        people.author.nodes.add(
            f"row-{region}", {"type": label, "region": region, **OPEN}
        )
    method, params = PLANS[way](label)

    def told() -> Any:
        answer = people.ask(people.reader, method, **params)
        if method == "KnowledgeStream":
            return _streamed(answer)
        return {row for row in ("row-eu", "row-us") if row in _text(answer)}

    assert told() == (2 if method == "KnowledgeStream" else {"row-eu", "row-us"})
    tag = f"region.{uuid.uuid4().hex[:8]}"
    people.author.nodes.add(f"marking:{tag}", {"type": "Marking", **OPEN})
    people.system.nodes.add(
        "claim",
        {
            "type": "ClassificationClaim",
            "asset": f"col:{label}.region",
            "state": "promoted",
            "categories": [tag],
            **OPEN,
        },
    )
    people.system.nodes.add(
        "policy-filter",
        {
            "type": "QueryPolicy",
            "kind": "row_filter",
            "tag": tag,
            "predicate": "region = 'eu'",
            **CLOSED["private"],
        },
    )
    assert told() == (1 if method == "KnowledgeStream" else {"row-eu"})


@pytest.mark.parametrize("family", ["graph", "cross_modal", "sql"])
def test_a_stream_of_rows_holds_the_rows_of_the_caller(
    people: People, family: str
) -> None:
    label = f"Streamed{uuid.uuid4().hex[:8]}"
    for kind, keys in {"open": OPEN, **CLOSED}.items():
        people.author.nodes.add(f"{kind}-row", {"type": label, **keys})
    # The engine takes no request of another tenant, so System writes the row.
    foreign = {"_owner_id": "usr:elsewhere", "tenant": f"other-{label}", **OPEN}
    rows = people.system.nodes.count()
    people.system.nodes.add("foreign-row", {"type": label, **foreign})
    assert people.system.nodes.count() == rows + 1
    query = {
        "graph": {"label": label, "limit": 100},
        "cross_modal": {"text": f"MATCH (:{label})"},
        "sql": {"query": f"SELECT id FROM nodes WHERE type = '{label}'"},
    }[family]

    def told(client: SyncMedullaClient) -> int:
        params = _stream({"family": family, **query})
        return _streamed(people.ask(client, "KnowledgeStream", **params))

    # Not even System reads the row of another tenant, which the count of the rows holds.
    assert told(people.system) == 1 + len(CLOSED)
    assert told(people.reader) == 1


def test_a_stream_gives_the_result_of_a_job_to_its_submitter_only(
    people: People,
) -> None:
    capability = f"closed-job-{uuid.uuid4().hex}"
    kind = {
        "MineAssociate": {
            "transactions": [["a", "b"]],
            "min_support": 0.1,
            "min_confidence": 0.5,
            "algorithm": "fpgrowth",
        }
    }
    job = people.author.jobs.submit(
        people.graph, kind, required_capabilities=[capability]
    )
    query = _stream({"family": "job", "job_id": job["job_id"]})

    def answer(client: SyncMedullaClient, params: dict[str, Any]) -> str:
        with pytest.raises(EngineResponseError) as refused:
            people.ask(client, "KnowledgeStream", **params)
        return str(refused.value).replace(job["job_id"], "")

    absent = _stream({"family": "job", "job_id": "never"})
    foreign = answer(people.reader, query)
    assert "INTERNAL" not in foreign
    assert foreign == answer(people.reader, absent).replace("never", "")
    assert answer(people.author, query) != foreign


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R102.6")
def test_a_shared_value_needs_the_graph_it_is_shared_in(people: People) -> None:
    key = {"namespace": "made-from-rows", "key": "k", "shared": True}
    people.author._send("KvPut", {**key, "value": b"red"}, people.graph)
    assert "red" in _text(people.reader._send("KvGet", key, people.graph))
    for method, params in (
        ("KvGet", key),
        ("KvPut", {**key, "value": b"blue"}),
        ("KvDelete", key),
        ("KvCas", {**key, "expected_version": 1, "new": b"blue"}),
        (
            "KvScan",
            {
                "namespace": key["namespace"],
                "prefix": "",
                "limit": 9,
                "shared": True,
            },
        ),
    ):
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED") as refused:
            people.stranger._send(method, params, people.graph)
        assert "red" not in str(refused.value)
    assert "red" in _text(people.reader._send("KvGet", key, people.graph))


@pytest.mark.spec("MEDULLA-PLACEMENT-R751.754")
def test_a_schedule_whose_row_is_closed_is_listed_to_nobody_else(
    people: People,
) -> None:
    spec = {"cron": {"minute": "0", "hour": "3"}}
    for name in ("open", "shut"):
        people.author.jobs.schedule_create(
            people.graph, name, spec, "association.refresh"
        )
    (row,) = (n for n, _ in people.system.nodes.list() if n.endswith(":shut"))

    def op(client: SyncMedullaClient, kind: str, **more: Any) -> Any:
        body = {"op": {kind: {"graph": people.graph, **more}}}
        return people.ask(client, "AnalyticsJob", **body)

    def names(client: SyncMedullaClient) -> list[str]:
        return [
            s["schedule"]["name"] if "schedule" in s else s["name"]
            for s in op(client, "ScheduleList")["schedules"]
        ]

    assert names(people.reader) == ["open", "shut"]
    _close(people.author, row)
    assert names(people.reader) == ["open"]
    assert names(people.author) == ["open", "shut"]
    asks: dict[str, dict[str, Any]] = {
        "ScheduleGet": {},
        "ScheduleTicks": {},
        "ScheduleUpdate": {"spec": spec, "task_kind": "association.refresh"},
        "ScheduleDelete": {},
        "SchedulePause": {},
        "ScheduleResume": {},
    }
    for kind, more in asks.items():
        answers = []
        for name in ("shut", "never"):
            with pytest.raises(EngineResponseError, match="SCHEDULE_NOT_FOUND") as no:
                op(people.reader, kind, name=name, **more)
            answers.append(str(no.value).replace(name, ""))
        assert answers[0] == answers[1]
    assert names(people.author) == ["open", "shut"]
    window = {"from_ms": 1_800_000_000_000, "to_ms": 1_800_000_000_000 + 3 * 86_400_000}
    calendar = _text(op(people.reader, "ScheduleCalendar", **window))
    assert ":open" in calendar or "open" in calendar
    assert "shut" not in calendar
    assert "shut" in _text(op(people.author, "ScheduleCalendar", **window))


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R792")
def test_an_action_whose_row_is_closed_is_no_action(people: People) -> None:
    name = f"act_{uuid.uuid4().hex[:8]}"
    spec = {
        "name": name,
        "params": [{"name": "ref", "ty": "string", "required": True}],
        "criteria": [],
        "effects": [
            {
                "kind": {"kind": "create_node"},
                "template": '{"id": {{ref}}, "label": "Refund", "properties": {}}',
            }
        ],
    }
    people.author._send("ActionRegister", {"spec": spec}, people.graph)

    def names(client: SyncMedullaClient) -> list[str]:
        return [a["name"] for a in people.ask(client, "ActionList")["actions"]]

    assert names(people.reader) == [name]
    (row,) = (n for n, _ in people.system.nodes.list() if n.endswith(name))
    _close(people.author, row)
    assert names(people.reader) == []
    assert names(people.author) == [name]
    answers = []
    for asked in (name, "never"):
        with pytest.raises(EngineResponseError) as refused:
            people.ask(
                people.reader, "ActionSubmit", action=asked, params={"ref": "r1"}
            )
        answers.append(str(refused.value).replace(asked, ""))
    assert answers[0] == answers[1]
    assert people.system.nodes.properties("r1") is None


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R704.4")
@pytest.mark.parametrize("closed", list(CLOSED))
def test_an_agent_whose_definition_is_closed_is_unknown(
    people: People, closed: str
) -> None:
    """Its scope would narrow the answer, so a caller who cannot read it gets none."""
    people.author.nodes.add(
        "agent:scoped",
        {
            "type": "Agent",
            "knowledge_scope": '{"source_kinds": ["none"]}',
            **CLOSED[closed],
        },
    )
    asked = {
        "keywords": ["x"],
        "query_embedding": [],
        "k": 5,
        "agent_ref": "agent:scoped",
    }
    with pytest.raises(EngineResponseError, match="SCOPE_AGENT_UNKNOWN"):
        people.ask(people.reader, "Discover", **asked)
    people.ask(people.system, "Discover", **asked)


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R072.103")
def test_nobody_plants_a_record_of_the_fleet_catalog(people: People) -> None:
    """Neither one who may write the graph nor one who may not."""
    row = {"properties_msgpack": msgpack.packb({"type": "FleetCatalogOverride"})}
    for node in ("fleetovr:tenant:x:y", "fleetobs:x"):
        with pytest.raises(EngineResponseError, match="only the fleet catalog"):
            people.author._send("AddNode", {"node_id": node, **row}, people.graph)
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            people.author._send("AddNode", {"node_id": node, **row}, COMMONS)
        assert people.system.nodes.properties(node) is None
