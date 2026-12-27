"""A run that waits for a person moves its own end (MEDULLA-IDENTITY-R742.5)."""

from __future__ import annotations

import time
import uuid
from typing import Any

import pytest
from conftest import TEST_TENANT, register_commons_agents, request_context
from memory.test_memory_links_served import GRAPH, connect, engine, identity
from test_canonical_body_served import _submit_request

from medulla.client import EngineResponseError, SyncMedullaClient

pytestmark = [
    pytest.mark.no_engine,
    pytest.mark.spec("MEDULLA-IDENTITY-R742.5"),
]
__all__ = ["engine"]
RIGHTS = [
    *("kg:read", "kg:write", "graph:read", "identity:self", "service:read"),
    *("work:read", "work:write", "work:claim", "work:submit"),
]
#: What the run holds of it.
RUN = ["kg:read", "graph:read", "work:read", "work:write"]
FIRST_MS = 6_000
UNUSABLE = "DELEGATION_INVALID"


def _now() -> int:
    return int(time.time() * 1000)


class Office:
    """Ada, for whom a host runs an agent, and the questions that the host files."""

    def __init__(self, socket_path: str) -> None:
        self.socket_path, word = socket_path, uuid.uuid4().hex
        self.ada, self.host = f"usr:ada-{word}", f"svc:host-{word}"
        register_commons_agents(
            self.host,
            socket_path=socket_path,
            auth_secret="synthetic-memory-links-secret",
        )  # nosec B106
        role = f"role-{word}"
        reach = [
            {"resource": {"Graph": GRAPH}, "action": action, "effect": "Allow"}
            for action in ("Read", "Write")
        ]
        held = {"role_id": role, "name": role, "scopes": RIGHTS, "graph_grants": reach}
        identity(socket_path, "access", "upsert_role", held)
        user = {"principal_id": self.ada, "username": role, "kind": "human"}
        identity(socket_path, "user", "create", {**user, "roles": [role]})
        self.person = self._as(self.ada)
        self.service = self._as(self.host)

    def _as(self, who: str, *more: str, **named: str) -> SyncMedullaClient:
        context = request_context(agent_id=who, scopes=[*RIGHTS, *more])
        return connect(self.socket_path, {**context, **named})

    def run(self) -> Run:
        return Run(self)

    def ask(self, run_id: str | None, span_ms: int = 60_000) -> str:
        """The host files a question of the run; without a run it names none."""
        lease, now = f"question:{uuid.uuid4().hex}", _now()
        self.service.control_leases.issue(
            tenant=TEST_TENANT,
            lease_id=lease,
            kind="action.approval",
            grant={"kind": "deploy", **({"run_id": run_id} if run_id else {})},
            issued_at_ms=now,
            expires_at_ms=now + span_ms,
            hard_expires_at_ms=now + span_ms,
            idempotency_key=f"issue-{lease}",
        )
        return lease

    def decide(self, lease: str) -> None:
        read = self.service.control_leases.get(tenant=TEST_TENANT, lease_id=lease)
        assert read is not None
        self.service.control_leases.transition(
            tenant=TEST_TENANT,
            lease_id=lease,
            expected_revision=read["revision"],
            to="consumed",
            idempotency_key=f"decide-{lease}",
        )


class Run:
    """One agent run for ada, with its work item, under a delegation that ends soon."""

    def __init__(self, office: Office) -> None:
        self.office = office
        self.run_id, self.delegation = (
            f"run-{uuid.uuid4().hex}",
            f"dlg-{uuid.uuid4().hex}",
        )
        self.recorded = _now()
        self.first_end = self.recorded + FIRST_MS
        record = {
            "tenant": TEST_TENANT,
            "principal": office.ada,
            "tool": "",
            "kind": "agent_run",
            "run_id": self.run_id,
            "agent": "agent-deploy",
            "operations": RUN,
            "expires_at": self.first_end,
        }
        request = {"work_item_id": self.delegation, "record": record}
        op = {"family": "delegation", "op": "record", "request": request}
        office.person._send("Identity", {"op": op}, GRAPH)
        self.item = self.submit(self.delegation)
        self.agent = office._as(
            office.host, "identity:delegate", delegation_id=self.delegation
        )

    def submit(self, delegation: str) -> str:
        item = f"work-item:{uuid.uuid4().hex}"
        request = _submit_request(item, _now())
        ada = self.office.ada
        request["context"].update(subject_id=ada, agent_id=ada)
        request["metadata"] = {"delegation_id": delegation}
        # The cases of this file share the queue of one tenant.
        request["max_tenant_in_flight"] = 4_096
        self.office.person.work_items.submit(request)
        return item

    def move(
        self,
        *approvals: str,
        remaining: int = 1_000,
        who: SyncMedullaClient | None = None,
        **changes: str,
    ) -> dict[str, Any]:
        request = {
            "tenant": TEST_TENANT,
            "delegation_id": self.delegation,
            "work_item_id": self.item,
            "approval_ids": sorted(approvals),
            "remaining_work_ms": remaining,
            **changes,
        }
        op = {"family": "delegation", "op": "extend", "request": request}
        answer = (who or self.agent)._send("Identity", {"op": op}, GRAPH)
        assert answer["kind"] == "delegation_extended"
        return answer["value"]

    def works(self) -> bool:
        try:
            read = self.agent.work_items.get(tenant=TEST_TENANT, work_item_id=self.item)
        except EngineResponseError as error:
            assert UNUSABLE in str(error)
            return False
        assert read is not None
        return True

    def past_its_first_end(self) -> None:
        time.sleep(max(0, self.first_end + 300 - _now()) / 1000)


