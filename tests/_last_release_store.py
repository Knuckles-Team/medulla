"""One stage of the store comparison with the last release.

Usage: _last_release_store.py <write|read|change> <server binary> <root> <answers file>

`write` fills a fresh store under `root` with every kind of stored record, `read` asks
for each of them, and `change` changes each kind once. The client is the `medulla`
package on the import path, so the test runs a stage with the client that belongs to the
server. The answers file maps the name of each request to `{"ok": answer}` or
`{"error": text}`.
"""

from __future__ import annotations

import asyncio
import base64
import hashlib
import json
import os
import socket
import sys
import time
from pathlib import Path
from typing import Any

import _last_release_records as records
import conftest as suite
import msgpack
from _decision_resident_fixture import job_requests, publication, publish
from _pgwire_client import run_sql

from medulla import decision_client as dc
from medulla import decision_stat as ds
from medulla.client import MedullaClient, SyncMedullaClient
from medulla.decision import policy_digest

SECRET = "test-last-release-secret"  # sanitizer:ignore — test-only value
TENANT, AGENT = suite.TEST_TENANT, suite.TEST_AGENT_ID
DAY_MS = 86_400_000
QUESTION = "route.paths"
OPTIONS, Q32 = ("option-a", "option-b", "option-c"), 1 << 32
PROPOSER, APPROVER, WORKER = "agent:proposer", "agent:approver", "agent:worker"
# `*` does not include the scopes of governed changes.
SCOPES = {
    PROPOSER: ["*", "governance:propose", "governance:read"],
    APPROVER: ["*", "governance:read", "governance:approve-schema-repair"],
    records.MEMBER: records.PEOPLE_SCOPES,
    records.SECOND: records.PEOPLE_SCOPES,
}
FINANCE = {
    "accountId": '"acct-1"',
    "accountKind": '"taxable"',
    "baseCurrency": '"USD"',
    "recordEffectiveAt": '"2026-10-01T00:00:00Z"^^xsd:dateTime',
    "recordKnownAt": '"2026-10-02T00:00:00Z"^^xsd:dateTime',
    "recordSchemaVersion": '"finance-v1"',
    "recordSource": '"broker-export"',
    "recordTenant": f'"{TENANT}"',
}


def _sha(text: str) -> str:
    return hashlib.sha256(text.encode()).hexdigest()


