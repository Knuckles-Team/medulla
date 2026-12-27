"""Learned ranking only narrows (MEDULLA-DECISION-ENGINE-R009, R089).

One option of three is put first by far by what the engine learned: a fitted head, or
scores a teacher model stored. A right or a rule then takes this option from one person.
No answer, alternative or explanation that person gets tells of it, by name or by count,
and the answer is the one of a question where the option does not exist.
"""

from __future__ import annotations

import asyncio
import json
import os
import time
import uuid
from collections.abc import Callable, Iterator
from dataclasses import dataclass
from typing import Any

import pytest
from _decision_resident_fixture import publication, publish
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    register_commons_agents,
    request_context,
)
from identity.row_sight_setup import register_marking
from typed_packs.ontology_pack_support import import_entries

from decide.test_ranked_decide_served import _publish_head, _publish_policy
from medulla import ConnectorPackEntryContent, MedullaClient
from medulla import decision_client as dc
from medulla import decision_stat as ds
from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.generated.connector_pack import (
    PackAnnotations,
    PackEntryKind,
    PackHeadRef,
)
from medulla.generated.digest import framed_sha256

GRAPH = "__commons__"
MARKING = "ranking-narrows"
ROLE = "suite:ranking-reader"
HIGH_Q16 = 65_536
NEED = "eg:capability/retrieval"

pytestmark = [
    pytest.mark.spec("MEDULLA-DECISION-ENGINE-R009"),
    pytest.mark.spec("MEDULLA-DECISION-ENGINE-R089"),
]


def _connect(context: dict[str, object]) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=GRAPH,
        verified_context=context,
    )


@dataclass
class Setup:
    """The people, and three options of which the first wins by far."""

    word: str
    system: SyncMedullaClient
    #: Writes the options and may use each of them.
    author: SyncMedullaClient
    #: The person the winner is taken from.
    reader: SyncMedullaClient

    @property
    def label(self) -> str:
        return f"Option_{self.word}"

    @property
    def winner(self) -> str:
        return f"winner-{self.word}"

    @property
    def others(self) -> list[str]:
        return [f"other-{self.word}-{index}" for index in range(2)]

    def write(self, sharing: dict[str, Any]) -> None:
        """Write the options as rows; only the winner is shared as `sharing` says."""
        for option in (self.winner, *self.others):
            wins = option == self.winner
            self.author.nodes.add(
                option,
                {
                    "type": self.label,
                    "signal": 1.0 if wins else 0.0,
                    "_shared_scope": "org",
                    **(sharing if wins else {}),
                },
            )

    def rows(self) -> dict[str, Any]:
        return {
            "source": "graph",
            "graph": GRAPH,
            "plan": {"ops": [{"Scan": {"label": self.label}}]},
        }

    def register_reader(self, *roles: str) -> None:
        self.system.consensus.register_identity(
            f"usr:r-{self.word}",
            "Agent",
            [],
            ["commons-access", *roles],
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )


@pytest.fixture
def setup() -> Iterator[Setup]:
    word = f"w{uuid.uuid4().hex}"
    author, reader = f"usr:a-{word}", f"usr:r-{word}"
    register_commons_agents(author, reader)
    marked = ["*", f"marking:{MARKING}"]
    clients = [
        _connect(request_context(scopes=marked)),
        _connect(request_context(agent_id=author, scopes=marked)),
        _connect(request_context(agent_id=reader)),
    ]
    made = Setup(word, *clients)
    register_marking(made.system, MARKING)
    try:
        yield made
    finally:
        for option in (made.winner, *made.others):
            if made.system.nodes.has(option):
                made.system.nodes.remove(option)
        for client in clients:
            client.close()


Ask = Callable[[SyncMedullaClient], dict[str, Any]]