@pytest.fixture
def office(engine: str) -> Office:
    return Office(engine)


def test_a_run_goes_on_after_the_person_took_longer_than_its_first_end(
    office: Office,
) -> None:
    run, other = office.run(), office.run()
    question = office.ask(run.run_id)
    moved = run.move(question)
    asked = office.service.control_leases.get(tenant=TEST_TENANT, lease_id=question)
    assert asked is not None
    assert moved == {
        "delegation_id": run.delegation,
        "expires_at_ms": asked["hard_expires_at_ms"] + 1_000,
        "bounded": False,
    }
    run.past_its_first_end()
    other.past_its_first_end()
    assert run.works()
    assert not other.works()
    # What has ended moves no end any more, also not with an open question of its own.
    with pytest.raises(EngineResponseError, match=UNUSABLE):
        other.move(office.ask(other.run_id))


def test_only_an_open_question_of_this_run_moves_the_end_away(office: Office) -> None:
    run, other = office.run(), office.run()
    decided = office.ask(run.run_id)
    office.decide(decided)
    for wrong in (office.ask(other.run_id), office.ask(None), decided, "question:none"):
        with pytest.raises(EngineResponseError, match="APPROVAL_NOT_OPEN"):
            run.move(office.ask(run.run_id), wrong)
    with pytest.raises(EngineResponseError, match="INVALID_ARGUMENT"):
        run.move(office.ask(run.run_id), remaining=FIRST_MS + 1)
    # Without a question the end only comes nearer.
    # (The engine counts the lifetime from its own clock, a moment after the test does.)
    remaining = FIRST_MS - 500
    time.sleep(max(0, run.first_end - remaining + 100 - _now()) / 1000)
    assert run.move(remaining=remaining)["expires_at_ms"] == run.first_end
    run.past_its_first_end()
    assert not run.works()


def test_only_the_run_itself_moves_its_end(office: Office) -> None:
    run, other = office.run(), office.run()
    question = office.ask(run.run_id)
    for who in (office.person, office.service, other.agent):
        with pytest.raises(EngineResponseError, match=UNUSABLE):
            run.move(question, who=who)
    # The item of another run does not carry this one.
    with pytest.raises(EngineResponseError, match=UNUSABLE):
        run.move(question, work_item_id=other.item)
    with pytest.raises(EngineResponseError, match=UNUSABLE):
        run.move(question, delegation_id=other.delegation)


def test_the_bound_counts_from_the_first_recording(office: Office) -> None:
    run = office.run()
    longest = 30 * 86_400_000
    ends = set()
    for _ in range(3):
        moved = run.move(office.ask(run.run_id, span_ms=longest))
        assert moved["bounded"]
        ends.add(moved["expires_at_ms"])
        time.sleep(0.05)
    (end,) = ends
    assert run.recorded + longest <= end <= run.recorded + longest + 5_000
    # It shortens at any time.
    near = run.move(remaining=1_000)
    assert near["expires_at_ms"] <= _now() + 1_000


def test_the_later_end_goes_with_the_run_or_the_person(office: Office) -> None:
    ended = office.run()
    ended.move(office.ask(ended.run_id))
    assert ended.works()
    office.person.work_items.cancel(
        tenant=TEST_TENANT,
        work_item_id=ended.item,
        idempotency_key=f"cancel-{ended.item}",
        now_ms=_now(),
        reason_ref="reason:stopped",
    )
    assert not ended.works()
    for family, op, request in (
        ("session", "revoke_all", {"id": office.ada}),
        ("user", "set_status", {"principal_id": office.ada, "status": "disabled"}),
    ):
        run = office.run()
        run.move(office.ask(run.run_id))
        assert run.works()
        identity(office.socket_path, family, op, request)
        assert not run.works(), op
