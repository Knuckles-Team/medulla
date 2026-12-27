"""Who claimed a run writes its plan and its checkpoints (MEDULLA-IDENTITY-R760.41)."""

from __future__ import annotations

import hashlib
import time
import uuid
from typing import Any

import pytest
from conftest import (
    TEST_AUDIENCE,
    TEST_POLICY_VERSION,
    TEST_TENANT,
    register_commons_agents,
    tenant_request_context,
)
from memory.test_memory_links_served import (
    GRAPH,
    SECRET,
    Desk,
    connect,
    desk,
    engine,
    identity,
)
from test_canonical_body_served import _claim_request, _submit_request

from identity.test_lease_holder_served import WORK
from medulla.client import EngineResponseError, SyncMedullaClient

pytestmark = [
    pytest.mark.no_engine,
    pytest.mark.spec("MEDULLA-IDENTITY-R760.41"),
]
__all__ = ["desk", "engine"]
NOT_ACTIVE = "DELEGATION_INVALID"
LOST = "live claim conflict|LEASE|STALE|FENC"
STATES = ("plan", "checkpoint")


def _now() -> int:
    return int(time.time() * 1000)


def _kept_as(who: str) -> str:
    return "principal:sha256:" + hashlib.sha256(who.encode()).hexdigest()


class Run:
    """A run that ada submitted and that a process of its own claimed for her."""

    def __init__(self, desk: Desk, *, named: bool = True, lease_ms: int = 60_000):
        self.desk, word = desk, uuid.uuid4().hex
        self.run_id, self.talk = f"run-{word}", f"talk-{word}"
        self.delegation = f"dlg-{word}"
        self.process = desk.connect(desk.claims(desk.host, *WORK))
        self.ada = desk.connect(desk.claims(desk.ada, *WORK))
        if named:
            self._delegate()
        self.item = self._submit(named)
        self.revisions: dict[str, int | None] = dict.fromkeys(STATES)
        self.fence = self.claim(self.process, desk.host, lease_ms)

    def _delegate(self) -> None:
        record = {
            "tenant": TEST_TENANT,
            "principal": self.desk.ada,
            "tool": "",
            "kind": "agent_run",
            "run_id": self.run_id,
            "agent": self.desk.agent,
            "operations": ["node:read"],
            "expires_at": _now() + 600_000,
        }
        request = {"work_item_id": self.delegation, "record": record}
        op = {"family": "delegation", "op": "record", "request": request}
        self.desk.person._send("Identity", {"op": op}, GRAPH)

    def _submit(self, named: bool) -> str:
        now = _now()
        request = _submit_request("", now)
        request.update(
            run_id=self.run_id,
            work_item_id=None,
            idempotency_key=self.run_id,
            kind="agent_turn",
            max_attempts=3,
            max_tenant_in_flight=4_096,
            metadata={"delegation_id": self.delegation} if named else {},
            conversation={
                "schema_version": "1",
                "context_id": self.talk,
                "expected_revision": 0,
                "predecessor_run_id": None,
            },
        )
        request["context"].update(
            subject_id=self.desk.ada,
            agent_id=self.desk.ada,
            audience=TEST_AUDIENCE,
            policy_version=TEST_POLICY_VERSION,
            expires_at_ms=now + 60_000,
        )
        return self.ada.work_items.submit(request)["work_item_id"]

    def claim(
        self, who: SyncMedullaClient, name: str, lease_ms: int = 60_000
    ) -> dict[str, Any]:
        """The fence of a claim that names ada as the submitter it works for."""
        asked = _claim_request(self.item, _now())
        asked.update(worker_ref=name, lease_ms=lease_ms, max_tenant_in_flight=4_096)
        asked["expected_submitter"] = self.desk.ada
        claim = who.work_items.claim(asked, idempotency_key=uuid.uuid4().hex)
        assert claim["claimed"], claim
        return {
            "worker_id": name,
            "lease_epoch": claim["lease_epoch"],
            "fencing_token": claim["fencing_token"],
        }

    def write(
        self,
        who: SyncMedullaClient,
        state: str,
        *,
        tenant: str = TEST_TENANT,
        **fence: Any,
    ) -> dict[str, Any]:
        fenced = {**self.fence, **fence}
        now, before = _now(), self.revisions[state]
        if state == "plan":
            items = [{"text": "Read the notes", "status": "in_progress"}]
            snapshot = {
                "run_id": self.run_id,
                "revision": 0 if before is None else before + 1,
                "observed_at_ms": now,
                "expires_at_ms": now + 1_000,
                # The first plan of a run is empty.
                "items": [] if before is None else items,
            }
            key = uuid.uuid4().hex
            request = {**fenced, "tenant": tenant, "idempotency_key": key}
            answer = who._send(
                "PublishCurrentPlan",
                {"request": {**request, "snapshot": snapshot}},
                GRAPH,
                idempotency_key=key,
            )
        else:
            content = f'{{"phase":"step","next_step":{(before or 0) + 1}}}'
            answer = who.work_items.publish_checkpoint(
                tenant=tenant,
                work_item_id=self.item,
                run_id=self.run_id,
                context_id=self.talk,
                expected_revision=before,
                snapshot={
                    "content": content,
                    "payload_digest": hashlib.sha256(content.encode()).hexdigest(),
                    "short_term": [],
                    "long_term": [],
                },
                idempotency_key=uuid.uuid4().hex,
                **fenced,
            )
        self.revisions[state] = answer["revision"]
        return answer

    def read(self) -> dict[str, Any]:
        """The state of the run as ada sees it."""
        plan = self.ada._send(
            "GetCurrentPlan", {"tenant": TEST_TENANT, "run_id": self.run_id}, GRAPH
        )
        checkpoint = self.ada.work_items.get_checkpoint(
            tenant=TEST_TENANT,
            work_item_id=self.item,
            run_id=self.run_id,
            context_id=self.talk,
        )
        return {
            "plan": plan and plan["revision"],
            "checkpoint": checkpoint and checkpoint["revision"],
        }

    def refuses(
        self, who: SyncMedullaClient, state: str, code: str, **more: Any
    ) -> None:
        before = self.read()
        with pytest.raises(EngineResponseError, match=code):
            self.write(who, state, **more)
        assert self.read() == before


