"""Further kinds of stored records for `_last_release_store.py`.

Rights, assistant profiles with their document sets, schedules, branches, claims and
workflows. Each kind has a `write_`, a `read_` and a `change_` function, which take
the stage of the caller.
"""

from __future__ import annotations

import json
from typing import Any

from conftest import TEST_AGENT_ID as AGENT
from conftest import TEST_SIGNER_KEY
from conftest import TEST_TENANT as TENANT

from medulla import decision_client as dc

GRAPH = "store-comparison"
READER, STRANGER = "agent:reader", "agent:stranger"
ROLE = "suite:reader"
KINDS = (
    "rights",
    "profiles",
    "schedules",
    "branches",
    "claims",
    "workflows",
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
