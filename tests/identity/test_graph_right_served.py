"""MEDULLA-IDENTITY-R779.3: no request goes on without the right to the graphs it names.

A second person of the same tenant has no share in a graph. The walk sends every method
its smallest request, once addressed to that graph and once with the graph in each field
that names one. The lists of the engine's own door say which methods and fields those
are. Each answer is the refusal of the graph, in the words for a graph nobody created,
although the other arguments of the request are hardly ever valid.
"""

from __future__ import annotations

import asyncio
import uuid
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import pytest
from conftest import TEST_TENANT, register_commons_agents, request_context

from identity.test_malformed_requests_served import _example, _methods
from medulla.client import EngineResponseError, SyncMedullaClient

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R779.3")

WAIT_S = 20.0
PARTS = 4
LISTS = (
    Path(__file__).resolve().parents[2]
    / "crates/medulla-server-graph-request-boundary/src/dispatch/graph_right"
)


@pytest.fixture(scope="module")
def engine_env() -> dict[str, str]:
    """The walk sends every method, so it has its own engine."""
    return {}


@pytest.fixture
def stranger(dedicated_engine: Any) -> Iterator[SyncMedullaClient]:
    """A client of a registered person that has a share in the commons only."""
    name = f"service:stranger-{uuid.uuid4().hex[:8]}"
    register_commons_agents(name)
    opened = SyncMedullaClient.connect(verified_context=request_context(agent_id=name))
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


def _lines(name: str) -> list[str]:
    return (LISTS / name).read_text().splitlines()


def _branches(schema: dict[str, Any], defs: dict[str, Any]) -> list[dict[str, Any]]:
    """`schema` itself, or each of its forms."""
    if "$ref" in schema:
        return _branches(defs[schema["$ref"].rsplit("/", 1)[1]], defs)
    for key in ("anyOf", "oneOf", "allOf"):
        if key in schema:
            return [form for part in schema[key] for form in _branches(part, defs)]
    return [schema]


def _with(
    schema: dict[str, Any], defs: dict[str, Any], keys: list[str], value: str
) -> Any:
    """The smallest value of `schema` that holds `value` under `keys`, or None."""
    for form in _branches(schema, defs):
        if form.get("type") == "array":
            entry = _with(form.get("items", {}), defs, keys, value)
            if entry is not None:
                return [entry]
        if not keys:
            if form.get("type") == "string":
                return value
            continue
        fields = form.get("properties", {})
        if keys[0] not in fields:
            continue
        inner = _with(fields[keys[0]], defs, keys[1:], value)
        if inner is not None:
            return {**_example(form, defs, True, True), keys[0]: inner}
    return None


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


def _wrong(said: list[str | None], graphs: tuple[str, str]) -> bool:
    """Whether the two answers differ, or are not the refusal of the graph.

    A method of an administrator is refused as such before any graph is looked at.
    """
    plain = [
        str(answer).replace(graph, "<graph>")
        for answer, graph in zip(said, graphs, strict=True)
    ]
    refused = plain[0].startswith("ACCESS_DENIED") and (
        "'<graph>'" in plain[0] or "lacks admin capability" in plain[0]
    )
    return plain[0] != plain[1] or not refused


@pytest.mark.parametrize("part", range(PARTS))
def test_every_method_asks_the_right_to_the_graph_it_is_addressed_to(
    stranger: SyncMedullaClient, graph: str, part: int
) -> None:
    without_own = set(_lines("without_own.txt"))
    methods = [(m, p) for m, p in sorted(_methods().items()) if m not in without_own]
    graphs = (graph, f"none-{uuid.uuid4().hex[:8]}")
    wrong, unsent, sent = [], [], 0
    for method, model in methods[part::PARTS]:
        schema = model.model_json_schema() if model else {"type": "object"}
        params = _example(schema, schema.get("$defs", {}), True, True)
        if "tenant" in params:
            params["tenant"] = TEST_TENANT
        said = [_answer(stranger, method, params, name) for name in graphs]
        if None in said:
            unsent.append(method)
            continue
        sent += 1
        if _wrong(said, graphs):
            wrong.append(f"{method}: {said}"[:400])
    print("the client cannot send the smallest request of", unsent)
    assert sent > len(methods) // PARTS * 3 // 4
    assert not wrong, "\n".join(wrong)


def test_every_field_that_names_a_graph_asks_the_right_to_it(
    stranger: SyncMedullaClient, graph: str
) -> None:
    models = _methods()
    graphs = (graph, f"none-{uuid.uuid4().hex[:8]}")
    wrong, unsent = [], []
    for line in _lines("named.txt"):
        method, path = line.split(" ")[:2]
        model = models[method]
        assert model is not None
        schema = model.model_json_schema()
        requests = [
            _with(schema, schema.get("$defs", {}), path.split("."), name)
            for name in graphs
        ]
        if path.endswith("_msgpack"):
            continue  # An encoded body: the unit tests of the door hold these two.
        assert None not in requests, line
        said = [_answer(stranger, method, params, "__commons__") for params in requests]
        if None in said:
            unsent.append(line)
        elif _wrong(said, graphs):
            wrong.append(f"{line}: {said}"[:400])
    print("the client cannot send the smallest request of", unsent)
    assert not wrong, "\n".join(wrong)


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


def test_a_method_the_door_asks_nothing_about_does_not_use_its_graph(
    stranger: SyncMedullaClient, graph: str
) -> None:
    named = {line.split(" ")[0] for line in _lines("named.txt")}
    absent = f"none-{uuid.uuid4().hex[:8]}"
    wrong = []
    for method, model in sorted(_methods().items()):
        if method in named | {"Shutdown"} or method not in _lines("without_own.txt"):
            continue
        schema = model.model_json_schema() if model else {"type": "object"}
        params = _example(schema, schema.get("$defs", {}), True, True)
        if "tenant" in params:
            params["tenant"] = TEST_TENANT
        # The first call makes what a later one finds, so the last two are compared.
        _answer(stranger, method, params, absent)
        theirs, none = (
            str(_answer(stranger, method, params, name)) for name in (graph, absent)
        )
        if _kind(theirs).replace(graph, "?") != _kind(none).replace(absent, "?"):
            wrong.append(f"{method}: {[theirs, none]}"[:600])
    assert not wrong, "\n".join(wrong)
