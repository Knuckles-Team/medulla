"""MEDULLA-IDENTITY-R779.3: no request goes on without the right to the graphs it names.

A second person of the same tenant has no share in a graph. The walk sends every form of
every method, once addressed to that graph and once with the graph in each field that
names one. The lists of the engine's own door say which methods and fields those
are. Each answer is the refusal of the graph, in the words for a graph nobody created,
although the other arguments of the request are hardly ever valid.
"""

from __future__ import annotations

import asyncio
import copy
import json
import os
import re
import uuid
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import pytest
from conftest import TEST_TENANT, register_commons_agents, request_context
from test_connector_pack_planted import IMPORTER
from typed_packs.ontology_pack_support import import_entries, ontology_entry

import medulla.client as client_of_the_engine
from identity.every_form import recorded, requests_of
from identity.test_malformed_requests_served import _methods
from medulla.client import EngineResponseError, MedullaClient, SyncMedullaClient

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R779.3")

WAIT_S = 20.0
STRANGER = f"usr:stranger-{uuid.uuid4().hex[:8]}"
PARTS = 4
# The methods no request reaches, with why.
NO_REQUEST = {
    "FinanceAlertRaise": "the wire has no number of the size of one of its fields",
    "FinancePerformanceParams": "a model of parameters, no method",
}
LISTS = (
    Path(__file__).resolve().parents[2]
    / "crates/medulla-server-graph-request-boundary/src/dispatch/graph_right"
)


@pytest.fixture(scope="module")
def engine_env() -> dict[str, str]:
    """The walk sends every method, so it has its own engine."""
    return {}


@pytest.fixture(autouse=True)
def sent_as_written(monkeypatch: pytest.MonkeyPatch) -> None:
    """The client binds an envelope to its graph; a stranger does not."""
    monkeypatch.setattr(client_of_the_engine, "_CHANGE_ENVELOPE_BINDERS", {})


@pytest.fixture
def stranger(dedicated_engine: Any) -> Iterator[SyncMedullaClient]:
    """A client of a registered person that has a share in the commons only."""
    register_commons_agents(STRANGER)
    context = request_context(agent_id=STRANGER)
    opened = SyncMedullaClient.connect(verified_context=context)
    yield opened
    opened.close()


@pytest.fixture
def writer(dedicated_engine: Any) -> Iterator[SyncMedullaClient]:
    """The same without the right to create a graph."""
    name = f"service:writer-{uuid.uuid4().hex[:8]}"
    register_commons_agents(name)
    context = request_context(agent_id=name, scopes=["kg:read", "kg:write"])
    opened = SyncMedullaClient.connect(verified_context=context)
    yield opened
    opened.close()


@pytest.fixture
def graph(dedicated_engine: Any) -> str:
    name = f"right-{uuid.uuid4().hex[:8]}"
    system = SyncMedullaClient.connect(verified_context=request_context())
    try:
        system.tenants.create(name)
    finally:
        system.close()
    return name


def _exceptions() -> set[str]:
    """The methods that do not use the graph they are addressed to."""
    return {line.split(":")[0] for line in _lines("without_own.txt")}


def _told(wrong: list[str]) -> str:
    return f"{len(wrong)} answers:\n" + "\n".join(wrong)


def _lines(name: str) -> list[str]:
    return (LISTS / name).read_text().splitlines()


def _entries(value: Any) -> list[Any]:
    return value if isinstance(value, list) else [value]


def _placed(params: Any, keys: list[str], value: str) -> bool:
    """Whether `value` stands under `keys` of `params` now; False without it."""
    if not isinstance(params, dict) or keys[0] not in params:
        return False
    inside = params[keys[0]]
    if len(keys) > 1:
        return any([_placed(entry, keys[1:], value) for entry in _entries(inside)])
    params[keys[0]] = [value] if isinstance(inside, list) else value
    return True


