"""A backup holds what a person had, and a restored engine starts nothing by itself.

MEDULLA-DURABLE-KERNEL-R862.17 to R862.24. The source engine holds a file, an object
of the S3 service, a series, a statechart, a schedule, a waiting event and two jobs. Its
bundle is restored into a new data directory, and an engine on it reads everything back
except the jobs, which the answers name. That engine is held: it fires, delivers and
hands out nothing until an administrator releases it.
"""

from __future__ import annotations

import asyncio
import datetime
import hashlib
import hmac
import http.client
import json
import subprocess
import time
import uuid
from dataclasses import dataclass, field
from pathlib import Path

import pytest
from conftest import server_timeout
from test_store_copy_restore import (
    BACKUP_ROOT_ENV,
    BUNDLE,
    _all_services,
    _binary,
    _private_dir,
    _run,
    _store_on,
    _write_graphs,
    writer_env,
)
from test_upgrade_store_listing import AGENT, AUTH_SECRET, _context, _env, _Store

from medulla import decision_client as dc
from medulla.client import EngineResponseError, MedullaClient

pytestmark = [
    pytest.mark.no_engine,  # Each case owns its engines on its own stores.
]

GRAPH = "copy-restore-a"
TOPIC = "memory.claim.changed"
CONSUMER = "restore-hooks"
FILE = bytes(range(256)) * 20_000  # Five megabytes, so the file has several chunks.
POINTS = [(at * 1_000_000_000, [float(at)]) for at in range(1, 50)]
CHART = {
    "name": "restore-chart",
    "states": [{"id": "open"}, {"id": "closed"}],
    "alphabet": ["close"],
    "transitions": [{"from": "open", "event": "close", "to": "closed"}],
    "initial": "open",
}
EVERY_MS = 1_000


OBJECT = "/restore-bucket/letter.txt"


def _s3(services: dict[str, str], method: str, path: str, body: bytes = b"") -> bytes:
    """One signed request to the S3 service."""

    def sign(key: bytes, text: str) -> bytes:
        return hmac.new(key, text.encode(), hashlib.sha256).digest()

    host = services["MEDULLA_S3_ADDR"]
    now = datetime.datetime.now(datetime.UTC).strftime("%Y%m%dT%H%M%SZ")
    digest = hashlib.sha256(body).hexdigest()
    headers = {"host": host, "x-amz-content-sha256": digest, "x-amz-date": now}
    names = ";".join(headers)
    lines = "\n".join(f"{name}:{value}" for name, value in headers.items())
    request = f"{method}\n{path}\n\n{lines}\n\n{names}\n{digest}"
    scope = f"{now[:8]}/us-east-1/s3/aws4_request"
    hashed = hashlib.sha256(request.encode()).hexdigest()
    key = f"AWS4{services['MEDULLA_S3_SECRET_KEY']}".encode()
    for part in scope.split("/"):
        key = sign(key, part)
    signature = sign(key, f"AWS4-HMAC-SHA256\n{now}\n{scope}\n{hashed}").hex()
    credential = f"{services['MEDULLA_S3_ACCESS_KEY']}/{scope}"
    headers["authorization"] = (
        f"AWS4-HMAC-SHA256 Credential={credential}, SignedHeaders={names}, "
        f"Signature={signature}"
    )
    connection = http.client.HTTPConnection(host, timeout=server_timeout())
    try:
        connection.request(method, path, body=body, headers=headers)
        answer = connection.getresponse()
        content = answer.read()
        assert answer.status < 300, (method, path, answer.status, content)
        return content
    finally:
        connection.close()


@dataclass
class _Had:
    """What the source engine answered before its backup."""

    file: str = ""
    chart: str = ""
    jobs: list[str] = field(default_factory=list)
    receipt: dict = field(default_factory=dict)
    services: dict[str, str] = field(default_factory=_all_services)


async def _connect(
    socket_path: str, graph: str = GRAPH, **context: list[str]
) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=socket_path,
        auth_secret=AUTH_SECRET,
        graph_name=graph,
        verified_context=_context(**context),
    )


async def _pull(client: MedullaClient, consumer: str = CONSUMER) -> list[dict]:
    pulled = await client._send(
        "MutationOutbox",
        {
            "op": {
                "op": "pull",
                "target": {"target": "graph", "graph": GRAPH},
                "consumer": consumer,
                "topics": [TOPIC],
                "limit": 10,
            }
        },
        GRAPH,
    )
    return list(dict(pulled)["leases"])


