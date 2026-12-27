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
import threading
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
from test_native_no_auth_served import ok, rpc, server

from medulla.client import EngineResponseError, MedullaClient, SyncMedullaClient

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


def _without_sign_in(sock, method: str, params: dict) -> dict:
    return rpc(sock, method, params, key=uuid.uuid4().hex)


def _submit_without_sign_in(sock) -> dict:
    request = _submit_request(f"workitem:{uuid.uuid4().hex}", int(time.time() * 1000))
    request["context"].update(
        subject_id="anonymous",
        agent_id="anonymous",
        tenant_id="local",
        audience="medulla",
        policy_version="no-auth",
        authentication_method="none",
    )
    return _without_sign_in(sock, "SubmitWorkItem", {"request": request})


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R028.2.3")
def test_a_node_that_is_no_property_map_stops_no_work_item(tmp_path: Path) -> None:
    """A store without sign-in took any value as the properties of a node.

    A foreign one stops nothing. One under the id of a work item is named, before and
    after a restart, until the removal that the refusal names.
    """
    item = "work-item:damaged"
    stored = []
    with server(tmp_path) as sock:
        for node_id in ("foreign", item):
            node = {"node_id": node_id, "properties_msgpack": b"\x00"}
            answer = _without_sign_in(sock, "CreateNodeIfAbsent", node)
            # The writer may refuse such a value, but then by a code of its own.
            assert answer.get("error") in (None, "INVALID_ARGUMENT"), answer
            if answer.get("error") is None:
                stored.append(node_id)
            answer = _submit_without_sign_in(sock)
            if item not in stored:
                ok(answer)
                claim = _claim_request(None, int(time.time() * 1000))
                claim.update(tenant_ref="local", worker_ref="anonymous")
                ok(_without_sign_in(sock, "ClaimWorkItem", {"request": claim}))
    with server(tmp_path) as sock:
        if item in stored:
            refused = _submit_without_sign_in(sock)
            assert refused["error"] == "STORED_ROW_UNREADABLE", refused
            assert item not in refused["error_detail"], refused
            assert "RemoveNode with its id" in refused["error_detail"], refused
            ok(_without_sign_in(sock, "RemoveNode", {"node_id": item}))
        ok(_submit_without_sign_in(sock))
    print("stored:", stored)


def _limited(item: str) -> dict:
    """A submit that is the only open item its tenant may have."""
    request = _submit_request(item, int(time.time() * 1000))
    request["max_tenant_in_flight"] = 1
    return request


def _wait_until_requests_count(client: SyncMedullaClient) -> None:
    """After a kill a start refuses by name until no old request can come again."""
    deadline = time.monotonic() + 60
    while True:
        try:
            client.health()
            return
        except EngineResponseError as refusal:
            if "AUTH_REPLAY_WINDOW_UNSEALED" not in str(refusal):
                raise
            assert time.monotonic() < deadline, refusal
            time.sleep(0.2)


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R028.2.3")
def test_a_kill_while_the_open_items_are_first_read_leaves_nothing_half(
    tmp_path: Path,
) -> None:
    """The first submit of a graph reads every row once. Kill the engine in it."""
    config = {"MEDULLA_TENANT": TEST_TENANT}
    with second_tenant_engine(tmp_path, TEST_TENANT) as engine:
        client = SyncMedullaClient.connect(
            socket_path=engine.socket_path,
            auth_secret=SECRET,
            verified_context=request_context(),
        )
        for start in range(0, 60_000, 500):
            client.lifecycle.batch_update(
                [
                    {
                        "op": "add_node",
                        "id": f"page:{number}",
                        "properties": {"node_type": "Page"},
                    }
                    for number in range(start, start + 500)
                ]
            )
    interrupted, delays = 0, [0.02, 0.05, 0.1, 0.2, 0.4]
    for attempt in range(len(delays) + 1):
        process, socket_path, log_path = _start_engine(tmp_path, "solo", config)
        try:
            wait_for_server(process, socket_path, name="solo", log_path=log_path)
            client = SyncMedullaClient.connect(
                socket_path=socket_path,
                auth_secret=SECRET,
                verified_context=request_context(),
            )
            _wait_until_requests_count(client)
            if attempt < len(delays):
                killer = threading.Timer(delays[attempt], process.kill)
                killer.start()
                try:
                    client.work_items.submit(_limited("workitem:first"))
                    committed = True
                except Exception:  # the connection ends with the process
                    interrupted, committed = interrupted + 1, False
                killer.join()
                process.wait()
                if not committed:
                    continue
                break
            client.work_items.submit(_limited("workitem:first"))
        finally:
            stop_server(process, name="solo", log_path=log_path)
    assert interrupted, "no kill met the first read"

    # Whatever the kills left, the one open item counts once: it fills the bound of one.
    process, socket_path, log_path = _start_engine(tmp_path, "solo", config)
    try:
        wait_for_server(process, socket_path, name="solo", log_path=log_path)
        client = SyncMedullaClient.connect(
            socket_path=socket_path,
            auth_secret=SECRET,
            verified_context=request_context(),
        )
        full = r"WORK_QUEUE_FULL: tenant has 1 in-flight WorkItems \(limit 1\)"
        with pytest.raises(EngineResponseError, match=full):
            client.work_items.submit(_limited("workitem:second"))
    finally:
        stop_server(process, name="solo", log_path=log_path)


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