def _paths(method: str) -> list[list[str]]:
    """The keys of the fields of `method` that name a graph openly."""
    lines = [line.split(" ") for line in _lines("named.txt")]
    return [
        line[1].split(".")
        for line in lines
        if line[0] == method and not line[1].endswith("_msgpack")
    ]


def _of_the_tenant(value: Any) -> Any:
    """The request with the tenant of the tests in each field that names one, so no form is
    refused for its tenant before the graph is looked at."""
    if isinstance(value, list):
        return [_of_the_tenant(entry) for entry in value]
    # A digest covers the tenant of an identity.
    if not isinstance(value, dict) or "identity_digest" in value:
        return value
    # Who decides is the caller, or the request is refused before its graph is looked at.
    own = dict.fromkeys(("tenant", "tenant_ref", "tenant_id"), TEST_TENANT)
    own["approver"] = STRANGER
    return {
        key: own[key]
        if key in own and isinstance(entry, str)
        else _of_the_tenant(entry)
        for key, entry in value.items()
    }


def _requests(method: str, model: Any) -> list[dict[str, Any]]:
    """One request for each form of `method`, of the tenant of the tests."""
    found = []
    for chosen, params, why in requests_of(method, model):
        if why:
            assert method in NO_REQUEST, f"{method} {chosen} has no example: {why}"
            continue
        params = _of_the_tenant(params or {})
        if params not in found:
            found.append(params)
    return found


def _with_graph(method: str, params: dict[str, Any], graph: str) -> dict[str, Any]:
    """A copy of `params` with `graph` in each field that names one."""
    params = copy.deepcopy(params)
    for keys in _paths(method):
        _placed(params, keys, graph)
    return params


def _answer(
    client: SyncMedullaClient, method: str, params: dict[str, Any], graph: str
) -> str | None:
    """What the engine says; None when the client could not send the request."""

    async def send() -> Any:
        call = client._client._send(method, params, graph)
        return await asyncio.wait_for(call, WAIT_S)

    try:
        answer = asyncio.run_coroutine_threadsafe(send(), client._loop).result()
    except EngineResponseError as refused:
        return str(refused)
    except TimeoutError:
        return "no answer"
    except (ValueError, TypeError):
        return None
    return f"answered {answer!r}"


# What refuses a request before any graph is looked at, whatever graph it names: a part
# of the request this build does not have, one only the engine itself may write, or a
# decision only a person takes.
BEFORE = (
    "INVALID_ARGUMENT: invalid request encoding",
    "INVALID_ARGUMENT: submitter is written by the engine",
    "INVALID_ARGUMENT: canceller is written by the engine",
    "INVALID_ARGUMENT: remover is written by the engine",
    "INVALID_ARGUMENT: recoverer is written by the engine",
    "INVALID_ARGUMENT: an event of the envelope does not name its sender",
    "ACCESS_DENIED: a person decides this, not a service, an agent or a run",
    "ORDER_PROMOTION_VETOED: a person decides this, not a service, an agent or a run",
    "ENGINE_INTERNAL_METHOD",
)


def _before(said: list[str | None]) -> bool:
    return said[0] == said[1] and str(said[0]).startswith(BEFORE)


def _wrong(said: list[str | None], graphs: tuple[str, str]) -> bool:
    """Whether the two answers differ, or are not the refusal of the graph.

    A method of an administrator is refused as such before any graph is looked at.
    """
    plain = [
        str(answer).replace(graph, "<graph>")
        for answer, graph in zip(said, graphs, strict=True)
    ]
    refused = plain[0].startswith("ACCESS_DENIED") and (
        "'<graph>'" in plain[0]
        or "lacks admin capability" in plain[0]
        or "has no administrator capability" in plain[0]
    )
    return plain[0] != plain[1] or not refused