async def _change_a_claim(client: MedullaClient) -> None:
    """One claim that becomes supported, which writes one event to the outbox."""

    claims = dc.DecisionClient(client=client, graph=GRAPH)
    ada = dc.participant_wire(
        participant_id="ada",
        workspace="restore-workspace",
        kind="person",
        display_name="Ada",
        represents="urn:person:ada",
        acts_as=[AGENT],
    )
    await claims.participant(dc.put_participant_op(ada))
    claim = f"claim-{uuid.uuid4().hex[:8]}"
    await claims.claims(
        dc.claim_propose_op(claim, subject="ada", observer="system", statement="tea")
    )
    channels = ("outcome", "optimization", "health", "process", "mined")
    for index, channel in enumerate(channels):
        await claims.claims(
            dc.claim_evidence_op(
                f"{claim}:e{index}",
                claim,
                channel,
                supports=True,
                weight_ppm=1_000_000,
                source_digest=f"sha256:{index:064x}",
            )
        )
    await claims.claims(dc.claim_advance_op(claim, "supported"))


async def _fill(client: MedullaClient, had: _Had) -> None:
    had.file = await client.blob.store(FILE)
    await client.blob.incref(had.file)
    for path, body in (("/restore-bucket", b""), (OBJECT, b"to a friend")):
        await asyncio.to_thread(_s3, had.services, "PUT", path, body)
    await client.timeseries.append("restore-series", POINTS)
    chart = await client.statechart.define(CHART)
    instance = await client.statechart.instantiate(chart)
    had.chart = instance["instance_id"]
    await client.statechart.send_event(had.chart, "close")
    mine = {
        "MineAssociate": {
            "transactions": [["a", "b"], ["a", "c"], ["a", "b", "c"]],
            "min_support": 0.2,
            "min_confidence": 0.1,
            "algorithm": "apriori",
        }
    }
    done = await client.jobs.submit(GRAPH, mine)
    deadline = time.monotonic() + server_timeout()
    while "Succeeded" not in str((await client.jobs.status(done["job_id"]))["state"]):
        assert time.monotonic() < deadline, "the job did not finish"
        await asyncio.sleep(0.2)
    # No worker has this capability, so the job stays in the queue.
    queued = await client.jobs.submit(
        GRAPH, mine, required_capabilities=["restore-nobody"]
    )
    had.jobs = [done["job_id"], queued["job_id"]]
    assert await _pull(client) == []
    await _change_a_claim(client)
    deadline = time.monotonic() + server_timeout()
    await client.jobs.schedule_create(
        GRAPH,
        "restore-schedule",
        {"interval": {"every_ms": EVERY_MS, "start_ms": int(time.time() * 1000)}},
        "association.refresh",
    )
    while not await _ticks(client):
        assert time.monotonic() < deadline, "the schedule fires"
        await asyncio.sleep(0.2)


async def _ticks(client: MedullaClient) -> dict[str, str]:
    ticks = {}
    for row in await client.nodes.list():
        if row[0].startswith("schedule-tick:"):
            tick = await client.nodes.properties(row[0])
            assert tick is not None, row
            ticks[row[0]] = f"{tick['outcome']}:{tick['reason']}"
    return ticks


def _source(root: Path, had: _Had) -> tuple[str, _Store, Path]:
    """An engine with one of everything, and its bundle."""

    binary = _binary()
    backups = _private_dir(root / "backups")
    (root / "source").mkdir()
    store = _Store(root / "source")

    async def fill() -> None:
        await _write_graphs(store.socket)
        client = await _connect(store.socket)
        try:
            await _fill(client, had)
            had.receipt = await client.admin.backup(BUNDLE)
        finally:
            await client.close()

    store.run(binary, fill, **{BACKUP_ROOT_ENV: str(backups)}, **had.services)
    return binary, store, backups / BUNDLE


def _restore_command(binary: str, bundle: Path, into: Path) -> list[str]:
    shards = json.loads((bundle / "MANIFEST.json").read_text())["shard_count"]
    return [
        binary,
        "restore",
        "--bundle",
        str(bundle),
        "--persist-dir",
        str(into),
        "--shards",
        str(shards),
    ]


def _engine_record(data_dir: Path) -> dict:
    return json.loads((data_dir / "ENGINE_STATE.json").read_text())


def _refused(binary: str, *argv: str, state: Path | None = None):
    """What `binary` answers when it refuses to run on a data directory."""

    def on(data_dir: Path) -> str:
        done = subprocess.run(
            [binary, *argv, "--persist-dir", str(data_dir)],
            capture_output=True,
            text=True,
            timeout=server_timeout(),
            env=_env(state) if state else writer_env(),
        )
        assert done.returncode != 0, done.stdout + done.stderr
        return done.stdout + done.stderr

    return on