@pytest.mark.parametrize("state", STATES)
def test_the_process_that_claimed_a_run_writes_its_state(
    desk: Desk, state: str
) -> None:
    run = Run(desk)
    first = run.write(run.process, state)["revision"]
    second = run.write(run.process, state)["revision"]
    assert second == first + 1
    assert run.read()[state] == second
    # The audit says which process wrote, and for whom.
    op = "PublishCurrentPlan" if state == "plan" else "PublishRunCheckpoint"
    page = desk.system.admin.audit_list(chain="graph", op=op, limit=500)
    mine = [
        record["event_line"]
        for record in page["records"]
        if _kept_as(desk.ada) in record["event_line"]
        and "|status=ok|" in record["event_line"]
    ]
    assert len(mine) == 2, page
    assert all(_kept_as(desk.host) in line for line in mine)


@pytest.mark.parametrize("state", STATES)
def test_nobody_without_the_lease_writes_the_state_of_a_run(
    desk: Desk, state: str
) -> None:
    run = Run(desk)
    run.write(run.process, state)
    # Not the person herself: she would change what her run goes on from.
    run.refuses(run.ada, state, "LEASE_HELD_BY_ANOTHER")
    # Not another process, whatever it says, nor another person.
    other = f"svc:other-{uuid.uuid4().hex}"
    register_commons_agents(other, socket_path=desk.socket_path, auth_secret=SECRET)
    second = desk.connect(desk.claims(other, *WORK))
    bea = desk.connect(desk.claims(desk.bea, *WORK))
    for stranger in (second, bea):
        run.refuses(stranger, state, "ACCESS_DENIED")
    # Not under an earlier or a later counter of the lease.
    token, epoch = run.fence["fencing_token"], run.fence["lease_epoch"]
    for stale in (
        {"fencing_token": token - 1},
        {"fencing_token": token + 1},
        {"lease_epoch": epoch + 1},
    ):
        run.refuses(run.process, state, LOST, **stale)
    # Not from another tenant, whose word for this one does not count either.
    elsewhere = connect(
        desk.socket_path,
        tenant_request_context(
            "tenant:elsewhere", agent_id=desk.host, scopes=[*WORK, "kg:read"]
        ),
    )
    for tenant in (TEST_TENANT, "tenant:elsewhere"):
        run.refuses(elsewhere, state, "ACCESS_DENIED|TENANT|denied", tenant=tenant)
    run.write(run.process, state)


@pytest.mark.parametrize("state", STATES)
def test_a_lease_that_ended_writes_no_more(desk: Desk, state: str) -> None:
    run = Run(desk, lease_ms=1_500)
    run.write(run.process, state)
    time.sleep(1.6)
    run.refuses(run.process, state, LOST)
    # Replaced by a second claim: the first fence is an old one for its process too.
    old, run.fence = run.fence, run.claim(run.process, desk.host)
    run.refuses(run.process, state, LOST, **old)
    run.write(run.process, state)
    # Given up.
    now = _now()
    run.process.work_items.defer(
        tenant=TEST_TENANT,
        work_item_id=run.item,
        **run.fence,
        idempotency_key=uuid.uuid4().hex,
        next_retry_at_ms=now + 60_000,
        now_ms=now,
    )
    run.refuses(run.process, state, f"ACCESS_DENIED|{LOST}")


@pytest.mark.parametrize("state", STATES)
def test_a_person_without_the_right_has_no_state_written_for_her(
    desk: Desk, state: str
) -> None:
    withdrawn, undelegated = Run(desk), Run(desk, named=False)
    withdrawn.write(withdrawn.process, state)
    identity(desk.socket_path, "delegation", "revoke", {"id": withdrawn.delegation})
    withdrawn.refuses(withdrawn.process, state, NOT_ACTIVE)
    # A run nobody delegated is worked by its submitter only.
    undelegated.refuses(undelegated.process, state, NOT_ACTIVE)
    # The role that held the right of the run is taken from her.
    demoted = Run(desk)
    demoted.write(demoted.process, state)
    role = f"role-{desk.word}"
    empty = {"role_id": role, "name": role, "scopes": ["kg:read"], "graph_grants": []}
    reach = {"resource": {"Graph": GRAPH}, "action": "Read", "effect": "Allow"}
    empty["graph_grants"] = [reach]
    identity(desk.socket_path, "access", "upsert_role", empty)
    before = demoted.revisions[state]
    with pytest.raises(EngineResponseError, match=NOT_ACTIVE):
        demoted.write(demoted.process, state)
    assert demoted.revisions[state] == before