@pytest.mark.parametrize("part", range(PARTS))
def test_every_method_asks_the_right_to_the_graph_it_is_addressed_to(
    stranger: SyncMedullaClient, graph: str, part: int
) -> None:
    exceptions = _exceptions()
    methods = [(m, p) for m, p in sorted(_methods().items()) if m not in exceptions]
    graphs = (graph, f"none-{uuid.uuid4().hex[:8]}")
    wrong = []
    for method, model in methods[part::PARTS]:
        reached = method in NO_REQUEST
        for params in _requests(method, model):
            said = [
                _answer(stranger, method, _with_graph(method, params, name), name)
                for name in graphs
            ]
            reached |= not _before(said) or "INTERNAL_METHOD" in str(said[0])
            if not _before(said) and _wrong(said, graphs):
                wrong.append(f"{method}: {said} to {params}"[:900])
        if not reached:
            wrong.append(f"{method}: no form of it reached the door")
    assert not wrong, _told(wrong)


def test_every_field_that_names_a_graph_asks_the_right_to_it(
    stranger: SyncMedullaClient, graph: str
) -> None:
    """The other fields and the address name a graph the stranger may write."""
    models = _methods()
    graphs = (graph, f"none-{uuid.uuid4().hex[:8]}")
    wrong = []
    for line in _lines("named.txt"):
        method, path = line.split(" ")[:2]
        if path.endswith("_msgpack"):
            continue  # An encoded body: the unit tests of the door hold these two.
        if method == "ApplyChangeEnvelopes":
            continue  # A digest covers the name; a test of its own is below.
        held = False
        met = False
        for params in _requests(method, models[method]):
            requests = [_with_graph(method, params, "__commons__") for _ in graphs]
            placed = [
                _placed(request, path.split("."), name)
                for request, name in zip(requests, graphs, strict=True)
            ]
            if not all(placed):
                continue
            held = True
            said = [
                _answer(stranger, method, request, "__commons__")
                for request in requests
            ]
            if _before(said):
                continue
            met = True
            if _wrong(said, graphs):
                wrong.append(f"{line}: {said} to {params}"[:900])
        if not met:
            wrong.append(f"{line}: {'no form reached the door' if held else 'no form'}")
    assert not wrong, _told(wrong)


def test_a_record_of_others_named_by_its_id_answers_like_none(
    stranger: SyncMedullaClient, graph: str
) -> None:
    """A view, a trigger and a job belong to a graph; their names tell nothing of it."""
    owner = SyncMedullaClient.connect(verified_context=request_context())
    name, none = f"rec-{uuid.uuid4().hex[:8]}", f"none-{uuid.uuid4().hex[:8]}"
    plan = {"ops": [{"Scan": {"label": "Doc"}}]}
    try:
        for method, params in (
            ("PlanMatViewDefine", {"name": name, "graph": graph, "plan": plan}),
            (
                "CreateMatView",
                {"name": name, "graphs": [graph], "algo": "ConnectedComponents"},
            ),
            (
                "RegisterTrigger",
                {"name": name, "graph": graph, "label": "Doc", "op": ""},
            ),
        ):
            made = _answer(owner, method, params, graph)
            # A build without distributed views serves none.
            served = "METHOD_NOT_YET_SERVED" not in str(made)
            assert not served or str(made).startswith("answered"), (method, made)
        kind = {
            "MineAssociate": {
                "transactions": [["a", "b"]],
                "min_support": 0.1,
                "min_confidence": 0.5,
                "algorithm": "fpgrowth",
            }
        }
        job = owner.jobs.submit(graph, kind, required_capabilities=[name])["job_id"]
        named = [
            (method, {"name": name}, {"name": none})
            for method in (
                "PlanMatViewGet",
                "PlanMatViewRefresh",
                "PlanMatViewDrop",
                "GetMatView",
                "RefreshMatView",
                "DropTrigger",
            )
        ] + [
            (
                "AnalyticsJob",
                {"op": {op: {"job_id": job}}},
                {"op": {op: {"job_id": none}}},
            )
            for op in ("Status", "Cancel", "Resume")
        ]
        for method, theirs, absent in named:
            said = [
                str(_answer(stranger, method, params, "__commons__")).replace(key, "?")
                for params, key in ((theirs, name), (absent, none))
            ]
            assert said[0] == said[1], (method, said)
        # Nothing was dropped or cancelled.
        got = _answer(owner, "PlanMatViewGet", {"name": name}, graph)
        assert got is not None and got.startswith("answered"), got
        triggers = _answer(owner, "ListTriggers", {"graph": graph}, graph)
        assert triggers is not None and name in triggers
        assert "Cancel" not in str(owner.jobs.status(job)["state"])
    finally:
        owner.close()