def _plain(value: Any) -> Any:
    if isinstance(value, dict):
        return {str(key): _plain(item) for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [_plain(item) for item in value]
    return value.hex() if isinstance(value, bytes) else value


class Stage:
    """The requests of one stage against one server."""

    def __init__(self, sock: str, sql_port: int, state: dict[str, Any], strict: bool):
        self.sock, self.sql_port = sock, sql_port
        self.state = state
        self.strict = strict
        self.now: int = state["now"]
        self.answers: dict[str, Any] = {}
        self.clients: dict[str, MedullaClient] = {}

    async def client(self, who: str) -> MedullaClient:
        if who not in self.clients:
            self.clients[who] = await MedullaClient.connect(
                socket_path=self.sock,
                auth_secret=SECRET,
                verified_context=suite.request_context(
                    agent_id=who, scopes=SCOPES.get(who)
                ),
            )
        return self.clients[who]

    async def ask(
        self,
        name: str,
        method: str,
        params: dict[str, Any],
        *,
        who: str = AGENT,
        graph: str = "__commons__",
        refused: bool = False,
    ) -> Any:
        """Send one request and keep its answer under `name`."""

        client = await self.client(who)
        params = {key: item for key, item in params.items() if item is not None}
        try:
            answer = await client._send(method, params, graph)
        except Exception as error:
            if self.strict and not refused:
                raise RuntimeError(f"{name}: {method}: {error}") from error
            self.answers[name] = {"error": str(error)}
            return None
        self.answers[name] = {"ok": _plain(answer)}
        return answer

    def work(self, item: str, who: str) -> dict[str, Any]:
        return _work(self, item, who)

    async def admitted(self, doc: str, revision: int, *texts: str) -> list[str]:
        return await asyncio.to_thread(_admitted, self.sock, doc, revision, *texts)

    async def sql(self, name: str, statement: str) -> None:
        rows = await asyncio.to_thread(run_sql, self.sql_port, SECRET, AGENT, statement)
        self.answers[name] = {"ok": rows}

    async def close(self) -> None:
        for client in self.clients.values():
            await client.close()


async def _govern(stage: Stage, name: str, who: str, **op: Any) -> None:
    refused = op.pop("refused", False)
    await stage.ask(name, "GovernedChange", {"op": op}, who=who, refused=refused)


def _proposal(change: str) -> dict[str, Any]:
    return {
        "change_id": change,
        "kind": "governed.schema-repair",
        "target": f"approved:{change}",
        "digest": _sha(change),
        "justification": "store comparison",
        "proposal_ttl_ms": 6 * 3_600_000,
        "window_ms": 6 * 3_600_000,
    }


def _approval(change: str) -> dict[str, Any]:
    return {"change_id": change, "digest": _sha(change)}


async def write_governed(stage: Stage) -> None:
    for change in ("change-open", "change-approved", "change-revoked"):
        await _govern(
            stage,
            f"propose {change}",
            PROPOSER,
            op="propose",
            request=_proposal(change),
        )
    await _govern(
        stage, "approve", APPROVER, op="approve", request=_approval("change-approved")
    )
    await _govern(stage, "revoke", PROPOSER, op="revoke", change_id="change-revoked")


async def read_governed(stage: Stage) -> None:
    for change in ("change-open", "change-approved", "change-revoked", "change-next"):
        await _govern(stage, f"read {change}", PROPOSER, op="get", change_id=change)
    await _govern(stage, "read changes", PROPOSER, op="list")


async def change_governed(stage: Stage) -> None:
    await _govern(
        stage,
        "approve open",
        APPROVER,
        op="approve",
        request=_approval("change-open"),
        refused=True,
    )
    await _govern(stage, "revoke open", PROPOSER, op="revoke", change_id="change-open")
    await _govern(
        stage, "propose next", PROPOSER, op="propose", request=_proposal("change-next")
    )


async def _sync(stage: Stage, name: str, doc: str, **action: Any) -> None:
    request = {"request_id": name, "doc_id": doc, "action": action}
    await stage.ask(name, "SyncMemorySnapshot", {"request": request})


def _submit(text: str, revision: int | None) -> dict[str, Any]:
    return {
        "action": "submit",
        "content": text,
        "content_digest": _sha(text),
        "expected_revision": revision,
    }


async def write_memory(stage: Stage) -> None:
    await _sync(stage, "memory first", "notes", **_submit("one", None))
    await _sync(stage, "memory second", "notes", **_submit("two", 1))
    await _sync(stage, "memory conflict", "notes", **_submit("other two", 1))
    await _sync(
        stage,
        "memory acknowledge",
        "notes",
        action="acknowledge",
        revision=2,
        content_digest=_sha("two"),
        observation_generation=7,
    )


async def read_memory(stage: Stage) -> None:
    for revision in (None, 1, 2, 3):
        params: dict[str, Any] = {"doc_id": "notes"}
        if revision:
            params["revision"] = revision
        await stage.ask(f"read memory {revision}", "ReadMemorySnapshot", params)
    await stage.ask("read memories", "ListMemorySnapshots", {"prefix": "", "limit": 50})


def _admitted(
    sock: str, doc: str, revision: int, active: str, candidate: str
) -> list[str]:
    """The receipts that admit `candidate` over `active`, stored at `revision`."""

    # Only this build has these helpers; the last release does not run this stage.
    import _memory_receipts as receipts

    before = {"revision": revision, "digest": _sha(active)}
    after = {"revision": revision + 1, "digest": _sha(candidate)}
    with _sync_client(sock, suite.request_context()) as client:
        policy, digest = receipts.pin_policy(client)
        rewrite = receipts.proposal(policy, digest, f"rewrite {doc}", 20)
        rewrite |= {"record_id": doc, "active": before, "candidate": after}
        judged = receipts.submit(client, dc.memory_rewrite_op(rewrite))
        compared = receipts.benchmark(
            policy,
            f"benchmark {doc}",
            True,
            record_id=doc,
            baseline=before,
            candidate=after,
        )
        measured = receipts.submit(client, dc.memory_benchmark_op(compared))
    return [
        judged["state"]["output"]["evaluation"]["receipt_digest"],
        measured["state"]["output"]["receipt"]["receipt_digest"],
    ]


async def change_memory(stage: Stage) -> None:
    receipts = await stage.admitted("notes", 2, "two", "three")
    request = {
        "request_id": "memory third",
        "doc_id": "notes",
        "action": _submit("three", 2),
        "admit_receipt_digests": receipts,
    }
    await stage.ask("memory third", "SyncMemorySnapshot", {"request": request})


WORK = ("queued", "claimed", "deferred", "cancelled", "done")


def _work(stage: Stage, item: str, who: str = AGENT) -> dict[str, Any]:
    context = {
        "schema_version": "2",
        "request_id": f"request-{item}",
        "subject_id": who,
        "tenant_id": TENANT,
        "agent_id": who,
        "scopes": sorted(SCOPES.get(who, ["*"])),
        "audience": suite.TEST_AUDIENCE,
        "authentication_method": "workload_identity",
        "policy_version": suite.TEST_POLICY_VERSION,
        "graph": "__commons__",
        "placement_epoch": 0,
        "trace_id": f"trace-{item}",
        "issued_at_ms": stage.now,
        "expires_at_ms": stage.now + 3_600_000,
    }
    return {
        "request": {
            "schema_version": "1",
            "context": context,
            "conversation": None,
            "run_id": None,
            "child_input": None,
            "work_item_id": item,
            "idempotency_key": f"submit-{item}",
            "command_digest": "a" * 64,
            "kind": "store-comparison",
            "priority": 0,
            "depends_on": [],
            "input_ref": f"input:{item}",
            "policy_digest": "b" * 64,
            "catalog_digest": "c" * 64,
            "model_digest": "d" * 64,
            "max_attempts": 3,
            "deadline_unix": None,
            "metadata": {"note": "kept"},
            "provenance_refs": ["ref:1"],
            "max_tenant_in_flight": 64,
        }
    }


async def _claim(stage: Stage, item: str) -> None:
    request = {
        "schema_version": "1",
        "tenant_ref": TENANT,
        "work_item_id": item,
        "queue_ref": None,
        "resource_class": None,
        "fairness_group": None,
        "worker_ref": "worker-1",
        "now_ms": stage.now,
        "lease_ms": DAY_MS // 2,
        "max_tenant_in_flight": 64,
    }
    lease = await stage.ask(f"claim {item}", "ClaimWorkItem", {"request": request})
    stage.state[f"lease {item}"] = {
        "lease_epoch": lease["lease_epoch"],
        "fencing_token": lease["fencing_token"],
    }


async def _end(stage: Stage, item: str, method: str, **more: Any) -> None:
    params = {
        "tenant": TENANT,
        "work_item_id": item,
        "worker_id": "worker-1",
        "idempotency_key": f"end-{item}",
        "now_ms": stage.now + 10,
        **stage.state[f"lease {item}"],
        **more,
    }
    await stage.ask(f"end {item}", method, params)


async def write_work(stage: Stage) -> None:
    for item in WORK:
        await stage.ask(f"submit {item}", "SubmitWorkItem", _work(stage, item))
    for item in ("claimed", "deferred", "done"):
        await _claim(stage, item)
    await _end(
        stage,
        "deferred",
        "DeferWorkItem",
        next_retry_at_ms=stage.now + DAY_MS,
        reason_ref="later",
    )
    await _end(
        stage,
        "done",
        "CommitWorkItemResult",
        outcome="succeeded",
        result_ref="result:1",
    )
    cancel = {
        "tenant": TENANT,
        "work_item_id": "cancelled",
        "idempotency_key": "cancel",
        "now_ms": stage.now + 10,
        "reason_ref": "not needed",
    }
    await stage.ask("cancel", "CancelWorkItem", cancel)


async def read_work(stage: Stage) -> None:
    for item in WORK:
        params = {"tenant": TENANT, "work_item_id": item}
        await stage.ask(f"read {item}", "GetWorkItem", params)


async def change_work(stage: Stage) -> None:
    await _claim(stage, "queued")
    await _end(
        stage,
        "claimed",
        "CommitWorkItemResult",
        outcome="succeeded",
        result_ref="result:2",
    )


async def _offer(stage: Stage, version: int) -> None:
    offer = {
        "blast_radius": "local",
        "cooldown_until_ms": 0,
        "cost_uncertainty_ppm": 1000,
        "depends_on_gap_ids": [],
        "evidence_digests": ["sha256:" + "a" * 64],
        "expected_cost_microunits": 1000 + version,
        "expected_utility_micros": 5000,
        "probability_of_closure_ppm": 500_000,
        "repository_scope": [],
        "required_capabilities": [],
        "reversible": True,
    }
    request = {
        "expected_offer_version": version,
        "gap_id": "gap-1",
        "idempotency_key": f"offer-{version}",
        "tenant": TENANT,
        "offer": offer,
    }
    await stage.ask(f"offer {version}", "WorkOfferPut", {"request": request})


async def write_gaps(stage: Stage) -> None:
    request = {
        "gap_id": "gap-1",
        "tenant": TENANT,
        "concept_ids": ["c:1"],
        "domain": "proof",
        "evidence": [
            {"digest": "sha256:" + "a" * 64, "kind": "test", "reference": "ref:1"}
        ],
        "idempotency_key": "gap-1",
        "severity_ppm": 500_000,
        "signature": "sig-1",
        "source": "comparison",
        "statement": "A gap.",
        "work": {"kind": "store-comparison", "max_attempts": 2},
    }
    await stage.ask("gap", "GapUpsert", {"request": request})
    await _offer(stage, 0)


async def read_gaps(stage: Stage) -> None:
    await stage.ask("read gap", "GapGet", {"gap_id": "gap-1", "tenant": TENANT})


async def change_gaps(stage: Stage) -> None:
    await _offer(stage, 1)


OWNER = "principal:sha256:" + _sha(AGENT)
EVALUATOR = "principal:sha256:" + _sha(APPROVER)


async def write_capacity(stage: Stage) -> None:
    cell = {
        "cell_id": "cell-1",
        "resource_class": "worker",
        "capacity": 10,
        "reserved_floor": 4,
        "epoch": 1,
        "policy_digest": "sha256:1",
        "updated_at_ms": stage.now,
    }
    request = {
        "schema_version": "1",
        "cell": cell,
        "expected_epoch": None,
        "now_ms": stage.now,
    }
    await stage.ask("cell", "UpdateCapacityCell", {"request": request})
    demand: dict[str, Any] = {
        "schema_version": "1",
        "tenant_ref": TENANT,
        "work_item_id": "capacity",
        "owner_digest": OWNER,
        "idempotency_key": "acquire",
        "priority": "interactive",
        "demands": [{"cell_id": "cell-1", "resource_class": "worker", "amount": 2}],
        "lease_id": None,
        "ttl_ms": DAY_MS // 2,
        "now_ms": stage.now,
        "cost_budget_micros": None,
        "token_budget": None,
    }
    held = await stage.ask("acquire", "AcquireCapacity", {"request": demand})
    lease, named = held["leases"][0], ("lease_id", "lease_epoch", "fence_token")
    stage.state["capacity"] = {key: lease[key] for key in named}


async def read_capacity(stage: Stage) -> None:
    request = {"schema_version": "1", "tenant_ref": TENANT, "max_count": 50}
    await stage.ask("read capacity", "CapacityStatus", {"request": request})


async def change_capacity(stage: Stage) -> None:
    request = {
        "schema_version": "1",
        "tenant_ref": TENANT,
        "owner_digest": OWNER,
        "leases": [stage.state["capacity"]],
        "now_ms": stage.now,
        "ttl_ms": 60_000,
        "idempotency_key": None,
    }
    await stage.ask("release", "ReleaseCapacity", {"request": request})


async def _host(stage: Stage, revision: int, draining: bool) -> None:
    capacity = {
        "cpu_weight": 100,
        "disk_mib": 100_000,
        "memory_mib": 64_000,
        "process_slots": 64,
    }
    request = {
        "schema_version": "1",
        "tenant_ref": TENANT,
        "host_ref": "host-1",
        "target_kind": "local",
        "target_alias": None,
        "capacity": capacity,
        "observed": dict.fromkeys(capacity, 0),
        "disk_capacity_mib": 100_000,
        "disk_used_mib": 1000,
        "draining": draining,
        "quarantined": False,
        "labels": ["build"],
        "heartbeat_at_ms": stage.now,
        "heartbeat_ttl_ms": 3_600_000,
        "revision": revision,
        "now_ms": stage.now,
    }
    await stage.ask(f"host {revision}", "UpdateResourceHost", {"request": request})


def _opaque(text: str) -> str:
    encoded = base64.urlsafe_b64encode(text.encode()).decode()
    return "opaque:v1:" + ".".join(
        encoded[at : at + 3] for at in range(0, len(encoded), 3)
    )


LOCAL: dict[str, Any] = {
    "alias": None,
    "capability_labels": [],
    "contract_version": "1",
    "kind": "local",
}
NEEDS = {"cpu_weight": 1, "disk_mib": 10, "memory_mib": 10, "process_slots": 1}
DISK = {"disk_high_watermark_mib": 80_000, "disk_low_watermark_mib": 50_000}
NAMED = {
    "concurrency_key": "key",
    "disk_policy_key": "rust-v1",
    "fairness_group": "group",
    "profile_name": "profile",
    "profile_version": "1",
    "repository_id": "repository",
    "branch": "main",
}
EXCLUSIVE = {"repository_exclusive": False, "branch_exclusive": False}


def _reservable(stage: Stage) -> dict[str, Any]:
    """A work item whose metadata names the resources it may reserve."""

    digest = "e" * 64
    resources: dict[str, Any] = {
        "schema_version": "1",
        "resolved_profile_authority": "repository_manager:resource_profile_registry:v1",
        **{key: _opaque(item) for key, item in NAMED.items()},
        **NEEDS,
        **DISK,
        **EXCLUSIVE,
        "host_labels": [],
        "anti_affinity": [],
        "preferred_target": LOCAL,
        "required_target": None,
        "concurrency_limit": 1,
        "fairness_cost": 1,
        "branch_explicit": True,
        "base_ref": _opaque("main"),
        "target_kind": "local",
        "target_alias": None,
        "work_item_input_fingerprint": f"v1:{digest}",
    }
    item = _work(stage, "reserved")
    item["request"]["metadata"] = {
        "repository_work_item": {
            "contract_version": "1",
            "immutable_input_digest": digest,
            "tenant_id": _opaque(TENANT),
            "repository_id": _opaque("repository"),
            "owner_id": _opaque("worker-1"),
            "branch": _opaque("main"),
            "job_id": _opaque("job"),
            "target_kind": "local",
            "target_alias": None,
            "priority": 0,
            "queue_deadline": None,
            "resource_reservation": resources,
        }
    }
    return item


def _reservation_fingerprint(request: dict[str, Any]) -> str:
    resources = {
        **NEEDS,
        **DISK,
        "anti_affinity": [],
        "concurrency_key": request["concurrency_key"],
        "contract_version": "1",
        "fairness_group": request["fairness_group"],
        "host_labels": [],
        "preferred_target": LOCAL,
        "priority": 0,
        "queue_deadline": None,
        "required_target": None,
        "resource_class": request["profile_name"],
    }
    named = ("attempt", "branch", "fence", "owner_id", "repository_id")
    payload = {key: request[key] for key in (*named, "reservation_id", "work_item_id")}
    payload |= {
        "job_id": "job",
        "profile": request["profile_name"],
        "profile_version": 1,
        "resources": resources,
        "tenant_id": TENANT,
        "ttl_seconds": (request["expires_at_ms"] - request["reserved_at_ms"]) // 1000,
        "version": "v1",
    }
    return "v1:" + _sha(json.dumps(payload, sort_keys=True, separators=(",", ":")))


async def write_reservation(stage: Stage) -> None:
    await _host(stage, 1, draining=False)
    await stage.ask("submit reserved", "SubmitWorkItem", _reservable(stage))
    await _claim(stage, "reserved")
    lease = stage.state["lease reserved"]
    fence = str(lease["fencing_token"])
    holder = {"attempt": 1, "owner_id": "worker-1", "fence": fence}
    request = {
        "schema_version": "1",
        "tenant_ref": TENANT,
        "reservation_id": "reservation-1",
        "idempotency_key": "reservation-1",
        "work_item_id": "reserved",
        **holder,
        **lease,
        **NAMED,
        **EXCLUSIVE,
        **DISK,
        "host_ref": "host-1",
        "target_kind": "local",
        "target_alias": None,
        "expected_host_revision": 1,
        "expected_lifecycle_revision": None,
        "anti_affinity": [],
        "required_labels": [],
        "concurrency_limit": 1,
        "fairness_cost": 1,
        "requirement": NEEDS,
        "reserved_at_ms": stage.now,
        "expires_at_ms": stage.now + DAY_MS // 2,
        "now_ms": stage.now,
    }
    request["input_fingerprint"] = _reservation_fingerprint(request)
    held = await stage.ask("reserve", "ReserveWorkItemResources", {"request": request})
    if not held["record"]:
        raise RuntimeError(f"the reservation was not made: {held}")
    named = ("reservation_id", "work_item_id", "host_ref", "input_fingerprint")
    stage.state["reservation"] = {
        **{key: request[key] for key in (*named, "fairness_group")},
        **holder,
        **lease,
    }


async def read_reservation(stage: Stage) -> None:
    request = {
        "schema_version": "1",
        "tenant_ref": TENANT,
        "limit": 1,
        "cursor": None,
        "now_ms": stage.now,
        **stage.state["reservation"],
    }
    for name, method in (
        ("read reservation", "QueryWorkItemReservation"),
        ("read hosts", "ResourceReservationStatus"),
    ):
        await stage.ask(name, method, {"request": request})


async def change_reservation(stage: Stage) -> None:
    await _host(stage, 2, draining=True)


async def _append(stage: Stage, first: int) -> None:
    points = [[i * 1_000_000_000, [float(i)]] for i in range(first, first + 5)]
    params = {
        "series_id": "s1",
        "bucket_ns": 60_000_000_000,
        "n_fields": 1,
        "field_names": ["v"],
        "points_msgpack": msgpack.packb(points),
    }
    await stage.ask(f"append {first}", "TsAppend", params)


async def _finance(stage: Stage, head: int | None) -> None:
    record = {"record_id": "f1", "tenant": TENANT, "fields": FINANCE}
    params = {
        "kind": "Account",
        "schema_version": "finance-v1",
        "record": record,
        "expected_head": head,
    }
    await stage.ask(f"finance {head}", "FinanceRecordPut", params)


async def _register(stage: Stage, name: str) -> None:
    params = {
        "name": "server-1",
        "url": "mcp-ref://server-1",
        "ttl_secs": 36_000,
        "resources_json": None,
        "transport": "streamable_http",
    }
    await stage.ask(name, "RegisterServer", params)


async def write_values(stage: Stage) -> None:
    for key in ("a", "b"):
        value = {"namespace": "ns", "key": key, "value": key.encode(), "shared": None}
        await stage.ask(f"value {key}", "KvPut", value)
    cursor = await stage.ask("blob begin", "BlobBegin", {"chunk_size": 65_536})
    chunk = {"cursor": cursor, "data": b"blob bytes" * 50}
    await stage.ask("blob chunk", "BlobChunkPut", chunk)
    await stage.ask("blob commit", "BlobCommit", {"cursor": cursor})
    await _append(stage, 0)
    series = {"series_id": "s2", "source": "s1", "expr": "v0"}
    await stage.ask("define series", "TsDefineSeries", series)
    await _finance(stage, None)
    await _register(stage, "register server")


async def read_values(stage: Stage) -> None:
    for key in ("a", "b", "c"):
        params = {"namespace": "ns", "key": key, "shared": None}
        await stage.ask(f"read value {key}", "KvGet", params)
    for series in ("s1", "s2"):
        span = {"series_id": series, "from": 0, "to": 10**12}
        await stage.ask(f"read series {series}", "TsRange", span)
    await stage.ask("read series list", "TsListSeries", {})
    await stage.ask("read audit", "AuditVerify", {})
    servers = {"request": {"limit": 100}}
    await stage.ask("read servers", "ListRegisteredServers", servers)


async def change_values(stage: Stage) -> None:
    value = {"namespace": "ns", "key": "c", "value": b"c", "shared": None}
    await stage.ask("value c", "KvPut", value)
    await _append(stage, 5)
    await _finance(stage, 1)
    await _register(stage, "register server again")


async def _publish(stage: Stage, index: int) -> None:
    message = {
        "exchange": "ex",
        "routing_key": "k",
        "payload": f"message {index}".encode(),
        "priority": index,
        "ttl_ms": None,
        "delay_ms": None,
        "now_ms": stage.now,
    }
    await stage.ask(f"publish {index}", "PublishEx", message)
    entry = {"stream": "st", "payload": f"entry {index}".encode(), "now_ms": stage.now}
    await stage.ask(f"stream publish {index}", "StreamPublish", entry)


async def _consume(stage: Stage, name: str) -> None:
    params = {
        "queue": "q",
        "group": "g",
        "consumer": "c1",
        "prefetch": 10,
        "lease_ms": DAY_MS,
        "now_ms": stage.now + 5,
    }
    await stage.ask(name, "BrokerConsume", params)


async def write_messages(stage: Stage) -> None:
    await stage.ask("exchange", "DeclareExchange", {"exchange": "ex", "kind": "direct"})
    queue = {
        "queue": "q",
        "max_delivery_count": 3,
        "dl_exchange": "ex",
        "dl_routing_key": "dead",
        "max_priority": 5,
        "message_ttl_ms": DAY_MS,
        "queue_expiry_ms": None,
    }
    await stage.ask("queue", "DeclareQueue", queue)
    binding = {"exchange": "ex", "queue": "q", "routing_key": "k"}
    await stage.ask("bind", "BindQueue", binding)
    stream = {"stream": "st", "max_age_ms": DAY_MS, "max_messages": 100}
    await stage.ask("stream", "StreamDeclare", stream)
    for index in range(3):
        await _publish(stage, index)
    await _consume(stage, "consume")
    offset = {"stream": "st", "group": "g", "offset": 1}
    await stage.ask("offset", "StreamCommitOffset", offset)


async def read_messages(stage: Stage) -> None:
    group = {"stream": "st", "group": "g"}
    await stage.ask("read offset", "StreamCommittedOffset", group)
    entries = {"stream": "st", "from_offset": 0, "max": 10}
    await stage.ask("read stream", "StreamRead", entries)


async def change_messages(stage: Stage) -> None:
    await _publish(stage, 3)
    await _consume(stage, "consume again")


async def write_graph(stage: Stage) -> None:
    pack = msgpack.packb
    for index in range(3):
        body = {"type": "Item", "name": f"item {index}", "n": index}
        node = {"node_id": f"n{index}", "properties_msgpack": pack(body)}
        await stage.ask(f"node {index}", "AddNode", node)
    edge = {"type": "next", "relationship": "next"}
    params = {"source_id": "n0", "target_id": "n1", "properties_msgpack": pack(edge)}
    await stage.ask("edge", "AddEdge", params)
    vector = {"node_id": "n0", "embedding": [0.1, 0.2, 0.3]}
    await stage.ask("embedding", "AddEmbedding", vector)
    second = {"graph_name": "second", "graph_type": "Commons"}
    await stage.ask("graph", "CreateGraph", second)
    triples = {"turtle": "<urn:a> <urn:b> <urn:c> .", "ntriples": None}
    await stage.ask("triples", "AddTriples", triples, graph="second")
    trigger = {"graph": "__commons__", "label": "Item", "name": "tr", "op": "insert"}
    await stage.ask("trigger", "RegisterTrigger", trigger)
    summary = {
        "child_ids": ["n0", "n1"],
        "level": 1,
        "props_msgpack": pack({"text": "summary"}),
    }
    await stage.ask("summary", "CreateSummaryNode", summary)
    chart = {
        "name": "door",
        "states": [{"id": "open"}, {"id": "closed"}],
        "alphabet": ["CLOSE"],
        "transitions": [{"from": "open", "event": "CLOSE", "to": "closed"}],
        "initial": "open",
        "finals": ["closed"],
    }
    define = {"op": {"Define": {"def_msgpack": pack(chart)}}}
    made = await stage.ask("chart", "Statechart", define)
    start = {"op": {"Instantiate": {"def_id": made["def_id"], "context": {"a": 1}}}}
    run = await stage.ask("chart run", "Statechart", start)
    stage.state["chart"] = run["instance_id"]


async def read_graph(stage: Stage) -> None:
    items = {"label": "Item", "limit": 10}
    await stage.ask("read nodes", "GetNodesByLabel", items)
    edges = await stage.ask("read edges", "GetEdges", {})
    if edges is not None:
        # The answer has no order.
        held = {f"{a} {b}": msgpack.unpackb(bytes(body)) for a, b, body in edges}
        stage.answers["read edges"] = {"ok": _plain(held)}
    await stage.ask("read triples", "GetRdf", {}, graph="second")
    await stage.ask("read summaries", "SummariesAtLevel", {"level": 1})
    chart = {"op": {"GetState": {"instance_id": stage.state["chart"]}}}
    await stage.ask("read chart", "Statechart", chart)


async def change_graph(stage: Stage) -> None:
    body = msgpack.packb({"type": "Item", "name": "item 3", "n": 3})
    node = {"node_id": "n3", "properties_msgpack": body}
    await stage.ask("node 3", "AddNode", node)
    triples = {"turtle": "<urn:a> <urn:b> <urn:d> .", "ntriples": None}
    await stage.ask("triples again", "AddTriples", triples, graph="second")
    event = {"instance_id": stage.state["chart"], "event": "CLOSE", "payload": None}
    await stage.ask("close", "Statechart", {"op": {"SendEvent": event}})


async def _put_query(stage: Stage, name: str, version: int, share: str) -> None:
    query = {
        "name": name,
        "version": version,
        "language": "uql",
        "text": "MATCH (:Note)",
        "params": {},
        "materialize": False,
        "refresh": {"kind": "on_change"},
        "share": share,
    }
    await stage.ask(
        f"query {name} {version}", "StoredQueryPut", {"query": query}, who=WORKER
    )


async def write_queries(stage: Stage) -> None:
    body = msgpack.packb({"type": "Note", "text": "a note"})
    note = {"node_id": "note", "properties_msgpack": body}
    await stage.ask("note", "AddNode", note, who=WORKER)
    await _put_query(stage, "mine", 1, "private")
    await _put_query(stage, "ours", 1, "tenant")


async def read_queries(stage: Stage) -> None:
    for who in (WORKER, PROPOSER):
        for name in ("mine", "ours"):
            call: dict[str, Any] = {"name": name, "version": 1, "args": {}}
            await stage.ask(f"read {name} of {who}", "StoredQueryCall", call, who=who)


async def change_queries(stage: Stage) -> None:
    await _put_query(stage, "mine", 2, "private")
    await _put_query(stage, "ours", 2, "tenant")


def _policy_body(cold_start: dict[str, Any]) -> dict[str, Any]:
    levels = ["uncovered", "components", "declared_cost", "declared_p95_latency"]
    return {
        "schema_version": 1,
        "objective": {"order": "lexicographic", "levels": levels},
        "unknown_cost": "exclude_when_strict",
        "accepted_gap": "0",
        "node_budget": 100_000,
        "max_templates": 8,
        "max_slots": 6,
        "max_nogood_rounds": 8,
        "max_why_not_per_slot": 3,
        "a2a_requires_observation": True,
        "cold_start": cold_start,
        "statistical": None,
    }


def _publish_policy(client: Any, name: str, body: dict[str, Any]) -> dict[str, Any]:
    request = publication(name, "decision_policy", {})
    component = request["op"]["request"]["component"]
    component["content_digest"] = policy_digest(body)
    component["attributes"] = {"decision.policy": json.dumps(body)}
    entry = client._send("AgentComponent", request)["component"]
    return {
        "component_id": name,
        "kind": "decision_policy",
        "definition_digest": entry["definition_digest"],
    }


def _training_set(schema_body: dict[str, Any]) -> dict[str, Any]:
    label = {
        "label": "gold",
        "acceptable": [OPTIONS[0]],
        "source": "synthetic_construction",
    }
    items = [
        {
            "item_id": f"gold-{index:04}",
            "recorded_at_ms": 1000,
            "class_key": "rank",
            "candidate_ids": list(OPTIONS),
            "features": [Q32 + (((index % 7) - 3) << 24), 0, 0],
            "label": label,
            "audit_inclusion": None,
        }
        for index in range(400)
    ]
    return {
        "schema_version": 1,
        "feature_schema_digest": ds.encode_body(schema_body)[0],
        "feature_names": ["signal"],
        "scale": "q32",
        "items": items,
        "synthetic": True,
    }


def _publish_components(sock: str, state: dict[str, Any]) -> None:
    """Publish a schema, a fitted head and a policy that explores."""

    with _sync_client(sock, suite.request_context()) as client:
        body = ds.feature_schema_body([ds.feature("signal", ds.number("signal"))])
        schema = publish(client, "schema-1", "feature_schema", body)
        data = _training_set(body)
        fit = job_requests(schema, data)
        fit["op"]["request"]["head_kind"] = "listwise_logistic"
        draft = client._send("DecisionFit", fit)["state"]["output"]
        judged = client._send("DecisionEval", job_requests(schema, data, draft))
        receipt = judged["state"]["output"]["receipt"]["receipt_digest"]
        publish(client, "head-1", "decision_head", draft["draft"], receipt)
        budget = {
            "fraction": {"numerator": 1, "denominator": 1},
            "spend_at_risk_micros": 0,
            "questions": [QUESTION],
        }
        explore = _policy_body({"mode": "explore", "budget": budget})
        state["schema"] = schema
        state["explore"] = _publish_policy(client, "policy-explore", explore)


def _ranking(turn: int) -> tuple[list[str], dict[str, Any]]:
    """The candidates and the parameter of an answer ranking."""

    first, second = f"answer-{turn}-a", f"answer-{turn}-b"
    compared = {"first": first, "second": second, "preference": "first"}
    return [first, second], {
        "candidate_ids": [first, second],
        "comparisons": [compared],
        "verifier": None,
        "retain_top_k": 1,
        "max_revisions": 4,
    }


async def _commit(stage: Stage, name: str, asked: dict[str, Any], outcome: str) -> None:
    """Commit one decision with `outcome` and keep its record id."""

    decisions = dc.DecisionClient(client=await stage.client(AGENT))
    record = (await decisions.decide(asked))["records"][0]
    if record["outcome"]["outcome"] != outcome:
        raise RuntimeError(f"{name}: expected {outcome}, got {record['outcome']}")
    named = dc.named_evaluator(stage.now + DAY_MS, principal=EVALUATOR)
    await decisions.log(dc.commit_op(record, named))
    stage.state.setdefault("decisions", {})[name] = record["record_id"]


async def _decide(stage: Stage, turn: int) -> None:
    schema = stage.state["schema"]
    options = [dc.DeclaredOption(item, numbers={"signal": 0}) for item in OPTIONS]
    asked = dc.decide_request(
        TENANT,
        (QUESTION, "route", "ordinary"),
        dc.declared(options[turn - 1 :]),
        schema,
        policy={"policy": "pinned", "component": stage.state["explore"]},
        # A question asked before keeps to the option it ran and does not explore
        # (MEDULLA-DECISION-ENGINE-R020.1.2), so each turn asks another one.
        params=[dc.param("query", "text", f"turn {turn}")],
    )
    await _commit(stage, f"route {turn}", asked, "explored")
    ids, value = _ranking(turn)
    asked = dc.decide_request(
        TENANT,
        (f"answers.{turn}", "answer_ranking", "ordinary"),
        dc.declared(dc.DeclaredOption(item) for item in ids),
        schema,
        params=[dc.param("answer_ranking", "answer_ranking", value)],
    )
    await _commit(stage, f"ranking {turn}", asked, "advisory")


async def write_decisions(stage: Stage) -> None:
    await asyncio.to_thread(_publish_components, stage.sock, stage.state)
    await _decide(stage, 1)


async def read_decisions(stage: Stage) -> None:
    for name, record in stage.state["decisions"].items():
        op = {"op": "get", "tenant_id": TENANT, "record_id": record}
        await stage.ask(f"read decision {name}", "DecisionLog", {"op": op})
    for component in ("schema-1", "head-1", "policy-explore"):
        op = {"op": "current", "tenant_id": TENANT, "component_id": component}
        await stage.ask(f"read component {component}", "AgentComponent", {"op": op})


async def change_decisions(stage: Stage) -> None:
    await _decide(stage, 2)


async def write_tables(stage: Stage) -> None:
    await stage.sql(
        "table",
        "CREATE TABLE items (id INT PRIMARY KEY, name TEXT NOT NULL, price FLOAT8)",
    )
    await stage.sql(
        "rows",
        "INSERT INTO items (id, name, price) VALUES (1, 'one', 1.5), (2, 'two', NULL)",
    )
    await stage.sql("update row", "UPDATE items SET name = 'zwei' WHERE id = 2")
    await stage.sql("serial", "CREATE TABLE numbered (id SERIAL PRIMARY KEY, t TEXT)")
    await stage.sql("serial rows", "INSERT INTO numbered (t) VALUES ('a'), ('b')")


async def read_tables(stage: Stage) -> None:
    await stage.sql("read items", "SELECT id, name, price FROM items ORDER BY id")
    await stage.sql("read numbered", "SELECT id, t FROM numbered ORDER BY id")


async def change_tables(stage: Stage) -> None:
    await stage.sql("one more row", "INSERT INTO numbered (t) VALUES ('c')")


KINDS = (
    "governed",
    "memory",
    "work",
    "gaps",
    "capacity",
    "reservation",
    "values",
    "messages",
    "graph",
    "queries",
    "decisions",
    "tables",
    *records.KINDS,
)


def _sync_client(sock: str, context: dict[str, Any]) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=sock,
        auth_secret=SECRET,
        graph_name="__commons__",
        verified_context=context,
    )