def _asks_by_head(setup: Setup, *, pinned: bool = True) -> Ask:
    """A question that a fitted head ranks; without the pinned policy it is logged."""
    schema, head = _publish_head(setup.system)
    component = _publish_policy(setup.system)
    policy = {"policy": "pinned", "component": component} if pinned else None

    def ask(client: SyncMedullaClient) -> dict[str, Any]:
        request = dc.decide_request(
            TEST_TENANT,
            ("rank.narrows", "rank", "ordinary"),
            setup.rows(),
            schema,
            head=head,
            policy=policy,
        )
        request["belief_as_of"] = []
        return client._send("Decide", {"request": request})["records"][0]

    return ask


def _asks_by_stored_scores(setup: Setup) -> Ask:
    """A question ranked from scores that are stored now, before any rule exists."""
    scorer = f"scorer-{setup.word}"
    body = ds.feature_schema_body([ds.feature("signal", ds.number("signal"))])
    schema = publish(
        setup.system, f"narrows-schema-{setup.word}", "feature_schema", body
    )
    scores = [
        {
            "document_id": option,
            "score_q16": 60_000 if option == setup.winner else 100 + index,
            "fidelity_lo_q16": 40_000,
            "fidelity_hi_q16": HIGH_Q16,
        }
        for index, option in enumerate((setup.winner, *setup.others))
    ]
    upload = {"scorer_id": scorer, "scorer_revision": 1, "scores": scores}
    op = dc.learn_op(TEST_TENANT, "upload_distilled_scores", upload=upload)
    setup.system._send("DecisionLog", {"op": op})

    def ask(client: SyncMedullaClient) -> dict[str, Any]:
        named = {"scorer_id": scorer, "scorer_revision": 1, "top_k": 3}
        request = dc.decide_request(
            TEST_TENANT,
            ("rank.narrows", "rank", "ordinary"),
            setup.rows(),
            schema,
            params=[dc.param("distilled_scorer", "distilled_scorer", named)],
            max_records=1,
        )
        request["belief_as_of"] = []
        return client._send("Decide", {"request": request})["records"][0]

    return ask


ASKS = {"head": _asks_by_head, "stored": _asks_by_stored_scores}

#: How the winner is shared so that the reader has no right to it.
RIGHTS: dict[str, dict[str, Any]] = {
    "private": {"_shared_scope": "private"},
    "marked": {"_markings": [MARKING]},
    # Shared with one person, who is not the reader.
    "named": {"_grants": ["usr:somebody-else"]},
}

#: Only who holds the role reads a row of this source.
OF_ROLE = {"source_access_public": False, "source_access_read_roles": [ROLE]}


def _order(record: dict[str, Any]) -> list[str]:
    outcome = record["outcome"]
    assert outcome["outcome"] == "advisory", outcome
    return [score["option_id"] for score in outcome["scores"]]


def _told(client: SyncMedullaClient, op: dict[str, Any], option: str) -> str:
    """The answer or the refusal of one read of the log, without the id it asks for."""
    try:
        answer = str(client._send("DecisionLog", {"op": op}))
    except EngineResponseError as refused:
        answer = str(refused)
    return answer.replace(option, "<asked>")


def _knows_nothing(setup: Setup, record: dict[str, Any]) -> None:
    """The record is the one of a question over the others."""
    assert setup.winner not in str(record)
    assert sorted(_order(record)) == setup.others
    assert record["outcome"]["ranked_total"] == len(setup.others)


@pytest.mark.parametrize("learned", ASKS)
@pytest.mark.parametrize("right", RIGHTS)
def test_an_option_without_the_right_to_it_is_in_no_answer(
    setup: Setup, learned: str, right: str
) -> None:
    ask = ASKS[learned](setup)
    setup.write(RIGHTS[right])
    setup.register_reader()
    of_author = _order(ask(setup.author))
    if right == "marked":
        # A decision is kept, so it rests on no marked row, whoever asks.
        assert setup.winner not in of_author
    else:
        assert of_author[0] == setup.winner
    hidden = ask(setup.reader)
    _knows_nothing(setup, hidden)
    # The answer is the one the reader gets when the winner does not exist at all.
    setup.system.nodes.remove(setup.winner)
    assert ask(setup.reader)["outcome"] == hidden["outcome"]


