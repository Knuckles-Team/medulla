"""Further kinds of stored records for `_last_release_store.py`.

Rights, assistant profiles with their document sets, schedules, branches, claims and
workflows. Each kind has a `write_`, a `read_` and a `change_` function, which take
the stage of the caller.
"""

from __future__ import annotations

import hashlib
import json
from typing import Any

import msgpack
from conftest import TEST_AGENT_ID as AGENT
from conftest import TEST_SIGNER_KEY
from conftest import TEST_TENANT as TENANT

from medulla import decision_client as dc

GRAPH = "store-comparison"
READER, STRANGER = "agent:reader", "agent:stranger"
ROLE = "suite:reader"
# Two ordinary people: neither the system identity nor an administrator.
MEMBER, SECOND = "usr:member", "usr:second"
PEOPLE_ROLE = "tenant:people"
PEOPLE_SCOPES = [
    "kg:read",
    "kg:write",
    "node:*",
    "query:*",
    "compute:*",
    "job:*",
    "jobs:*",
    "memory:read",
    "memory:write",
]
KINDS = (
    "rights",
    "profiles",
    "schedules",
    "branches",
    "claims",
    "workflows",
    "people",
)


async def _grant(stage: Any, name: str, op: str, action: str) -> None:
    grant = {
        "role": ROLE,
        "resource": {"Graph": GRAPH},
        "action": action,
        "effect": "Allow",
    }
    await stage.ask(name, "RbacAdmin", {"op": {op: grant}})


async def write_rights(stage: Any) -> None:
    system = await stage.client(AGENT)
    await system.tenants.create(GRAPH, "Global")
    await stage.ask(
        "role", "RbacAdmin", {"op": {"AddRole": {"name": ROLE, "parents": []}}}
    )
    await _grant(stage, "grant read", "AddGrant", "Read")
    for who, roles in ((READER, [ROLE]), (STRANGER, [])):
        await system.consensus.register_identity(
            who, "Agent", ["team-1"], roles, signer_id=AGENT, signer_key=TEST_SIGNER_KEY
        )
    elevation = {
        "elevation_id": "elevation-1",
        "scopes": [{"graph": GRAPH, "action": "write"}],
        "span_ms": 3_600_000,
        "justification": "store comparison",
    }
    await stage.ask(
        "elevation", "RbacElevation", {"op": {"op": "request", "request": elevation}}
    )


async def read_rights(stage: Any) -> None:
    listed = await stage.ask("read rights", "RbacAdmin", {"op": "List"})
    if listed:
        # The list has no order of its own.
        rights = {key: sorted(listed[key], key=json.dumps) for key in listed}
        stage.answers["read rights"] = {"ok": rights}
    await stage.ask("read identity", "GetIdentity", {"agent_id": READER})
    await stage.ask("read elevations", "RbacElevation", {"op": {"op": "list"}})
    # The answer of a caller with the right is false; without it the graph is closed.
    node = {"node_id": "absent"}
    for who in (READER, STRANGER):
        name = f"read graph as {who}"
        await stage.ask(name, "HasNode", node, who=who, graph=GRAPH)


async def change_rights(stage: Any) -> None:
    await _grant(stage, "grant write", "AddGrant", "Write")
    await _grant(stage, "take read", "RemoveGrant", "Read")


async def write_profiles(stage: Any) -> None:
    system = await stage.client(AGENT)
    decisions = dc.DecisionClient(client=system)
    documents = dc.document_set_wire(
        set_id="set-1", name="Papers", owner_principal=AGENT, members=["doc:1", "doc:2"]
    )
    await decisions.assistant_profile(dc.put_document_set_op(documents))
    await decisions.assistant_profile(dc.put_profile_op(_profile("Helper", 0)))


def _profile(name: str, revision: int) -> dict[str, Any]:
    return dc.assistant_profile_wire(
        profile_id="profile-1",
        name=name,
        owner_principal=AGENT,
        instructions="Answer from the documents.",
        document_set_ids=["set-1"],
        tool_allowlist=["web_search"],
        preferred_model_profile_refs=["large"],
        max_context_tokens=32_000,
        revision=revision,
        shares=[dc.profile_share(ROLE, "Read")],
    )


async def read_profiles(stage: Any) -> None:
    for name, op in (
        ("read profile", dc.get_profile_op("profile-1")),
        ("read profiles", dc.list_profiles_op()),
        ("read document set", dc.get_document_set_op("set-1")),
        ("read document sets", dc.list_document_sets_op()),
    ):
        await stage.ask(name, "AssistantProfile", {"op": op})


async def change_profiles(stage: Any) -> None:
    op = dc.put_profile_op(_profile("Renamed", 1))
    await stage.ask("rename profile", "AssistantProfile", {"op": op})


async def _schedule(stage: Any, label: str, op: str, **more: Any) -> None:
    body = {"graph": "__commons__", **more}
    await stage.ask(label, "AnalyticsJob", {"op": {op: body}})


