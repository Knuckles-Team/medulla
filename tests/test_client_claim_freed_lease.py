"""MEDULLA-CONTRACT-R103: a claim that only freed a lapsed lease is an answer."""

import time
import uuid

import pytest
from conftest import TEST_TENANT
from test_child_input_served import _run

pytestmark = [pytest.mark.no_engine]


@pytest.fixture
def queue_client(request):
    from decide import test_run_work_item_served as served

    yield from served.authenticated_plan_session(request.getfixturevalue("tmp_path"))


def _claim(client, work_item_id: str, now_ms: int) -> dict:
    return client.work_items.claim(
        {
            "schema_version": "1",
            "tenant_ref": TEST_TENANT,
            "work_item_id": work_item_id,
            "queue_ref": None,
            "resource_class": None,
            "fairness_group": None,
            "worker_ref": "worker-1",
            "now_ms": now_ms,
            "lease_ms": 1_000,
            "max_tenant_in_flight": 64,
        }
    )


@pytest.mark.spec("MEDULLA-CONTRACT-R103")
def test_a_freed_item_is_returned_without_an_error(queue_client):
    request = _run("freed-" + uuid.uuid4().hex[:10])
    request["max_attempts"] = 1
    work_item_id = queue_client.work_items.submit(request)["work_item_id"]
    now = int(time.time() * 1000)
    assert _claim(queue_client, work_item_id, now)["claimed"] is True

    # The lease has lapsed and the only attempt is spent: the claim frees the item.
    answer = _claim(queue_client, work_item_id, now + 60_000)

    assert answer["claimed"] is False
    assert answer["changed_work_item_ids"] == [work_item_id]
    assert answer["lease_holder_ref"] is None
