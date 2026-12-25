"""Agent-turn WorkItem queue refusals over the authenticated native TCP wire."""

import copy
import time
import uuid

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_AUDIENCE,
    TEST_POLICY_VERSION,
    TEST_TENANT,
)
from test_work_item_retry_identity import _submit_request

from medulla.client import EngineResponseError

pytestmark = [pytest.mark.no_engine]


@pytest.fixture
def queue_client(request):
    from decide import test_run_work_item_served as served

    yield from served.authenticated_plan_session(request.getfixturevalue("tmp_path"))


def _turn(run_id: str, *, max_in_flight: int = 4096, conversation=None) -> dict:
    now = int(time.time() * 1000)
    request = _submit_request()
    request.update(
        run_id=run_id,
        work_item_id=None,
        idempotency_key=run_id,
        kind="agent_turn",
        max_tenant_in_flight=max_in_flight,
        conversation=conversation,
    )
    request["context"].update(
        request_id=run_id,
        trace_id=run_id,
        subject_id=TEST_AGENT_ID,
        tenant_id=TEST_TENANT,
        agent_id=TEST_AGENT_ID,
        audience=TEST_AUDIENCE,
        policy_version=TEST_POLICY_VERSION,
        graph="__commons__",
        scopes=["*"],
        issued_at_ms=now,
        expires_at_ms=now + 60_000,
    )
    return request


def _absent(client, run_id: str) -> bool:
    return client.work_items.get_run(tenant=TEST_TENANT, run_id=run_id) is None


# spec: MEDULLA-DURABLE-KERNEL-R750.752
@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R750.752")
def test_full_queue_stale_head_and_bad_capability_refuse(queue_client):
    client = queue_client
    stem = uuid.uuid4().hex
    now = int(time.time() * 1000)
    first = client.work_items.submit(_turn("full-a-" + stem, max_in_flight=1))

    # In-flight count meets max_tenant_in_flight: typed refusal, nothing written.
    full = r"WORK_QUEUE_FULL: tenant has 1 in-flight WorkItems \(limit 1\)"
    with pytest.raises(EngineResponseError, match=full):
        client.work_items.submit(_turn("full-b-" + stem, max_in_flight=1))
    assert _absent(client, "full-b-" + stem)

    # A second turn on a context whose head moved refuses with the conflict.
    head = {
        "schema_version": "1",
        "context_id": "ctx-" + stem,
        "expected_revision": 0,
        "predecessor_run_id": None,
    }
    # Cancel the full-queue item first so the context turns are admitted.
    client.work_items.cancel(
        tenant=TEST_TENANT,
        work_item_id=first["work_item_id"],
        idempotency_key=stem + ":cancel-1",
        now_ms=now,
    )
    client.work_items.submit(_turn("ctx-a-" + stem, conversation=copy.deepcopy(head)))
    with pytest.raises(EngineResponseError, match="CONVERSATION_CONFLICT"):
        client.work_items.submit(_turn("ctx-b-" + stem, conversation=head))
    assert _absent(client, "ctx-b-" + stem)

    # An unverifiable claim capability refuses as ACCESS_DENIED.
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        client.work_items.verify_capability(
            {
                "schema_version": "1",
                "work_item_id": first["work_item_id"],
                "capability": b"forged",
            }
        )

    # Cancel of a terminal item is a Noop and changes nothing.
    terminal = client.work_items.get(
        tenant=TEST_TENANT, work_item_id=first["work_item_id"]
    )
    again = client.work_items.cancel(
        tenant=TEST_TENANT,
        work_item_id=first["work_item_id"],
        idempotency_key=stem + ":cancel-2",
        now_ms=now,
    )
    assert again["outcome"] == "noop"
    assert (
        client.work_items.get(tenant=TEST_TENANT, work_item_id=first["work_item_id"])
        == terminal
    )

    # Cross-tenant: a foreign tenant is refused (it never sees the item) and the
    # refusal touched nothing.
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        client.work_items.get(
            tenant="tenant-foreign", work_item_id=first["work_item_id"]
        )
    assert (
        client.work_items.get(tenant=TEST_TENANT, work_item_id=first["work_item_id"])
        == terminal
    )


# spec: MEDULLA-DURABLE-KERNEL-R750.753
@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R750.753")
def test_cancel_reaches_leased_worker_on_renew(queue_client):
    """Verifies MEDULLA-DURABLE-KERNEL-R750.753: hot-path proof."""
    client = queue_client
    stem = uuid.uuid4().hex
    now = int(time.time() * 1000)
    item = client.work_items.submit(_turn("hot-" + stem))["work_item_id"]
    claim = client.work_items.claim(
        {
            "schema_version": "1",
            "tenant_ref": TEST_TENANT,
            "work_item_id": item,
            "queue_ref": None,
            "resource_class": None,
            "fairness_group": None,
            "worker_ref": "worker-" + stem,
            "now_ms": now,
            "lease_ms": 30_000,
            "max_tenant_in_flight": 4096,
        },
        idempotency_key=stem + ":claim",
    )
    assert claim["claimed"] is True
    lease = {
        "tenant": TEST_TENANT,
        "work_item_id": item,
        "worker_id": claim["lease_holder_ref"],
        "lease_epoch": claim["lease_epoch"],
        "fencing_token": claim["fencing_token"],
    }

    # A cancel against a leased item preserves the lease and reports in_flight.
    cancelled = client.work_items.cancel(
        tenant=TEST_TENANT,
        work_item_id=item,
        idempotency_key=stem + ":cancel",
        now_ms=now + 1,
    )
    assert cancelled["outcome"] == "in_flight"

    # The leased worker observes the cancel on its next renewal.
    renewed = client.work_items.renew(
        **lease, now_ms=now + 2, lease_ms=30_000, idempotency_key=stem + ":renew"
    )
    assert renewed["cancel_requested"] is True

    client.work_items.commit_result(
        **lease,
        idempotency_key=stem + ":commit",
        outcome="cancelled",
        now_ms=now + 3,
    )
    final = client.work_items.get(tenant=TEST_TENANT, work_item_id=item)
    assert final["status"] == "cancelled"
