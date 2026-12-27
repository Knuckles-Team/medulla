"""The engine keeps a record several persons work on, and only through its own operation.

A failed run or gate counts up the defect somebody else's failure opened, a changeset waits
for a requirement beside the changesets of others, and a sealed verdict stays as it is. A
direct write of the same row by the same person stays refused (MEDULLA-IDENTITY-R760.45).
"""

from __future__ import annotations

import asyncio
import json
import os
import uuid
from typing import Any

import msgpack
import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    register_commons_agents,
    request_context,
)

from medulla.client import EngineResponseError, MedullaClient, SyncMedullaClient
from sdlc._landing_fixture import LandingRepo, add_node, body
from sdlc._spec_fixture import repository_files, row_id, scope_of

READING = "shared with you for reading"
#: What a run or a gate of somebody else leaves of an open defect.
KEPT = ("_owner", "defect_id", "title", "status", "severity", "intake", "created_at")


async def _connect(agent: str = TEST_AGENT_ID) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(agent_id=agent),
        timeout=60,
    )


def _reads_only(agent: str, graph: str) -> None:
    """Take the write right on ``graph`` from ``agent``; it still reads."""
    system = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        role = f"graph-access:{graph}:reader"
        system.rbac.add_role(role)
        system.rbac.add_grant(role, {"Graph": graph}, "Read")
        system.consensus.register_identity(
            agent,
            "Agent",
            [],
            [role],
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
    finally:
        system.close()


class Team:
    """Three persons who work on one repository."""

    def __init__(self) -> None:
        word = uuid.uuid4().hex[:10]
        self.graph = f"several-{word}"
        self.names = {who: f"usr:{who}-{word}" for who in ("ann", "bob", "cal")}
        self.clients: dict[str, MedullaClient] = {}

    async def __aenter__(self) -> Team:
        register_commons_agents(*self.names.values(), graph=self.graph)
        self.system = await _connect()
        self.repo = await LandingRepo.create(
            self.system, self.graph, *self.names.values()
        )
        for who, name in self.names.items():
            self.clients[who] = await _connect(name)
        return self

    async def __aexit__(self, *_: object) -> None:
        await self.repo.close()
        for client in (*self.clients.values(), self.system):
            await client.close()

    async def node(self, node_id: str) -> dict[str, Any]:
        reply = await self.system._send(
            "GetNodeProperties", {"node_id": node_id}, self.graph
        )
        return body(reply)

    async def links(self, source: str, target: str) -> list[str]:
        found = await self.system._send(
            "GetEdgeProperties", {"source_id": source, "target_id": target}, self.graph
        )
        return sorted(body(edge)["relationship"] for edge in body(found) or [])

    async def failed_run(self, who: str) -> Any:
        run = f"run:{who}-{uuid.uuid4().hex[:6]}"
        trace = {
            "node_type": "RunTrace",
            "run_trace_id": run,
            "runTaskClass": "fix",
            "terminationReason": "step_budget",
        }
        answer = await self.clients[who]._send(
            "AddNode",
            {"node_id": run, "properties_msgpack": _packed(trace)},
            self.graph,
        )
        return run, answer

    async def change(self, who: str) -> dict[str, Any]:
        """A changeset of ``who`` that names the first requirement."""
        client, branch = self.clients[who], f"{who}/{uuid.uuid4().hex[:6]}"
        run = f"run-{uuid.uuid4().hex[:8]}"
        await add_node(client, self.graph, run, {"kind": "run_trace"})
        await self.repo.branch(branch)
        text = f"feat: {who}\n\nSpec: {row_id(1)}"
        receipt = await self.repo.submit(
            client, branch, f"src/{who}.txt", who.encode(), text, run_trace_id=run
        )
        return {**receipt, "branch": branch}


def _packed(properties: dict[str, Any]) -> bytes:
    return msgpack.packb(properties, use_bin_type=True)


async def _refused_directly(
    team: Team, who: str, node_id: str, why: str = READING
) -> None:
    before = await team.node(node_id)
    # The time of a row is the engine's, so a write does not name it.
    named = {key: value for key, value in before.items() if key != "tx_from"}
    with pytest.raises(EngineResponseError, match=why):
        await add_node(
            team.clients[who], team.graph, node_id, {**named, "title": "mine"}
        )
    with pytest.raises(EngineResponseError, match=why):
        await team.clients[who]._send("RemoveNode", {"node_id": node_id}, team.graph)
    assert await team.node(node_id) == before


async def _failed_runs() -> None:
    async with Team() as team:
        defect = f"defect:{team.graph}/def-0001"
        await team.failed_run("ann")
        opened = await team.node(defect)
        assert opened["_owner"] == team.names["ann"]
        run, answer = await team.failed_run("bob")
        counted = await team.node(defect)
        assert counted["symptom_count"] == 2
        assert {key: counted[key] for key in KEPT} == {key: opened[key] for key in KEPT}
        symptoms = json.loads(counted["defect_record"])["symptoms"]
        assert symptoms[1]["source_record_id"] == run
        assert symptoms[0] == json.loads(opened["defect_record"])["symptoms"][0]
        # The answer is that of any node, and tells nothing of the defect.
        assert team.names["ann"] not in repr(answer) and "defect" not in repr(answer)

        await _refused_directly(team, "bob", defect)
        # Who may not write the run counts nothing up.
        _reads_only(team.names["cal"], team.graph)
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            await team.failed_run("cal")
        assert await team.node(defect) == counted


@pytest.mark.spec("MEDULLA-IDENTITY-R760.45")
def test_a_failed_run_counts_up_the_defect_of_somebody_else() -> None:
    asyncio.run(_failed_runs())


async def _waiting_changesets() -> None:
    async with Team() as team:
        requirement = f"requirement:{team.graph}:{row_id(1)}"
        bucket = f"unresolved:{requirement}"
        commits = {}
        for who in ("ann", "bob", "cal"):
            receipt = await team.change(who)
            commits[who] = f"commit:{receipt['changeset']['id']}"
            assert await team.links(commits[who], bucket) == ["awaits"]
        assert (await team.node(bucket))["_owner"] == team.names["ann"]
        await _refused_directly(team, "bob", bucket)

        _reads_only(team.names["cal"], team.graph)
        files = repository_files(team.graph, rows=1, tasks=1, contracts=0)

        async def indexed() -> None:
            await team.system.graph.index_repository(
                files, scope=scope_of(team.graph, files), graph=team.graph
            )

        # An indexed row is read by the system until somebody shares it, and nobody's
        # changeset is linked to a requirement its submitter may not read.
        await indexed()
        for commit in commits.values():
            assert await team.links(commit, bucket) == ["awaits"]
        grant = {"node_id": requirement, "scope": "tenant", "grantees": []}
        await team.system._send("RbacAdmin", {"op": {"ShareGrant": grant}}, team.graph)
        await indexed()
        # Each is released by itself; one whose submitter lost the right waits on.
        for who in ("ann", "bob"):
            assert await team.links(commits[who], requirement) == ["citesRequirement"]
            assert await team.links(commits[who], bucket) == []
        assert await team.links(commits["cal"], requirement) == []
        assert await team.links(commits["cal"], bucket) == ["awaits"]

        register_commons_agents(team.names["cal"], graph=team.graph)
        # The same repository again releases the last one, and nothing waits any more.
        await indexed()
        assert await team.links(commits["cal"], requirement) == ["citesRequirement"]
        assert not await team.repo.has_node(bucket)


@pytest.mark.spec("MEDULLA-IDENTITY-R760.45")
def test_each_waiting_changeset_is_released_by_itself() -> None:
    asyncio.run(_waiting_changesets())


async def _verdicts() -> None:
    async with Team() as team:
        first = await team.change("ann")
        judge = LandingRepo(team.clients["bob"], team.graph, team.repo.gate)
        red = await judge.record(first, first["branch"], verdict="fail")
        sealed = await team.node(red["node_id"])
        assert (sealed["_owner"], sealed["verdict"]) == (team.names["bob"], "fail")

        # Nobody replaces it, by the operation or directly.
        other = LandingRepo(team.clients["ann"], team.graph, team.repo.gate)
        with pytest.raises(EngineResponseError, match="GATE_VERDICT_SEALED"):
            await other.record(first, first["branch"], verdict="pass")
        await _refused_directly(team, "ann", red["node_id"], "GATE_VERDICT_SEALED")

        # The green one judges the next changeset, and the red one stays readable.
        second = await team.change("ann")
        green = await other.record(second, second["branch"], verdict="pass")
        assert (await team.node(green["node_id"]))["verdict"] == "pass"
        assert await team.node(red["node_id"]) == sealed

        # A second failure of the gate counts up the defect, whoever ran it.
        defect = f"defect:{team.graph}/def-0001"
        opened = await team.node(defect)
        third = await team.change("ann")
        await other.record(third, third["branch"], verdict="fail")
        counted = await team.node(defect)
        assert counted["symptom_count"] == opened["symptom_count"] + 1 == 2
        assert {key: counted[key] for key in KEPT} == {key: opened[key] for key in KEPT}


@pytest.mark.spec("MEDULLA-IDENTITY-R760.45")
def test_a_verdict_of_somebody_else_stays_as_it_was_sealed() -> None:
    asyncio.run(_verdicts())
