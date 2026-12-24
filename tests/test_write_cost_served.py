"""What the engine writes for one WorkItem, and for a start on a store without news.

A tool call submits, claims, updates and commits one WorkItem. Its cost must not grow
with the items that are finished, and a start must not write what did not change. The
bytes are those given to write calls (`wchar`): `write_bytes` charges a whole large
page of the page cache for each small write and says nothing about either.
"""

from __future__ import annotations

import asyncio
import hashlib
import statistics
import time
import uuid
from pathlib import Path

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_TENANT,
    _start_engine,
    request_context,
    second_tenant_engine,
    stop_server,
    wait_for_server,
)
from test_canonical_body_served import _claim_request, _submit_request

from medulla.client import MedullaClient, SyncMedullaClient

SECRET = "test-medulla-secret"  # sanitizer:ignore
MEASURED = 50


def _written(pid: int) -> int:
    fields = dict(
        line.split(": ") for line in Path(f"/proc/{pid}/io").read_text().splitlines()
    )
    return int(fields["wchar"])


async def _run_item(client: MedullaClient) -> None:
    item = f"workitem:cost:{uuid.uuid4().hex}"
    now_ms = int(time.time() * 1000)
    await client.work_items.submit(_submit_request(item, now_ms))
    claim = await client.work_items.claim(
        _claim_request(item, now_ms + 1), idempotency_key=f"claim-{item}"
    )
    lease = {key: claim[key] for key in ("lease_epoch", "fencing_token")}
    await client.work_items.cas_metadata(
        tenant=TEST_TENANT,
        work_item_id=item,
        expected_status=["leased", "running"],
        now_ms=now_ms + 2,
        expected_lease={"worker_ref": TEST_AGENT_ID, **lease},
        expected_metadata={"a": 2},
        set_metadata={"b": 3},
        idempotency_key=f"cas-{item}",
    )
    await client.work_items.commit_result(
        tenant=TEST_TENANT,
        work_item_id=item,
        worker_id=TEST_AGENT_ID,
        idempotency_key=f"commit-{item}",
        outcome="succeeded",
        now_ms=now_ms + 3,
        result_ref="result:cost",
        **lease,
    )


async def _costs(socket_path: str, pid: int, items: int) -> list[tuple[float, float]]:
    """The bytes and the median seconds of an item, before 100 and before `items`."""
    client = await MedullaClient.connect(
        socket_path=socket_path, auth_secret=SECRET, verified_context=request_context()
    )
    costs = []
    try:
        done = 0
        for end in (100, items):
            for _ in range(end - done - MEASURED):
                await _run_item(client)
            before, times = _written(pid), []
            for _ in range(MEASURED):
                began = time.perf_counter()
                await _run_item(client)
                times.append(time.perf_counter() - began)
            costs.append(
                ((_written(pid) - before) / MEASURED, statistics.median(times))
            )
            done = end
    finally:
        await client.close()
    return costs


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R028.2.3")
@pytest.mark.parametrize(
    "items", [1_000, pytest.param(5_000, marks=pytest.mark.nightly)]
)
def test_an_item_costs_the_same_after_many(tmp_path: Path, items: int) -> None:
    with second_tenant_engine(tmp_path, TEST_TENANT) as engine:
        few, many = asyncio.run(_costs(engine.socket_path, engine.pid, items))
    print(f"after 100: {few}; after {items}: {many}")
    assert many[0] <= 1.5 * few[0], (few, many)
    assert many[1] <= 1.5 * few[1] + 0.01, (few, many)
    assert many[0] < ITEM_BYTES, many


def _digests(store: Path) -> dict[str, str]:
    return {
        str(path.relative_to(store)): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in store.rglob("*")
        if path.is_file()
    }


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R070.7")
def test_a_start_without_news_writes_next_to_nothing(tmp_path: Path) -> None:
    with second_tenant_engine(tmp_path, TEST_TENANT) as engine:
        asyncio.run(_costs(engine.socket_path, engine.pid, 200))
        client = SyncMedullaClient.connect(
            socket_path=engine.socket_path,
            auth_secret=SECRET,
            verified_context=request_context(),
        )
        try:
            for number in range(300):
                client.nodes.add(f"page:{number}", {"type": "Page", "name": "a page"})
        finally:
            client.close()
    # The first start ends what the last run left open, the second has nothing to do.
    for _ in range(2):
        before = _digests(tmp_path / "persist")
        process, socket_path, log_path = _start_engine(
            tmp_path, "solo", {"MEDULLA_TENANT": TEST_TENANT}
        )
        try:
            wait_for_server(process, socket_path, name="again", log_path=log_path)
            time.sleep(8)
            written = _written(process.pid)
        finally:
            stop_server(process, name="again", log_path=log_path)
    after = _digests(tmp_path / "persist")
    changed = sorted(
        name
        for name in before.keys() | after.keys()
        if before.get(name) != after.get(name)
    )
    print(f"written {written}, changed {changed}")
    # A database is marked as open and then as closed. Nothing else is written.
    marked = {"engine.lock"}
    databases = [name for name in after if name.endswith(".redb")]
    for name in databases:
        marked |= {name, f"{name}.clean"}
    assert set(changed) <= marked, sorted(set(changed) - marked)
    assert written < DATABASE_OPEN_BYTES * len(databases), written


# Measured: 0.8 to 1.1 MB for the four commits of an item, 10 KB for a database.
ITEM_BYTES = 2_000_000
DATABASE_OPEN_BYTES = 20_000