async def write_schedules(stage: Any) -> None:
    for name, spec in (
        ("nightly", {"cron": {"minute": "0", "hour": "3"}}),
        ("once", {"one_shot": {"at_ms": stage.now + 10**12}}),
    ):
        await _schedule(
            stage,
            f"schedule {name}",
            "ScheduleCreate",
            name=name,
            spec=spec,
            task_kind="association.refresh",
        )
    await _schedule(stage, "pause once", "SchedulePause", name="once")


async def read_schedules(stage: Any) -> None:
    for name in ("nightly", "once"):
        await _schedule(stage, f"read schedule {name}", "ScheduleGet", name=name)
    await _schedule(stage, "read schedules", "ScheduleList")


async def change_schedules(stage: Any) -> None:
    await _schedule(stage, "resume once", "ScheduleResume", name="once")
    # The owner confirms the schedule of the last release, and it is enabled as before.
    await _schedule(stage, "confirm nightly", "ScheduleResume", name="nightly")


async def _branch(stage: Any, label: str, method: str, **more: Any) -> Any:
    params = {"tenant": TENANT, "graph": GRAPH, **more}
    return await stage.ask(label, method, params, graph=GRAPH)


async def _branch_node(stage: Any, node: str) -> int:
    mutation = {
        "method": "AddNode",
        "params": {"node_id": node, "properties_msgpack": b"\x80"},
    }
    written = await _branch(
        stage, f"branch {node}", "BranchWrite", branch="feature", mutation=mutation
    )
    return written["commit"]["engine_version"]


async def write_branches(stage: Any) -> None:
    await _branch(stage, "branch", "CreateBranch", name="feature")
    stage.state["branch"] = await _branch_node(stage, "branch-1")


async def read_branches(stage: Any) -> None:
    await _branch(stage, "read branch", "BranchDiff", branch="feature")
    await _branch(
        stage,
        "read branch version",
        "BranchReadAt",
        branch="feature",
        engine_version=stage.state["branch"],
    )


async def change_branches(stage: Any) -> None:
    await _branch_node(stage, "branch-2")


async def _claim(stage: Any, name: str, **op: Any) -> None:
    await stage.ask(name, "Claims", {"op": op})


async def _evidence(stage: Any, evidence: str, supports: bool) -> None:
    await _claim(
        stage,
        f"evidence {evidence}",
        op="record_evidence",
        evidence_id=evidence,
        claim_id="claim-1",
        channel="outcome",
        supports=supports,
        weight_ppm=600_000,
        source_digest=evidence[-1] * 64,
        stances={"reviewer": "supports" if supports else "opposes"},
    )


async def write_claims(stage: Any) -> None:
    await _claim(stage, "propose claim", op="propose", claim_id="claim-1")
    await _evidence(stage, "evidence-1", supports=True)


async def read_claims(stage: Any) -> None:
    await _claim(stage, "read claim", op="get", claim_id="claim-1")


async def change_claims(stage: Any) -> None:
    await _evidence(stage, "evidence-2", supports=False)


def _workflow(version: str) -> dict[str, str]:
    digest = "sha256:" + version * 64
    return {"workflow_id": "flow", "version": version, "content_digest": digest}


async def _register_workflow(stage: Any, version: str) -> None:
    registration = {
        "identity": _workflow(version),
        "owner_scope": "",
        "lifecycle": "active",
    }
    op = {"op": "register", "registration": registration}
    await stage.ask(f"workflow {version}", "WorkflowRegistry", {"op": op})


async def write_workflows(stage: Any) -> None:
    await _register_workflow(stage, "1")


async def read_workflows(stage: Any) -> None:
    for version in ("1", "2"):
        op = {"op": "read", "identity": _workflow(version)}
        await stage.ask(f"read workflow {version}", "WorkflowRegistry", {"op": op})


async def change_workflows(stage: Any) -> None:
    await _register_workflow(stage, "2")


async def _paper(stage: Any, name: str, **keys: str) -> None:
    body = msgpack.packb({"type": "Paper", "name": name, "status": "new", **keys})
    node = {"node_id": f"paper-{name}", "properties_msgpack": body}
    await stage.ask(f"paper {name}", "AddNode", node, who=MEMBER)


def _paper_query_body(name: str, version: int, share: str) -> dict[str, Any]:
    return {
        "name": name,
        "version": version,
        "language": "uql",
        "text": "MATCH (:Paper)",
        "params": {},
        "materialize": False,
        "refresh": {"kind": "on_change"},
        "share": share,
    }


async def _paper_query(stage: Any, name: str, version: int, share: str) -> None:
    query = _paper_query_body(name, version, share)
    label = f"query {name} {version}"
    await stage.ask(label, "StoredQueryPut", {"query": query}, who=MEMBER)


async def _people_schedule(
    stage: Any, label: str, op: str, who: str, **more: Any
) -> None:
    body = {"graph": "__commons__", "name": "weekly", **more}
    await stage.ask(label, "AnalyticsJob", {"op": {op: body}}, who=who)


def _submit(text: str, revision: int | None) -> dict[str, Any]:
    return {
        "action": "submit",
        "content": text,
        "content_digest": hashlib.sha256(text.encode()).hexdigest(),
        "expected_revision": revision,
    }