def _bootstrap(sock: str) -> None:
    with _sync_client(sock, suite.bootstrap_context()) as client:
        client.consensus.bootstrap_system_identity(
            agent_id=AGENT, signer_id=AGENT, signer_key=suite.TEST_SIGNER_KEY
        )
    suite.register_commons_agents(
        PROPOSER,
        APPROVER,
        WORKER,
        socket_path=sock,
        auth_secret=SECRET,
    )
    with _sync_client(sock, suite.request_context()) as system:
        # A tenant role gives no right on the work items of other people.
        system.rbac.add_role(records.PEOPLE_ROLE)
        for action in ("Read", "Write"):
            system.rbac.add_grant(records.PEOPLE_ROLE, {"Graph": "__commons__"}, action)
        for who in (records.MEMBER, records.SECOND):
            system.consensus.register_identity(
                who,
                "Agent",
                [],
                [records.PEOPLE_ROLE],
                signer_id=AGENT,
                signer_key=suite.TEST_SIGNER_KEY,
            )


async def _run(verb: str, stage: Stage) -> None:
    stages = {**vars(records), **globals()}
    try:
        for kind in ("people",) if verb == "intrude" else KINDS:
            await stages[f"{verb}_{kind}"](stage)
    finally:
        await stage.close()


def main() -> None:
    verb, binary, answers = sys.argv[1], sys.argv[2], sys.argv[4]
    root = Path(sys.argv[3])
    saved = root / "state.json"
    state = json.loads(saved.read_text()) if saved.exists() else {}
    state.setdefault("now", int(time.time() * 1000))
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    persist, sock = root / "persist", str(root / "engine.sock")
    persist.mkdir(parents=True, exist_ok=True)
    env = suite.strict_server_env(
        str(root / "security"), auth_secret=SECRET, persist_dir=str(persist)
    )
    env["MEDULLA_ENCRYPTION_KEY"] = "test-last-release-key"  # sanitizer:ignore
    env["MEDULLA_PGWIRE_ADDR"] = f"127.0.0.1:{port}"
    log = Path(answers).with_suffix(".log")
    server = suite.spawn_server(
        [binary, "--socket-path", sock], env={**os.environ, **env}, log_path=log
    )
    try:
        suite.wait_for_server(server, sock, name=verb, log_path=log)
        if verb == "write":
            _bootstrap(sock)
        stage = Stage(sock, port, state, strict=verb != "read")
        asyncio.run(_run(verb, stage))
    finally:
        suite.stop_server(server, name=verb, log_path=log)
    saved.write_text(json.dumps(state))
    Path(answers).write_text(json.dumps(stage.answers, default=repr))


if __name__ == "__main__":
    main()
