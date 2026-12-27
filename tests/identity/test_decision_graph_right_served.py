"""MEDULLA-IDENTITY-R779.3: a decision asks the right to every graph its request names.

A question and a write of the decision log take a graph from free text, so no list of
fields says which text is one. The walk puts the name of a graph of others, and a name
nobody uses, into every text of every question kind, every operation of the log and
every learning write. Both answers are the same, and the ledger of the graph holds no
lease.
"""

from __future__ import annotations

import asyncio
import copy
import json
import re
import time
import uuid
from collections.abc import Callable, Iterator
from functools import partial
from pathlib import Path
from typing import Any

import pytest
from _decision_resident_fixture import publication
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    request_context,
)

from identity.every_form import requests_of
from identity.test_malformed_requests_served import _methods
from medulla import decision_client as dc
from medulla.client import EngineResponseError, SyncMedullaClient, _engine_method_body

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R779.3")

WAIT_S = 60.0
TOGETHER = 64
PARTS = 4
COMMONS = "__commons__"
CELL = "cell-of-others"
CRATES = Path(__file__).resolve().parents[2] / "crates"
FREE = re.compile(r"text\d+")
KINDS = re.compile(r"`(\w+)`")
PARAMETER = re.compile(r'const \w*PARAM\w*: &str = "([^"]+)"')
# What differs between two answers that say the same: a digest covers the name, and a
# record has an id and a time of its own.
OWN = re.compile(
    r"[0-9a-f]{64}|[0-9a-f]{32}|\b1[0-9]{12}\b|(?<='model_space_digest': ')[0-9a-f]{16}"
)
# The kinds and the writes that read or write a graph their request names.
READ_A_GRAPH = {
    "capacity_proposal",
    "item_recommendation",
    "placement",
    "load_set",
    "usage_guidance",
    "topology",
    "defect_triage",
    "generation_space",
    "evaluate_drift",
    "run_generation_cycle",
    "refresh_freshness",
    "record_session_note",
    "move_pointer",
}
TEMPLATE = "template:one-step"
TEMPLATE_KEYS = (
    "graph_id",
    "entry_revision",
    "definition_digest",
    "composed_work_ceiling",
)
Request = tuple[str, dict[str, Any]]


@pytest.fixture(scope="module")
def engine_env() -> dict[str, str]:
    """The walk sends many requests, so it has its own engine."""
    return {}