def _restored(root: Path, binary: str, bundle: Path, state: Path) -> tuple[_Store, str]:
    into = root / "restored-data"
    into.mkdir()
    done = _run(*_restore_command(binary, bundle, into), env=writer_env())
    return _store_on(root / "restored", into, state), done.stdout


@pytest.mark.spec(
    "MEDULLA-DURABLE-KERNEL-R862.17",
    "MEDULLA-DURABLE-KERNEL-R862.18",
    "MEDULLA-DURABLE-KERNEL-R862.20",
    "MEDULLA-DURABLE-KERNEL-R862.21",
    "MEDULLA-DURABLE-KERNEL-R862.23",
    "MEDULLA-DURABLE-KERNEL-R862.24",
)
# spec: MEDULLA-DURABLE-KERNEL-R862.24
def test_everything_comes_back_and_nothing_starts_before_the_release(tmp_path):
    had = _Had()
    binary, source, bundle = _source(tmp_path, had)
    stores = had.receipt["stores"]
    for name in (
        "blob.redb",
        "s3-index/kv.redb",
        "series.redb",
        "statecharts.redb",
    ):
        assert stores[name]["state"] == "contained", (name, stores)
    assert stores["jobs.redb"]["state"] == "missing", stores
    # Only a build with the observability service has this store.
    observed = stores.get("obs/series.redb", {"state": "missing"})
    assert observed["state"] == "missing", stores
    assert any("jobs" in notice for notice in had.receipt["notices"]), had.receipt
    assert had.receipt["dangling_references"] == 0

    restored, said = _restored(tmp_path, binary, bundle, source.state)
    assert "restore NOTICE:" in said and "jobs" in said, said
    assert "Rights and approvals are those of" in said, said
    ticks: dict[str, str] = {}

    async def reads_and_waits() -> None:
        client = await _connect(restored.socket)
        try:
            assert await client.blob.fetch(had.file) == FILE
            letter = await asyncio.to_thread(_s3, had.services, "GET", OBJECT)
            assert letter == b"to a friend"
            series = await client.timeseries.range("restore-series", 0, 10**12)
            assert [(at, list(values)) for at, values in series] == POINTS
            chart = await client.statechart.get_state(had.chart)
            assert "closed" in json.dumps(chart["configuration"]), chart
            for job in had.jobs:
                with pytest.raises(EngineResponseError, match="restored from a backup"):
                    await client.jobs.status(job)

            held = (await client.health())["readiness"]["warmups"]
            entry = next(row for row in held if row["name"] == "engine_hold")
            assert entry["state"] == "held" and "ReleaseHold" in entry["reason"], entry
            with pytest.raises(EngineResponseError, match="ENGINE_HELD"):
                await _pull(client)
            ticks.update(await _ticks(client))
            await asyncio.sleep(3 * EVERY_MS / 1000)
            assert await _ticks(client) == ticks, "a held engine fires no schedule"
            # People go on working, and what they do waits in the outbox.
            await _change_a_claim(client)
        finally:
            await client.close()

    # A restart does not lift the hold.
    restored.run(binary, reads_and_waits, **had.services)

    async def releases() -> None:
        client = await _connect(restored.socket)
        common = await _connect(restored.socket, "__commons__")
        weak = await _connect(restored.socket, scopes=["kg:read"], roles=[])
        try:
            waits = await client.admin.release_hold()
            assert waits["held"] and not waits["released"], waits
            assert "restored from a backup" in waits["reason"], waits
            made = json.loads((bundle / "MANIFEST.json").read_text())["timestamp"]
            assert waits["rights_from_ms"] == made * 1000, waits
            assert waits["schedules_due"] == 1, waits
            (target,) = [row for row in waits["outbox"] if CONSUMER in row["consumer"]]
            assert target["rows"] == 2 and target["graph"] == GRAPH, target
            with pytest.raises(EngineResponseError, match="ENGINE_HELD"):
                await _pull(client)
            with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
                await weak.admin.release_hold(execute=True)

            # The event from before the backup is left out, the later one is delivered.
            released = await client.admin.release_hold(
                execute=True, drop_before_ms=waits["since_ms"]
            )
            assert released["released"] and not released["held"], released
            with pytest.raises(EngineResponseError, match="TRANSITION_REFUSED"):
                await client.admin.release_hold(execute=True)
            assert len(await _pull(client)) == 1
            deadline = time.monotonic() + server_timeout()
            # The schedule fires again; the windows in between are recorded as missed.
            new: dict[str, str] = {}
            while "fired:" not in new.values():
                assert time.monotonic() < deadline, (ticks, new)
                await asyncio.sleep(0.5)
                now = await _ticks(client)
                new = {tick: now[tick] for tick in now if tick not in ticks}
            passed = [tick for tick in new if int(tick.rsplit(":", 1)[1]) < started]
            assert passed and {new[tick] for tick in passed} == {"skipped:missed"}, new
            listed = await common.admin.audit_list(op="ReleaseHold", chain="read")
            # What is about to happen, and its outcome.
            assert len(listed["records"]) == 2, listed
        finally:
            await client.close()
            await common.close()
            await weak.close()

    started = int(time.time() * 1000)
    log = restored.run(binary, releases)
    assert "HELD" in log

    async def stays_released() -> None:
        client = await _connect(restored.socket)
        try:
            assert not (await client.admin.release_hold())["held"]
            # The schedule goes on after a restart, before anybody asks for a job.
            before = await _ticks(client)
            deadline = time.monotonic() + server_timeout()
            while await _ticks(client) == before:
                assert time.monotonic() < deadline, before
                await asyncio.sleep(0.5)
        finally:
            await client.close()

    restored.run(binary, stays_released)


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R862.18", "MEDULLA-DURABLE-KERNEL-R862.20")
def test_a_bundle_of_the_older_form_opens_and_says_what_it_lacks(tmp_path):
    """The older form has no states and left out the files, series and charts."""

    had = _Had()
    binary, source, bundle = _source(tmp_path, had)
    manifest = json.loads((bundle / "MANIFEST.json").read_text())
    lacks = ["blob.redb", "series.redb", "statecharts.redb"]
    for name in lacks:
        (bundle / name).unlink()
        del manifest["bundled_stores"][name]
        del manifest["file_digests"][name]
        manifest["excluded_stores"][name] = "not captured"
    del manifest["stores"], manifest["state"]
    manifest["format_version"] = 5
    (bundle / "MANIFEST.json").write_text(json.dumps(manifest))

    into = tmp_path / "restored-data"
    into.mkdir()
    command = _restore_command(binary, bundle, into)
    done = _run(*command, env=writer_env())
    for name in lacks:
        assert name in done.stdout, done.stdout
    record = _engine_record(into)
    assert record["state"] == "held" and record["reason"], record


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R862.19")
def test_a_reference_to_a_file_the_bundle_lacks_refuses_the_restore(tmp_path):
    binary = _binary()
    backups = _private_dir(tmp_path / "backups")
    (tmp_path / "source").mkdir()
    store = _Store(tmp_path / "source")

    async def links_an_absent_file() -> None:
        await _write_graphs(store.socket)
        client = await _connect(store.socket)
        try:
            await client.nodes.add("absent", {"__blob__": "sha256:" + "0" * 64})
            taken = await client.admin.backup(BUNDLE)
            assert taken["dangling_references"] == 1, taken
        finally:
            await client.close()

    store.run(binary, links_an_absent_file, **{BACKUP_ROOT_ENV: str(backups)})
    into = tmp_path / "restored-data"
    into.mkdir()
    command = _restore_command(binary, backups / BUNDLE, into)
    refused = subprocess.run(
        command,
        env=writer_env(),
        capture_output=True,
        text=True,
        timeout=server_timeout(),
    )
    assert refused.returncode != 0
    assert "1 references name files" in refused.stdout + refused.stderr
    assert not list(into.rglob("*.redb"))
    allowed = _run(*command, "--allow-dangling", env=writer_env())
    assert "1 references name files" in allowed.stdout, allowed.stdout


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R862.17", "MEDULLA-DURABLE-KERNEL-R862.20")
def test_a_killed_export_leaves_no_bundle_and_a_killed_restore_no_engine(tmp_path):
    had = _Had()
    binary, source, bundle = _source(tmp_path, had)
    backups = bundle.parent
    names = {path.name for path in backups.iterdir()}

    async def killed_in_the_copy() -> None:
        client = await _connect(source.socket)
        # Enough content that the copy is still running when the engine is killed.
        for part in range(8):
            await client.blob.store(FILE * 4 + bytes([part]))
        export = asyncio.ensure_future(client.admin.backup("killed"))
        deadline = time.monotonic() + server_timeout()
        while not any(backups.glob(".backup-stage-*/*.redb")):
            assert time.monotonic() < deadline and not export.done(), "no copy began"
            await asyncio.sleep(0.001)
        export.cancel()

    source.run(binary, killed_in_the_copy, hard=True, **{BACKUP_ROOT_ENV: str(backups)})
    assert not (backups / "killed").exists()
    (staged,) = [path for path in backups.iterdir() if path.name not in names]
    state = json.loads((staged / "MANIFEST.json").read_text())["state"]
    assert state == "collecting"
    begun = tmp_path / "from-an-unfinished-bundle"
    begun.mkdir()
    refused = _refused(binary, "restore", "--bundle", str(staged), "--shards", "1")(
        begun
    )
    assert "BUNDLE_INCOMPLETE" in refused and "collecting" in refused, refused
    assert not list(begun.iterdir())

    async def backs_up_again() -> None:
        client = await _connect(source.socket)
        try:
            # After a hard kill the engine names the first second it takes a request of.
            while True:
                try:
                    again = await client.admin.backup("killed")
                    break
                except EngineResponseError as refusal:
                    assert refusal.code == "AUTH_REPLAY_WINDOW_UNSEALED", refusal
                    first = int(str(refusal.detail).rsplit(" ", 1)[-1])
                    await asyncio.sleep(max(0.0, first - time.time()))
            assert again["stores"]["blob.redb"]["state"] == "contained", again
        finally:
            await client.close()

    source.run(binary, backs_up_again, **{BACKUP_ROOT_ENV: str(backups)})

    into = tmp_path / "restored-data"
    into.mkdir()
    command = _restore_command(binary, backups / "killed", into)
    restore = subprocess.Popen(
        command, env=writer_env(), stdout=subprocess.PIPE, stderr=subprocess.STDOUT
    )
    while restore.poll() is None and not any(into.glob("*.redb")):
        time.sleep(0.001)
    restore.kill()
    restore.communicate()
    # The record holds from the start on: the lost marker of a killed run ends no hold.
    assert "did not finish" in _engine_record(into)["reason"], "the restore was running"
    socket = str(tmp_path / "cut.sock")
    refused = _refused(binary, "--socket-path", socket, state=source.state)(into)
    assert "RESTORE_INCOMPLETE" in refused, refused
    _run(*command, env=writer_env())
    record = _engine_record(into)
    assert record["state"] == "held" and "did not finish" not in record["reason"]


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R862.22")
def test_a_moved_store_works_at_once_and_a_copied_one_is_held(tmp_path):
    binary = _binary()
    (tmp_path / "source").mkdir()
    source = _Store(tmp_path / "source")
    source.run(binary, lambda: _write_graphs(source.socket))
    rebind = [binary, "store-upgrade", "rebind", "--confirm"]
    held: dict[str, bool] = {}

    def serve(name: str, *options: str) -> None:
        copy = tmp_path / f"{name}-data"
        _run("cp", "-a", str(source.persist), str(copy))
        _run(*rebind, str(copy), "--copied-from", str(source.persist), *options)
        store = _store_on(tmp_path / name, copy, source.state)

        async def ask() -> None:
            client = await _connect(store.socket)
            try:
                held[name] = (await client.admin.release_hold())["held"]
            finally:
                await client.close()

        store.run(binary, ask)

    serve("copy")
    serve("moved", "--retire-source")
    # The source is retired for the moved engine alone: one more move from it is a copy.
    serve("second", "--retire-source")
    assert held == {"copy": True, "moved": False, "second": True}
    start = _refused(binary, "--socket-path", source.socket, state=source.state)
    assert "STORE_RETIRED" in start(source.persist)

    # A copy without its record, and a held store that lost it, are held.
    for name in ("copy", "moved"):
        (tmp_path / f"{name}-data" / "ENGINE_STATE.json").unlink()
        store = _store_on(
            tmp_path / f"{name}-again", tmp_path / f"{name}-data", source.state
        )

        async def is_held(name: str = name, store: _Store = store) -> None:
            client = await _connect(store.socket)
            try:
                waits = await client.admin.release_hold()
                assert waits["held"] and "ENGINE_STATE.json" in waits["reason"], waits
                # Nobody knows what an earlier release left out.
                assert waits["drop_before_required"], (name, waits)
                with pytest.raises(EngineResponseError, match="DROP_BEFORE_REQUIRED"):
                    await client.admin.release_hold(execute=True)
                await client.admin.release_hold(execute=True, drop_before_ms=0)
                assert not (await client.admin.release_hold())["held"]
            finally:
                await client.close()

        store.run(binary, is_held)
