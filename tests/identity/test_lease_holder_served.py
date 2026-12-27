"""A lease of a work item is held by who claimed it (MEDULLA-IDENTITY-R760.41)."""

from __future__ import annotations

import time
import uuid
from typing import Any

import pytest
from conftest import TEST_TENANT
from memory.test_memory_links_served import Desk, desk, engine
from test_canonical_body_served import _claim_request, _submit_request

from medulla.client import EngineResponseError, SyncMedullaClient

pytestmark = [
    pytest.mark.no_engine,
    pytest.mark.spec("MEDULLA-IDENTITY-R760.41"),
]
__all__ = ["desk", "engine"]
WORK = [
    "service:read",
    "kg:write",
    "work:read",
    "work:write",
    "work:claim",
    "work:submit",
]

LANE_NAMES = (
    *("request_id", "lane_id", "repository_id", "base_ref", "branch", "host_ref"),
    *("resource_reservation_id", "workspace_ref", "worktree_locator", "session_id"),
    *("fairness_group", "quota_policy_name", "quota_policy_version"),
)


class Shift:
    """An item that ada claimed; bea says the same worker name, epoch and token."""

    def __init__(self, desk: Desk) -> None:
        self.ada = desk.connect(desk.claims(desk.ada, *WORK))
        self.bea = desk.connect(desk.claims(desk.bea, *WORK))
        self.item, self.now = f"work-item:{uuid.uuid4().hex}", int(time.time() * 1000)
        request = _submit_request(self.item, self.now)
        request["context"].update(subject_id=desk.ada, agent_id=desk.ada)
        # A lease that ends takes an attempt, so work with a single one is not ready again.
        request["max_attempts"] = 2
        self.ada.work_items.submit(request)
        claim = self.ada.work_items.claim(
            {**_claim_request(self.item, self.now + 1), "worker_ref": desk.ada},
            idempotency_key=f"claim-{self.item}",
        )
        assert claim["claimed"]
        self.fence: dict[str, Any] = {
            "tenant": TEST_TENANT,
            "work_item_id": self.item,
            "worker_id": desk.ada,
            "lease_epoch": claim["lease_epoch"],
            "fencing_token": claim["fencing_token"],
        }

    def renew(self, who: SyncMedullaClient) -> dict[str, Any]:
        now = int(time.time() * 1000)
        return who.work_items.renew(**self.fence, now_ms=now, lease_ms=60_000)

    def commit(self, who: SyncMedullaClient) -> dict[str, Any]:
        return who.work_items.commit_result(
            **self.fence,
            idempotency_key=f"commit-{uuid.uuid4().hex}",
            outcome="failed",
            now_ms=int(time.time() * 1000),
            error_ref="error:none",
        )

    def lane(self, who: SyncMedullaClient) -> str:
        intent = dict.fromkeys(LANE_NAMES, "lane:one") | {
            "schema_version": "1",
            "tenant_ref": TEST_TENANT,
            "base_sha": "a" * 40,
            "host_target_kind": "local",
            "host_target_alias": None,
            "owner_id": self.fence["worker_id"],
            "predicted_disk_bytes": 1,
            "ttl_ms": 60_000,
            "input_fingerprint": "v1:" + "0" * 64,
        }
        answer = who.development_lanes.reserve(
            {
                "schema_version": "1",
                "tenant_ref": TEST_TENANT,
                "work_item_id": self.item,
                "owner_id": self.fence["worker_id"],
                "attempt": 1,
                "lease_epoch": self.fence["lease_epoch"],
                "fencing_token": self.fence["fencing_token"],
                "work_item_fence": "fence:one",
                "intent": intent,
                "idempotency_key": "lane-one",
                "now_ms": int(time.time() * 1000),
            }
        )
        return answer["decision"]

    def defer(self, who: SyncMedullaClient) -> dict[str, Any]:
        now = int(time.time() * 1000)
        return who.work_items.defer(
            **self.fence,
            idempotency_key=f"defer-{uuid.uuid4().hex}",
            next_retry_at_ms=now + 1_000,
            now_ms=now,
        )

    def recover(self, who: SyncMedullaClient) -> str:
        answer = who.work_items.recover_lease(
            tenant=TEST_TENANT,
            work_item_id=self.item,
            idempotency_key=f"recover-{uuid.uuid4().hex}",
        )
        return answer["outcome"]

    def status(self) -> str:
        read = self.ada.work_items.get(tenant=TEST_TENANT, work_item_id=self.item)
        assert read is not None
        return read["status"]


def test_a_lease_serves_who_claimed_it_only(desk: Desk) -> None:
    shift = Shift(desk)
    held = shift.status()
    for act in (shift.renew, shift.commit, shift.defer):
        with pytest.raises(EngineResponseError, match="LEASE_HELD_BY_ANOTHER"):
            act(shift.bea)
        assert shift.status() == held
    assert shift.renew(shift.ada)["renewed"]
    assert shift.commit(shift.ada)["outcome"] == "failed"


def test_a_lane_is_reserved_under_the_lease_of_the_caller(desk: Desk) -> None:
    shift = Shift(desk)
    # No quota is declared: who holds the lease is told so, nobody else gets an answer.
    assert shift.lane(shift.ada) == "policy"
    with pytest.raises(EngineResponseError, match="LEASE_HELD_BY_ANOTHER"):
        shift.lane(shift.bea)


def test_an_administrator_ends_the_lease_of_a_worker_that_is_gone(desk: Desk) -> None:
    shift = Shift(desk)
    assert shift.recover(shift.bea) == "missing"
    assert shift.recover(shift.ada) == "missing"
    assert shift.recover(desk.system) == "recovered"
    assert shift.status() == "ready"
    assert shift.recover(desk.system) == "not_leased"
    assert not shift.renew(shift.ada)["renewed"]
