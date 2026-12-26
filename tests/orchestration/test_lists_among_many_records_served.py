"""A list of leases or work items among many other records, asked over the wire.

The lists read their own index. A page is full or the last one, so a caller that reads
one page of the waiting approvals has all of them, however many other records the graph
holds.
`MEDULLA_TEST_OTHER_RECORDS` sets their number; the release run uses one million.
"""

from __future__ import annotations

import os
import time

import pytest
from conftest import TEST_TENANT
from test_agent_plan_served import _engine

pytestmark = pytest.mark.no_engine  # The test owns its engine and restarts it.

OTHERS = int(os.environ.get("MEDULLA_TEST_OTHER_RECORDS", "20000"))
WAITING, ENDED = 100, 40


def _issue(client, number: int) -> None:
    now_ms = int(time.time() * 1000)
    client.control_leases.issue(
        tenant=TEST_TENANT,
        lease_id=f"action_approval:{number:04}",
        kind="action.approval",
        grant={"call": number},
        issued_at_ms=now_ms,
        expires_at_ms=now_ms + 3_600_000,
        hard_expires_at_ms=now_ms + 7_200_000,
        idempotency_key=f"issue:{number}",
    )


def _waiting(client, limit: int = 100, cursor: str | None = None) -> dict:
    return client.control_leases.list(
        tenant=TEST_TENANT,
        kind="action.approval",
        status="active",
        limit=limit,
        cursor=cursor,
    )


def _fastest(call) -> float:
    took = []
    for _ in range(5):
        start = time.perf_counter()
        call()
        took.append(time.perf_counter() - start)
    return min(took)


# spec: MEDULLA-DURABLE-KERNEL-R028.10
def test_a_list_costs_what_it_shows_and_not_what_the_graph_holds(tmp_path) -> None:
    with _engine(tmp_path, first=True) as client:
        for number in range(WAITING + ENDED):
            _issue(client, number)
        for number in range(WAITING, WAITING + ENDED):
            client.control_leases.transition(
                tenant=TEST_TENANT,
                lease_id=f"action_approval:{number:04}",
                expected_revision=1,
                to="revoked",
                idempotency_key=f"end:{number}",
            )
        few = _fastest(lambda: _waiting(client))
        # The ids lie before and after those of the leases.
        for start in range(0, OTHERS, 2_000):
            client.lifecycle.batch_update(
                [
                    {
                        "op": "add_node",
                        "id": f"{'a' if number % 2 else 'z'}-page-{number}",
                        "properties": {"type": "Page", "number": number},
                    }
                    for number in range(start, min(start + 2_000, OTHERS))
                ]
            )

        page = _waiting(client)
        assert len(page["leases"]) == WAITING
        assert page["next_cursor"] is None
        many = _fastest(lambda: _waiting(client))
        print(f"{few * 1000:.1f} ms alone, {many * 1000:.1f} ms among {OTHERS}")
        assert many < few * 3 + 0.02

        seen, cursor = [], None
        while True:
            part = _waiting(client, limit=30, cursor=cursor)
            seen += [lease["lease_id"] for lease in part["leases"]]
            cursor = part["next_cursor"]
            if cursor is None:
                break
            assert len(part["leases"]) == 30, "only the last page is short"
        assert seen == [f"action_approval:{number:04}" for number in range(WAITING)]

    with _engine(tmp_path, first=False) as client:
        assert len(_waiting(client)["leases"]) == WAITING, "after a restart"