@pytest.fixture
def governor(dedicated_engine: Any) -> Iterator[SyncMedullaClient]:
    """A person that governs decisions and has a share in the commons only."""
    name = f"service:governor-{uuid.uuid4().hex[:8]}"
    role = "suite:decision-governor"
    system = SyncMedullaClient.connect(verified_context=request_context())
    try:
        system.rbac.add_role(role)
        system.rbac.add_grant(role, {"Graph": "__admin__"}, "Admin")
        for action in ("Read", "Write"):
            system.rbac.add_grant(role, {"Graph": COMMONS}, action)
        system.consensus.register_identity(
            name,
            "Agent",
            [],
            [role],
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
    finally:
        system.close()
    opened = SyncMedullaClient.connect(verified_context=request_context(agent_id=name))
    yield opened
    opened.close()


@pytest.fixture
def owner(dedicated_engine: Any) -> Iterator[SyncMedullaClient]:
    opened = SyncMedullaClient.connect(verified_context=request_context())
    yield opened
    opened.close()


@pytest.fixture
def graph(owner: SyncMedullaClient) -> str:
    """A graph of others with a capacity cell in its ledger."""
    name = _name()
    owner.tenants.create(name)
    now = int(time.time() * 1000)
    cell = {
        "cell_id": CELL,
        "resource_class": "cpu",
        "capacity": 8,
        "reserved_floor": 0,
        "epoch": 1,
        "policy_digest": "sha256:" + "d" * 64,
        "updated_at_ms": now,
    }
    update = {
        "schema_version": "1",
        "cell": cell,
        "expected_epoch": None,
        "now_ms": now,
    }
    made = _sent(owner, [("UpdateCapacityCell", {"request": update})], name)
    assert made[0].startswith("answered"), made
    return name


@pytest.fixture
def template(owner: SyncMedullaClient) -> dict[str, Any]:
    """A published agent graph, which a question about a topology names."""
    pins = publication(TEMPLATE, "skill", {})["op"]["request"]["component"]
    scope = {
        "tenant_id": TEST_TENANT,
        "actor_scope": pins["actor_scope"],
        "purpose_id": "agent-graph:publish",
        "policy_digest": pins["policy_digest"],
    }
    context = {
        **publication(TEMPLATE, "skill", {})["op"]["request"]["context"],
        **scope,
        "attempt_nonce": uuid.uuid4().hex * 2,
    }
    end = {"node_id": "done", "kind": "end"}
    end |= {"deps_contract": None, "output_contract": None}
    shape = {"entry_node": "done", "nodes": [end], "edges": [], "max_iterations": 1}
    drafted = {
        "graph_id": TEMPLATE,
        "version": "1.0.0",
        "shape": shape,
        "synthesis_evidence": None,
        "topology": None,
        **scope,
    }
    asked = {"op": "publish", "request": {"context": context, "graph": drafted}}
    entry = owner._send("AgentGraph", {"op": asked})["graph"]
    return {key: entry[key] for key in (*scope, *TEMPLATE_KEYS)}


def _name() -> str:
    """A name of a graph; a parser says the same to each, as they begin alike."""
    return f"right-{uuid.uuid4().hex[:8]}"


def _sent(
    client: SyncMedullaClient,
    requests: list[Request],
    graph: str,
    together: int = TOGETHER,
) -> list[str]:
    """What the engine says to each of `requests`, which are sent together."""

    async def one(method: str, params: dict[str, Any]) -> str:
        try:
            call = client._client._send(method, params, graph)
            return f"answered {await asyncio.wait_for(call, WAIT_S)!r}"
        except EngineResponseError as refused:
            return str(refused)
        except TimeoutError:
            return "no answer"
        except (ValueError, TypeError):
            return "not sent"

    async def every() -> list[str]:
        said: list[str] = []
        for start in range(0, len(requests), together):
            part = requests[start : start + together]
            said += await asyncio.gather(*(one(m, params) for m, params in part))
        return said

    return asyncio.run_coroutine_threadsafe(every(), client._loop).result()


def _texts(value: Any) -> set[str]:
    """The free texts of a request the generator made."""
    if isinstance(value, dict):
        return set().union(*(_texts(entry) for entry in value.values()))
    if isinstance(value, list):
        return set().union(*(_texts(entry) for entry in value))
    return {value} if isinstance(value, str) and FREE.fullmatch(value) else set()


def _written(value: Any, text: Callable[[str], str]) -> Any:
    """`value` with each free text replaced by what `text` says."""
    if isinstance(value, dict):
        return {key: _written(entry, text) for key, entry in value.items()}
    if isinstance(value, list):
        return [_written(entry, text) for entry in value]
    free = isinstance(value, str) and FREE.fullmatch(value)
    return text(value) if free else value


def _with_name(value: Any, name: str) -> list[Any]:
    """`value` with `name` in every free text, and in each alone among usable ones."""
    found = [_written(value, lambda _: name)]
    for alone in sorted(_texts(value)):
        for other in (COMMONS, CELL):
            texts = dict.fromkeys(_texts(value), other) | {alone: name}
            found.append(_written(value, texts.__getitem__))
    return found


def _kinds(request: dict[str, Any]) -> list[str]:
    """Every question kind the engine knows, by its refusal of another one."""
    wrong = copy.deepcopy(request)
    wrong["request"]["question"]["kind"] = "none"
    with pytest.raises((ValueError, TypeError)) as refused:
        _engine_method_body("Decide", wrong)
    kinds = KINDS.findall(str(refused.value))
    assert "none" in kinds and len(kinds) > 90, kinds
    return [kind for kind in kinds if kind != "none"]


def _parameters() -> list[str]:
    """The name of every parameter a question family reads."""
    found = {"graph"}
    for family in ("medulla-h-decide*", "medulla-decision*"):
        for source in CRATES.glob(f"{family}/src/**/*.rs"):
            found |= set(PARAMETER.findall(source.read_text()))
    assert len(found) > 100, found
    return sorted(found)


def _bodies(name: str) -> dict[str, list[list[dict[str, Any]]]]:
    """Parameters whose text is a body of its own."""
    proposal = {
        "proposal_id": "one",
        "tenant_id": TEST_TENANT,
        "resource_class_iri": CELL,
        "unit": "cpu",
        "current_capacity": 1,
        "proposed_capacity": 2,
        "min_capacity": 1,
        "max_capacity": 8,
        "measured_load": 1,
        "available_headroom": 8,
        "window_start_ms": 1,
        "window_end_ms": 2,
        "premise_revision": 1,
        "policy_revision": 1,
        "proposal_digest": "a" * 64,
    }
    recommend = {
        "schema_version": 1,
        "catalog_ref": name,
        "query_embedding": [1.0],
        "history_item_ids": [],
        "pause_steps": 0,
        "top_k": 1,
        "as_of": 1,
    }

    def text(key: str, value: str) -> dict[str, Any]:
        return {"name": key, "value": {"type": "text", "value": value}}

    def iri(key: str, value: str) -> dict[str, Any]:
        return {"name": key, "value": {"type": "iri", "value": value}}

    return {
        "capacity_proposal": [
            [text("graph", name), text("proposal", json.dumps(proposal))]
        ],
        "item_recommendation": [[text("recommend", json.dumps(recommend))]],
        "usage_guidance": [
            [
                iri("connector", "urn:one"),
                text("graph", name),
                iri("job_class", "urn:one"),
                *SOME_TOOLS,
            ]
        ],
        "run_adjustment": [[text("graph", name), text("run_id", "one")]],
    }


#: The tools of a question about tools; who names none asks about the whole tenant.
SOME_TOOLS = dc.tool_set_params(["one"], None)
#: The candidates that belong to a typed question; without any it is the question id.
OPTIONS: dict[str, Callable[[dict[str, Any]], list[str]]] = {
    "load_set": lambda asked: [],
    "placement": lambda asked: asked["body"]["candidate_targets"],
    "topology": lambda asked: [asked["template"]["graph_id"]],
}


def _questions(name: str, template: dict[str, Any]) -> dict[str, list[dict[str, Any]]]:
    """The requests of each kind that carry `name`, the same ones for each name."""
    made = [p for _, p, _ in requests_of("Decide", _methods()["Decide"]) if p]
    base = next(p for p in made if p["request"]["candidates"]["source"] == "declared")
    base = copy.deepcopy(base)
    base["request"]["tenant_id"] = TEST_TENANT
    base["request"]["question"]["safety"] = "ordinary"
    for left_out in ("head", "belief_as_of", "evidence_streams", "max_records"):
        base["request"].pop(left_out, None)
    library = next(
        p["request"]["candidates"]
        for p in made
        if p["request"]["candidates"]["source"] == "agent_library"
    )
    values = {
        entry["value"]["type"]: entry["value"]
        for p in made
        for entry in p["request"].get("params") or []
    }
    parameters = _parameters()
    shared: list[list[dict[str, Any]]] = [
        [{"name": key, "value": {"type": form, "value": name}}]
        for key in parameters
        for form in ("text", "iri")
    ]
    for form, value in values.items():
        if not _texts(value) or form in ("text", "iri"):
            continue
        keys = {form} | {key for key in parameters if key in form or form in key}
        shared += [
            [{"name": key, "value": written}]
            for key in sorted(keys)
            for written in _with_name(value, name)
        ]
    bodies = _bodies(name)
    found: dict[str, list[dict[str, Any]]] = {}
    for kind in _kinds(base):
        found[kind] = []
        for params in bodies.get(kind, []) + shared:
            offered = [base["request"]["candidates"], library]
            if params not in shared:
                own = dc.DeclaredOption(base["request"]["question"]["question_id"])
                offered.append(dc.declared([own]))
            for candidates in offered:
                asked = {**base["request"], "params": params, "candidates": candidates}
                asked["question"] = {**asked["question"], "kind": kind}
                found[kind].append({"request": asked})
    for kind, options in OPTIONS.items():
        question = copy.deepcopy(values[kind])
        # The engine fills in what it reads, and a workload is placed on a known target.
        question["value"].pop("read", None)
        for written in _with_name(question, name):
            if kind == "placement":
                written["value"]["body"]["candidate_targets"] = ["placement:compose"]
            if kind == "topology":
                written["value"]["template"] = template
            offered = options(written["value"]) or [
                base["request"]["question"]["question_id"]
            ]
            asked = {
                **base["request"],
                "params": [{"name": kind, "value": written}],
                "candidates": dc.declared([dc.DeclaredOption(one) for one in offered]),
                "question": {**base["request"]["question"], "kind": kind},
            }
            found[kind].append({"request": asked})
    return found


def _log_writes(name: str) -> dict[str, list[dict[str, Any]]]:
    """The requests of each operation of the log, and of each learning write."""
    found: dict[str, list[dict[str, Any]]] = {}
    for _, params, _ in requests_of("DecisionLog", _methods()["DecisionLog"]):
        op = params["op"]
        label = op["write"]["write"] if op["op"] == "learn" else op["op"]
        for written in _with_name(op, name):
            if "tenant_id" in written:
                written["tenant_id"] = TEST_TENANT
            for key in ("request", "record"):
                if "tenant_id" in written.get(key, {}):
                    written[key]["tenant_id"] = TEST_TENANT
            found.setdefault(label, []).append({"op": written})
    return found


def _compared(
    client: SyncMedullaClient,
    method: str,
    graphs: tuple[str, str],
    requests: Callable[[str], dict[str, list[dict[str, Any]]]],
    part: slice,
    writes: bool = False,
) -> set[str]:
    """Send each request with both names; the labels a refusal of the graph answered.

    Requests that write records go one by one. They are sent once before, so that both
    names meet the records of the others.
    """
    theirs, none = (requests(name) for name in graphs)
    either = re.compile("|".join(graphs))
    assert theirs.keys() == none.keys()
    asked: set[str] = set()
    wrong = []
    together = 1 if writes else TOGETHER
    if writes:
        for made in (theirs, none):
            every = [(method, p) for label in sorted(made) for p in made[label]]
            _sent(client, every, COMMONS, together)
    for label in sorted(theirs)[part]:
        said = [
            _sent(client, [(method, p) for p in made[label]], COMMONS, together)
            for made in (theirs, none)
        ]
        for params, *answers in zip(theirs[label], *said, strict=True):
            plain = [OWN.sub("?", either.sub("<graph>", answer)) for answer in answers]
            if plain[0].startswith("ACCESS_DENIED") and "'<graph>'" in plain[0]:
                asked.add(label)
            if plain[0] != plain[1] or "no answer" in plain:
                wrong.append(f"{label}: {plain} to {params}"[:1200])
    assert not wrong, f"{len(wrong)} answers:\n" + "\n".join(wrong[:40])
    return asked


def _leases(owner: SyncMedullaClient, graph: str) -> str:
    request = {"schema_version": "1", "tenant_ref": TEST_TENANT, "max_count": 128}
    status = {**request, "cell_id": None, "lease_id": None, "cursor": None}
    said = _sent(owner, [("CapacityStatus", {"request": status})], graph)
    assert said[0].startswith("answered"), said
    return said[0]


@pytest.mark.parametrize("part", range(PARTS))
def test_a_question_asks_the_right_to_each_graph_it_names(
    governor: SyncMedullaClient, graph: str, template: dict[str, Any], part: int
) -> None:
    graphs = (graph, _name())
    chosen = slice(part, None, PARTS)
    questions = partial(_questions, template=template)
    asked = _compared(governor, "Decide", graphs, questions, chosen)
    walked = set(sorted(questions(graph))[chosen])
    assert READ_A_GRAPH & walked <= asked, sorted(READ_A_GRAPH & walked - asked)


def test_the_decision_log_asks_the_right_to_each_graph_it_names(
    governor: SyncMedullaClient, owner: SyncMedullaClient, graph: str
) -> None:
    graphs = (graph, _name())
    before = _leases(owner, graph)
    assert CELL in before
    asked = _compared(governor, "DecisionLog", graphs, _log_writes, slice(None), True)
    walked = set(_log_writes(graph))
    assert READ_A_GRAPH & walked <= asked, sorted(READ_A_GRAPH & walked - asked)
    assert _leases(owner, graph) == before
    listed = _sent(owner, [("ListGraphs", {})], COMMONS)[0]
    assert graphs[0] in listed and graphs[1] not in listed