@pytest.mark.parametrize("learned", ASKS)
@pytest.mark.parametrize("rule", ["role", "row"])
def test_a_rule_added_between_two_questions_acts_on_the_second(
    setup: Setup, learned: str, rule: str
) -> None:
    """`role`: nothing is written to the graph, only the person loses the role."""
    ask = ASKS[learned](setup)
    setup.write(OF_ROLE if rule == "role" else {})
    setup.register_reader(ROLE)
    first = ask(setup.reader)
    assert _order(first)[0] == setup.winner
    if rule == "role":
        setup.register_reader()
    else:
        change = {"_markings": [MARKING]}
        assert setup.author.nodes.compare_and_set(setup.winner, {}, change)
    _knows_nothing(setup, ask(setup.reader))


def test_a_tool_outside_the_set_of_the_person_is_in_no_answer(setup: Setup) -> None:
    """The tools a person may use are a rule of the host, stated with the question."""
    body = ds.feature_schema_body([ds.feature("signal", ds.coverage_fraction("needs"))])
    schema, head = _publish_head(setup.system, body)
    policy = _publish_policy(setup.system)
    for tool in (setup.winner, *setup.others):
        wins = tool == setup.winner
        request = publication(tool, "tool", {})
        component = request["op"]["request"]["component"]
        component["classification"] = [NEED] if wins else []
        setup.system._send("AgentComponent", request)

    def ask(tools: list[str]) -> dict[str, Any]:
        request = dc.decide_request(
            TEST_TENANT,
            ("rank.narrows", "rank", "ordinary"),
            dc.library(["tool"]),
            schema,
            head=head,
            policy={"policy": "pinned", "component": policy},
            params=[
                dc.param("needs", "iri_list", [NEED]),
                *dc.tool_set_params(None, tools),
            ],
        )
        request["belief_as_of"] = []
        return setup.reader._send("Decide", {"request": request})["records"][0]

    assert _order(ask([setup.winner, *setup.others]))[0] == setup.winner
    _knows_nothing(setup, ask(setup.others))


@pytest.mark.parametrize("right", RIGHTS)
def test_no_explanation_of_a_logged_decision_tells_the_option(
    setup: Setup, right: str
) -> None:
    """A decision that is logged, and what the log says of it afterwards."""
    ask = _asks_by_head(setup, pinned=False)
    setup.write(RIGHTS[right])
    reader = setup.reader
    record = ask(reader)
    assert record["outcome"]["outcome"] == "abstained", record["outcome"]
    assert setup.winner not in str(record)
    committed = reader._send("DecisionLog", {"op": dc.commit_op(record)})
    assert setup.winner not in str(committed)
    record_id = record["record_id"]
    for op in (
        dc.get_op(TEST_TENANT, record_id),
        dc.provenance_op(TEST_TENANT, record_id),
    ):
        answer = str(reader._send("DecisionLog", {"op": op}))
        assert setup.others[0] in answer or op["op"] == "provenance"
        assert setup.winner not in answer
    # Asked for by its name, it is what an option is that nobody ever made.
    asked, unknown = (
        _told(reader, dc.why_not_op(TEST_TENANT, record_id, option), option)
        for option in (setup.winner, f"never-{setup.word}")
    )
    assert asked == unknown


TASK = "export the quarterly sales report to a file"


def _tool(connector: str, name: str, description: str) -> ConnectorPackEntryContent:
    return ConnectorPackEntryContent(
        kind=PackEntryKind.TOOL,
        uri=f"tool://{connector}/{name}",
        name=name,
        media_type="application/json",
        body=json.dumps({"name": name, "description": description}).encode(),
        input_schema=b'{"type":"object"}',
        annotations=PackAnnotations(schema_tokens=10),
    )