def _kind(answer: str) -> str:
    """The code of a refusal with its text, or that the engine answered."""
    return "answered" if answer.startswith("answered") else answer


@pytest.mark.parametrize("part", range(PARTS))
def test_a_method_the_door_asks_nothing_about_does_not_use_its_graph(
    stranger: SyncMedullaClient, graph: str, part: int
) -> None:
    """Every form answers for a foreign graph as for none and leaves it alone."""
    marker = f"marker-{uuid.uuid4().hex}"
    owner = SyncMedullaClient.connect(verified_context=request_context())
    absent = f"none-{uuid.uuid4().hex[:8]}"
    wrong = []
    try:
        made = _answer(
            owner, "AddNode", {"node_id": marker, "properties_msgpack": b"\x80"}, graph
        )
        assert made is not None and made.startswith("answered"), made
        before = _answer(owner, "GetNodes", {}, graph)
        assert marker in str(before)
        models = _methods()
        exceptions = sorted(_exceptions() - {"Shutdown"})
        for method in exceptions[part::PARTS]:
            for plain in _requests(method, models[method]):
                params = _with_graph(method, plain, "__commons__")
                # The first call makes what a later one finds: compare the last two.
                _answer(stranger, method, params, absent)
                theirs, none = (
                    str(_answer(stranger, method, params, name))
                    for name in (graph, absent)
                )
                kinds = (
                    _kind(theirs).replace(graph, "?"),
                    _kind(none).replace(absent, "?"),
                )
                if kinds[0] != kinds[1] or marker in theirs:
                    wrong.append(f"{method}: {[theirs, none]} to {params}"[:900])
                if (now := _answer(owner, "GetNodes", {}, graph)) != before:
                    wrong.append(f"{method} {params} changed the graph")
                    before = now
    finally:
        owner.close()
    assert not wrong, _told(wrong)


def test_an_importer_without_a_right_to_the_graph_imports_its_pack(
    dedicated_engine: Any, graph: str
) -> None:
    """A pack belongs to the tenant: the graph of the request says nothing."""

    async def imported() -> dict[str, Any]:
        client = await MedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            verified_context=request_context(),
            graph_name=graph,
        )
        try:
            connector = f"right-{uuid.uuid4().hex[:8]}"
            entry = ontology_entry(connector, "one", "@prefix : <urn:one#> .")
            return await import_entries(client, connector, [entry])
        finally:
            await client.close()

    result = asyncio.run(imported())
    assert result["result"] == "imported", result
    importer = SyncMedullaClient.connect(
        verified_context=request_context(agent_id=IMPORTER)
    )
    try:
        assert "ACCESS_DENIED" in str(_answer(importer, "GetNodes", {}, graph))
    finally:
        importer.close()


DIGEST = re.compile(r"[0-9a-f]{64}")
READS = frozenset({"read", "read from", "using"})
ONE_TRIPLE = "<urn:one> <urn:two> <urn:three>"