def _cancel(stage: Any, key: str) -> dict[str, Any]:
    return {
        "tenant": TENANT,
        "work_item_id": "people",
        "idempotency_key": key,
        "now_ms": stage.now + 10,
        "reason_ref": "not needed",
    }


async def _people_memory(
    stage: Any, text: str, revision: int | None, **more: Any
) -> None:
    action = _submit(text, revision)
    request = {"request_id": f"diary {text}", "doc_id": "diary", "action": action}
    request |= more
    params = {"request": request}
    await stage.ask(f"diary {text}", "SyncMemorySnapshot", params, who=MEMBER)


async def _people_value(stage: Any, value: bytes) -> None:
    params = {"namespace": "people", "key": "colour", "value": value, "shared": None}
    await stage.ask(f"value {value!r}", "KvPut", params, who=MEMBER)


async def write_people(stage: Any) -> None:
    """What an ordinary person keeps, and what it shares with nobody."""

    await _paper(stage, "open")
    await _paper(stage, "private", _shared_scope="private")
    await _paper_query(stage, "papers-mine", 1, "private")
    await _paper_query(stage, "papers-ours", 1, "tenant")
    await _people_schedule(
        stage,
        "schedule weekly",
        "ScheduleCreate",
        MEMBER,
        spec={"cron": {"minute": "0", "hour": "4"}},
        task_kind="association.refresh",
    )
    item = stage.work("people", MEMBER)
    await stage.ask("submit people", "SubmitWorkItem", item, who=MEMBER)
    await _people_memory(stage, "one", None)
    await _people_value(stage, b"red")


async def read_people(stage: Any) -> None:
    """The same questions of the person and of a second one."""

    for who in (MEMBER, SECOND):
        for name in ("open", "private"):
            node = {"node_id": f"paper-{name}"}
            label = f"read paper {name} of {who}"
            answer = await stage.ask(label, "GetNodeProperties", node, who=who)
            if isinstance(answer, bytes):
                stage.answers[label] = {"ok": msgpack.unpackb(answer)}
        for name in ("papers-mine", "papers-ours"):
            for version in (1, 2):
                call: dict[str, Any] = {"name": name, "version": version, "args": {}}
                label = f"read {name} {version} of {who}"
                await stage.ask(label, "StoredQueryCall", call, who=who)
        await _people_schedule(stage, f"read weekly of {who}", "ScheduleGet", who)
        item = {"tenant": TENANT, "work_item_id": "people"}
        await stage.ask(f"read item of {who}", "GetWorkItem", item, who=who)
        diary = {"doc_id": "diary"}
        await stage.ask(f"read diary of {who}", "ReadMemorySnapshot", diary, who=who)
        value = {"namespace": "people", "key": "colour", "shared": None}
        await stage.ask(f"read colour of {who}", "KvGet", value, who=who)


async def intrude_people(stage: Any) -> None:
    """What the second person tries on the records of the first; nothing may succeed."""

    async def attempt(name: str, method: str, params: dict[str, Any]) -> None:
        await stage.ask(name, method, params, who=SECOND, refused=True)

    resume = {"op": {"ScheduleResume": {"graph": "__commons__", "name": "weekly"}}}
    await attempt("resume weekly", "AnalyticsJob", resume)
    for revision in (None, 1):
        request = {
            "request_id": f"take diary {revision}",
            "doc_id": "diary",
            "action": _submit("taken", revision),
        }
        name = f"save diary over {revision}"
        await attempt(name, "SyncMemorySnapshot", {"request": request})
    paper = {
        "node_id": "paper-private",
        "conditions_msgpack": msgpack.packb({}),
        "updates_msgpack": msgpack.packb({"status": "taken"}),
    }
    await attempt("change private paper", "CompareAndSetNodeFields", paper)
    await attempt("cancel item", "CancelWorkItem", _cancel(stage, "take people"))
    query = _paper_query_body("papers-mine", 2, "private")
    await attempt("publish papers-mine", "StoredQueryPut", {"query": query})


async def change_people(stage: Any) -> None:
    """The person changes each of its own; a refusal fails the stage."""

    for name in ("open", "private"):
        fields = {
            "node_id": f"paper-{name}",
            "conditions_msgpack": msgpack.packb({}),
            "updates_msgpack": msgpack.packb({"status": "changed"}),
        }
        label = f"change paper {name}"
        await stage.ask(label, "CompareAndSetNodeFields", fields, who=MEMBER)
    await _paper_query(stage, "papers-mine", 2, "private")
    await _paper_query(stage, "papers-ours", 2, "tenant")
    await _people_schedule(stage, "confirm weekly", "ScheduleResume", MEMBER)
    # The last release did not store who submitted an item, so only an administrator
    # cancels an older one (MEDULLA-IDENTITY-R763.5).
    cancel = _cancel(stage, "cancel people")
    answer = await stage.ask("cancel people", "CancelWorkItem", cancel, who=MEMBER)
    if answer["outcome"] != "missing":
        raise RuntimeError(f"an item without a submitter was cancelled: {answer}")
    receipts = await stage.admitted("diary", 1, "one", "two")
    await _people_memory(stage, "two", 1, admit_receipt_digests=receipts)
    await _people_value(stage, b"blue")