@dataclass
class Connectors:
    """Two connectors; the best tool for the task is one of the first."""

    best: str
    other: str
    schema: dict[str, Any]
    head: PackHeadRef | None = None

    def offer(self, connector: str, *, whole: bool = True) -> None:
        """Import the pack of `connector`; not `whole`: without its best tool."""
        tools = [
            _tool(connector, f"file_{index}", f"write file number {index}")
            for index in range(3)
        ]
        first = connector == self.best
        if first and whole:
            tools.append(_tool(connector, "winner", TASK))

        async def imported() -> dict[str, Any]:
            client = await MedullaClient.connect(
                socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
                graph_name=GRAPH,
                verified_context=request_context(),
            )
            try:
                head = self.head if first else None
                result = await import_entries(client, connector, tools, head)
                assert result["result"] == "imported", result
                return result
            finally:
                await client.close()

        result = asyncio.run(imported())
        if first:
            receipt = result["receipt"]
            self.head = PackHeadRef(
                pack_digest=receipt["pack_digest"],
                binding_revision=receipt["binding_revision"],
            )

    def shows(self, client: SyncMedullaClient, connector: str, best: bool) -> None:
        """Wait until the pack is there, with its best tool or without."""
        deadline = time.monotonic() + 60
        while True:
            found = str(self.ask(client, connector)["outcome"])
            if f"{connector}/" in found and ("winner" in found) is best:
                return
            assert time.monotonic() < deadline, found
            time.sleep(0.2)

    def graph(self, connector: str) -> str:
        """The graph a pack is kept in; a denial on it is a denial on the pack."""
        domain = b"eg/connector-pack-projection-graph/v1"
        digest = framed_sha256(domain, [TEST_TENANT.encode(), connector.encode()])
        return f"pack__{digest.removeprefix('sha256:')}"

    def ask(self, client: SyncMedullaClient, *servers: str) -> dict[str, Any]:
        request = dc.tool_assignment_request(
            TEST_TENANT,
            "tools.narrow",
            self.schema,
            task_text=TASK,
            top_k=10,
            servers=list(servers),
        )
        return client._send("Decide", {"request": request})["records"][0]


@pytest.fixture
def connectors(setup: Setup) -> Connectors:
    body = ds.feature_schema_body([ds.feature("signal", ds.number("signal"))])
    schema = publish(setup.system, f"tools-schema-{setup.word}", "feature_schema", body)
    made = Connectors(f"best-{setup.word}", f"other-{setup.word}", schema)
    for connector in (made.best, made.other):
        made.offer(connector)
        made.shows(setup.system, connector, connector == made.best)
    return made


def _told_of_tools(record: dict[str, Any]) -> tuple[Any, list[str]]:
    """The answer and the reasons of a question about tools."""
    return record["outcome"], sorted(str(each["fact"]) for each in record["premises"])


def test_a_denied_pack_gives_the_tool_search_nothing(
    setup: Setup, connectors: Connectors
) -> None:
    both = (connectors.best, connectors.other)
    for client in (setup.system, setup.reader):
        first = _order(connectors.ask(client, *both))[0]
        assert connectors.best in first and "winner" in first
    role = f"suite:denied-{setup.word}"
    setup.system.rbac.add_role(role)
    denied = {"Graph": connectors.graph(connectors.best)}
    setup.system.rbac.add_grant(role, denied, "Read", "Deny")
    setup.register_reader(role)
    record = connectors.ask(setup.reader, *both)
    # The record repeats the question, which names the server; no answer does.
    answer = {key: value for key, value in record.items() if key != "inputs"}
    assert connectors.best not in str(answer)
    asked = str(record["inputs"])
    assert asked.count(connectors.best) == asked.count(connectors.other) == 1
    alone = connectors.ask(setup.reader, connectors.other)
    assert _told_of_tools(record) == _told_of_tools(alone)


def test_a_tool_its_connector_withdrew_is_in_no_search(
    setup: Setup, connectors: Connectors
) -> None:
    both = (connectors.best, connectors.other)
    of_other = _told_of_tools(connectors.ask(setup.reader, connectors.other))
    assert "winner" in _order(connectors.ask(setup.reader, *both))[0]
    connectors.offer(connectors.best, whole=False)
    connectors.shows(setup.system, connectors.best, False)
    assert "winner" not in str(connectors.ask(setup.reader, *both))
    # Nor does a number tell somebody without that connector that it changed.
    assert _told_of_tools(connectors.ask(setup.reader, connectors.other)) == of_other