def _statements(graph: str) -> dict[str, tuple[str, dict[str, Any]]]:
    """The requests that name `graph` inside a statement, by what they do."""
    node = ONE_TRIPLE
    write = {"media_type": "text/turtle", "body": f"{node} .", "graph": graph}

    def mutation(event: str, query: str) -> tuple[str, dict[str, Any]]:
        return "ApplyMutation", {"event_type": event, "query": query}

    update = "sparql_http_update_v1"
    texts = {
        "insert": f"INSERT DATA {{ GRAPH <{graph}> {{ {node} }} }}",
        "delete": f"DELETE WHERE {{ GRAPH <{graph}> {{ ?s ?p ?o }} }}",
        "clear": f"CLEAR GRAPH <{graph}>",
        "move": f"MOVE GRAPH <{graph}> TO DEFAULT",
        "using": f"INSERT {{ {node} }} USING <{graph}> WHERE {{ ?s ?p ?o }}",
    }
    return {
        **{name: mutation(update, text) for name, text in texts.items()},
        **{
            f"graph {mode}": mutation(
                "rdf_graph_write", json.dumps({**write, "mode": mode})
            )
            for mode in ("merge", "replace", "delete")
        },
        "read": ("Sparql", {"query": f"SELECT * {{ GRAPH <{graph}> {{ ?s ?p ?o }} }}"}),
        "read from": ("Sparql", {"query": f"SELECT * FROM <{graph}> {{ ?s ?p ?o }}"}),
        "quads": ("AddTriples", {"nquads": f"{node} <{graph}> ."}),
    }


def test_a_graph_named_inside_a_statement_answers_like_none(
    writer: SyncMedullaClient,
) -> None:
    """The right is asked where the statement is parsed, before the graph is opened."""
    owner = SyncMedullaClient.connect(verified_context=request_context())
    graph, absent = (f"urn:{kind}:{uuid.uuid4().hex}" for kind in ("right", "none"))
    wrong = []
    try:
        owner.tenants.create(graph)
        _answer(owner, "AddTriples", {"nquads": f"{ONE_TRIPLE} ."}, graph)
        before = _answer(owner, "GetNodes", {}, graph)
        theirs, none = _statements(graph), _statements(absent)
        for name, (method, params) in theirs.items():
            said = [
                DIGEST.sub(
                    "?", str(_answer(writer, method, sent, "__commons__"))
                ).replace(key, "?")
                for sent, key in ((params, graph), (none[name][1], absent))
            ]
            # A read may answer both as empty; the graph of others holds a triple.
            wrote = name not in READS and said[0].startswith("answered")
            if said[0] != said[1] or wrote:
                wrong.append(f"{name}: {said}")
        every = "DELETE WHERE { GRAPH ?g { ?s ?p ?o } }"
        params = {"event_type": "sparql_http_update_v1", "query": every}
        said_of_every = str(_answer(writer, "ApplyMutation", params, "__commons__"))
        if "ACCESS_DENIED" not in said_of_every or graph in said_of_every:
            wrong.append(f"a graph variable: {said_of_every}")
        assert _answer(owner, "GetNodes", {}, graph) == before
        listed = _answer(owner, "ListGraphs", {}, graph)
        assert listed is not None and absent not in listed
    finally:
        owner.close()
    assert not wrong, _told(wrong)


def test_an_envelope_of_a_batch_asks_the_right_to_its_own_graph(
    stranger: SyncMedullaClient,
) -> None:
    """The digest covers the name, so the graph is made for the request."""
    params = recorded()["ApplyChangeEnvelopes"][0]
    name = params["envelopes"][0]["mutation"]["identity"]["scope"]["graph"]
    absent = _answer(stranger, "ApplyChangeEnvelopes", params, "__commons__")
    system = SyncMedullaClient.connect(verified_context=request_context())
    try:
        system.tenants.create(name)
        theirs = _answer(stranger, "ApplyChangeEnvelopes", params, "__commons__")
        assert not _wrong([theirs, absent], (name, name)), [theirs, absent]
        assert str(_answer(system, "GetNodes", {}, name)) == "answered []"
    finally:
        system.close()
