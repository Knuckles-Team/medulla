"""Who approved something is the verified caller, never a name the request states.

Each test sends the name of somebody else through the served door, signed by a caller
who holds every other right the method asks.
"""

from __future__ import annotations

import contextlib
import json
import os
import sys
import time
import uuid
from collections.abc import Iterator
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "orchestration"))

import pytest
from _decision_resident_fixture import publication, publish, request, schema_body
from _run_delegation import record_for
from conftest import (
    TEST_AGENT_ID,
    TEST_TENANT,
    person_session,
    register_commons_agents,
    request_context,
)
from decide.test_entry_trust_served import _policy_body
from decide.test_skill_tier_served import (
    _approved,
    _edge,
    _node,
    _rollouts,
    _subject,
)
from orchestration.test_policy_activation_served import (
    _PATH,
    _REVIEWABLE,
    _candidates,
    _index,
    _record,
    _review,
)

from medulla import decision_client as dc
from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.decision import policy_digest

APPROVER = "MEDULLA-IDENTITY-R760.39"
GRAPH = "__commons__"
SOURCE, REVISION = "git:policies/tools.md", "a" * 40


class Session:
    def __init__(self) -> None:
        self.word = uuid.uuid4().hex[:12]
        self.ann, self.bob = (f"usr:{who}-{self.word}" for who in ("ann", "bob"))
        # Known to the identity store, which takes over nobody registered elsewhere.
        self.cat = f"usr:cat-{self.word}"
        self.service = f"service:promoter-{self.word}"
        register_commons_agents(self.ann, self.bob, self.service)
        self.open: list[SyncMedullaClient] = []

    def person(self, who: str) -> SyncMedullaClient:
        client = person_session(who)
        self.open.append(client)
        return client

    def of(self, who: str, graph: str = GRAPH) -> SyncMedullaClient:
        client = SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name=graph,
            verified_context=request_context(agent_id=who),
        )
        self.open.append(client)
        return client


@pytest.fixture
def session(clean_graph: Any) -> Iterator[Session]:
    present = Session()
    yield present
    for client in present.open:
        client.close()


def _policy(client: Any, name: str, **changes: Any) -> tuple[dict[str, Any], str]:
    """Publish a decision policy from a reviewed source; its reference and digest."""
    body = {**_policy_body(), **changes}
    asked = publication(name, "decision_policy", {})
    component = asked["op"]["request"]["component"]
    component["content_digest"] = policy_digest(body)
    component["content_ref"] = f"{SOURCE}@{REVISION}"
    component["attributes"] = {"decision.policy": json.dumps(body)}
    entry = client._send("AgentComponent", asked)["component"]
    reference = {
        "component_id": name,
        "kind": "decision_policy",
        "definition_digest": entry["definition_digest"],
    }
    return reference, component["content_digest"].removeprefix("sha256:")


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R095.1002")
def test_a_bus_session_belongs_to_who_registers_it(session: Session) -> None:
    ann, bob = session.of(session.ann), session.of(session.bob)
    name = f"session-{session.word}"
    now = int(time.time() * 1000)
    participant = {
        "session_ref": name,
        "tenant": "another-tenant",
        "host_ref": "host",
        "capabilities": [],
        "last_seen_ms": now,
    }
    register = {"participant": participant, "principal": session.bob}
    ann._send("BusRegister", register, GRAPH)
    roster = session.of(TEST_AGENT_ID)._send(
        "BusRoster", {"tenant": TEST_TENANT, "now_ms": now}, GRAPH
    )["participants"]
    held = {row["participant"]["session_ref"]: row["principal"] for row in roster}
    assert held.get(name) == session.ann, roster
    beat = {"session_ref": name, "now_ms": now + 1}
    for method, params in (
        ("BusHeartbeat", {**beat, "principal": session.ann}),
        ("BusRegister", {**register, "principal": session.ann}),
    ):
        with pytest.raises(EngineResponseError, match="BUS_SESSION_FOREIGN"):
            bob._send(method, params, GRAPH)


@pytest.mark.spec(APPROVER)
def test_a_receipt_in_the_request_approves_no_record(session: Session) -> None:
    client = session.of(TEST_AGENT_ID)
    word = session.word
    schema = publish(client, f"who-{word}", "feature_schema", schema_body())
    policy, _ = _policy(client, f"who-policy-{word}", approval_required=True)
    asked = {**request(schema), "policy": {"policy": "pinned", "component": policy}}
    record = client._send("Decide", {"request": asked})["records"][0]
    receipt = {
        "record_id": record["record_id"],
        "record_digest": record["record_digest"],
        "reviewer_principal": session.bob,
        "approved_at_ms": int(time.time() * 1000),
        "approval_revision": 1,
    }
    with pytest.raises(EngineResponseError, match="APPROVAL_MISSING"):
        client._send("DecisionLog", {"op": dc.commit_op(record)})
    # The client refuses the old form of the request before it is sent.
    with pytest.raises((EngineResponseError, ValueError)):
        client._send(
            "DecisionLog", {"op": {**dc.commit_op(record), "approval": receipt}}
        )

    def approve(who: Any, digest: str = record["record_digest"]) -> dict[str, Any]:
        """The approval ``who`` records of the record at ``digest``."""
        subject = {
            "approves": "record",
            "record_id": record["record_id"],
            "record_digest": digest,
        }
        op = {"op": "approve", "tenant_id": TEST_TENANT, "subject": subject}
        return who._send("DecisionLog", {"op": op})

    def commit(approval: dict[str, Any]) -> dict[str, Any]:
        op = {**dc.commit_op(record), "approval": approval["approval_ref"]}
        return client._send("DecisionLog", {"op": op})

    # A service approves nothing, nor does a run on behalf of a person.
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        approve(client)
    run = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=GRAPH,
        verified_context=request_context(
            agent_id=session.service, principal=session.bob
        ),
    )
    session.open.append(run)
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        approve(run)
    # A person without the right by its own name approves nothing either.
    reader = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=GRAPH,
        verified_context=request_context(
            agent_id=session.ann, scopes=["kg:read", "kg:write", "kg:admin"]
        ),
    )
    session.open.append(reader)
    with pytest.raises(EngineResponseError, match="approvals:decide"):
        approve(reader)

    # The approver needs no right to commit; who commits is somebody else.
    approver = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=GRAPH,
        verified_context=request_context(
            agent_id=session.bob, scopes=["approvals:decide"]
        ),
    )
    session.open.append(approver)
    with pytest.raises(EngineResponseError, match="APPROVAL_DIGEST_MISMATCH"):
        commit(approve(approver, "sha256:" + "0" * 64))
    approval = approve(approver)
    assert approval["reviewer_principal"] == session.bob
    assert commit(approval)["replayed"] is False
    entry = client._send(
        "DecisionLog", {"op": dc.get_op(TEST_TENANT, record["record_id"])}
    )
    assert entry["approval"] == approval


def _record_delegation(
    session: Session, operations: list[str], **more: Any
) -> dict[str, Any]:
    """An administrator records a run of an agent for cat; the context of that run."""
    name = f"dlg-{uuid.uuid4().hex}"
    record = {
        "tenant": TEST_TENANT,
        "principal": session.cat,
        "tool": "",
        "kind": "agent_run",
        "run_id": f"run-{session.word}",
        "agent": "agent-notes",
        "operations": operations,
        "expires_at": int(time.time() * 1000) + 600_000,
    }
    record_for(session.cat, name, record, holds=("kg:read", "kg:write", "kg:admin"))
    return {
        **request_context(
            agent_id=session.service, scopes=["identity:delegate"], **more
        ),
        "delegation_id": name,
    }


#: Every kind of approval the engine records, with parameters that name nothing real.
APPROVALS: dict[str, tuple[str, dict[str, Any]]] = {
    "a record": (
        "DecisionLog",
        {
            "op": {
                "op": "approve",
                "tenant_id": TEST_TENANT,
                "subject": {
                    "approves": "record",
                    "record_id": "r",
                    "record_digest": "sha256:0",
                },
            }
        },
    ),
    "a rule": (
        "DecisionLog",
        {
            "op": {
                "op": "approve_rule",
                "tenant_id": TEST_TENANT,
                "rule_id": "r",
                "version": 1,
                "source_output_digest": "sha256:0",
            }
        },
    ),
    "a revision": (
        "DecisionLog",
        {
            "op": {
                "op": "review",
                "tenant_id": TEST_TENANT,
                "review": {
                    "revision_id": "r",
                    "decision": "approve",
                    "digest": "sha256:0",
                    "reason": "fine",
                },
            }
        },
    ),
    "a write-back": (
        "DecisionLog",
        {
            "op": {
                "op": "writeback",
                "tenant_id": TEST_TENANT,
                "computation": {"kind": "approve", "queue_id": "q", "proposal_id": "p"},
            }
        },
    ),
    "a change request": (
        "Stewardship",
        {"op": {"op": "review", "request_id": "r", "approve": True}},
    ),
    "an elevation": (
        "RbacElevation",
        {
            "op": {
                "op": "approve",
                "request": {"elevation_id": "e", "request_digest": "sha256:0"},
            }
        },
    ),
    "a governed change": (
        "GovernedChange",
        {
            "op": {
                "op": "approve",
                "request": {"change_id": "c", "digest": "sha256:0"},
            }
        },
    ),
    "an edit of the harness": (
        "HarnessEdit",
        {"op": {"op": "transition", "edit_id": "edit:1", "event": "ship"}},
    ),
    "a proposal": (
        "ProposalDecide",
        {
            "request": {
                "id": "p",
                "decision": "approve",
                "reviewer": "r",
                "reason": "fine",
            }
        },
    ),
    "access to a data product": (
        "AccessRequestDecide",
        {"tenant": TEST_TENANT, "product": "p", "principal": "a", "approve": True},
    ),
    "a link of two entities": (
        "ApproveEntityLink",
        {
            "left": {"application": "app-a", "entity_id": "a"},
            "right": {"application": "app-b", "entity_id": "b"},
        },
    ),
    "a friction group": (
        "FrictionReport",
        {
            "op": {
                "op": "transition",
                "graph": GRAPH,
                "transition": {"group_ref": "g", "to": "approved"},
                "at_ms": 1,
            }
        },
    ),
}


@pytest.mark.spec("MEDULLA-IDENTITY-R760.40")
@pytest.mark.parametrize("what", APPROVALS)
def test_a_run_approves_nothing_in_the_name_of_its_person(
    session: Session, what: str
) -> None:
    method, params = APPROVALS[what]
    told = "ACCESS_DENIED: a run approves nothing in the name of its person"
    verified = _record_delegation(session, ["kg:write", "kg:admin"])
    chained = request_context(agent_id=session.service, principal=session.cat)
    for context in (verified, chained):
        run = SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name=GRAPH,
            verified_context=context,
        )
        session.open.append(run)
        with pytest.raises(EngineResponseError, match=told):
            run._send(method, params, GRAPH)
    # The same words of a person herself reach the operation.
    for person in (session.of(session.cat), session.person(session.ann)):
        try:
            person._send(method, params, GRAPH)
        except EngineResponseError as refused:
            assert told not in str(refused)


@pytest.mark.spec("MEDULLA-IDENTITY-R760.40")
@pytest.mark.parametrize(
    "right",
    [
        "approvals:decide",
        "approvals:*",
        "catalog:access-decide",
        "finance:approve-live-order",
        "governance:approve-schema-repair",
        "governance:approve-source-authority",
        "knowledge:approve",
        "rbac:approve-elevation",
        "skills:review",
    ],
)
def test_no_delegation_holds_a_right_to_approve(session: Session, right: str) -> None:
    with pytest.raises(EngineResponseError, match="DELEGATION_EXCEEDS_GRANTS"):
        _record_delegation(session, ["kg:read", right])
    _record_delegation(session, ["kg:read"])


@pytest.mark.spec(APPROVER)
def test_who_made_a_decision_does_not_approve_it(session: Session) -> None:
    ann, bob = session.person(session.ann), session.person(session.bob)
    word = session.word
    publisher = session.of(TEST_AGENT_ID)
    schema = publish(publisher, f"own-{word}", "feature_schema", schema_body())
    policy, _ = _policy(publisher, f"own-policy-{word}", approval_required=True)
    asked = {**request(schema), "policy": {"policy": "pinned", "component": policy}}
    record = ann._send("Decide", {"request": asked})["records"][0]
    subject = {
        "approves": "record",
        "record_id": record["record_id"],
        "record_digest": record["record_digest"],
    }

    def commit_with_approval_of(who: Any) -> dict[str, Any]:
        op = {"op": "approve", "tenant_id": TEST_TENANT, "subject": subject}
        approval = who._send("DecisionLog", {"op": op})["approval_ref"]
        committed = {**dc.commit_op(record), "approval": approval}
        return ann._send("DecisionLog", {"op": committed})

    with pytest.raises(EngineResponseError, match="another person approves"):
        commit_with_approval_of(ann)
    assert commit_with_approval_of(bob)["replayed"] is False


@pytest.mark.spec(APPROVER)
def test_nobody_records_a_policy_review_in_the_name_of_another(
    session: Session,
) -> None:
    client = session.of(TEST_AGENT_ID)
    repo = f"repo-who-{session.word}"
    _index(client, repo, [(_PATH, _REVIEWABLE)])
    review = _review(
        _candidates(client, repo), repo, author="alice", reviewer=session.bob
    )
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        _record(client, review)


@pytest.mark.spec(APPROVER)
def test_a_service_names_no_approver_of_a_skill(session: Session) -> None:
    client = service = session.of(TEST_AGENT_ID)
    skill, team = f"skill:{session.word}@1", f"team:{session.word}"
    client.lifecycle.batch_update(
        [
            _node(session.bob, "Entity"),
            _node(team, "Entity"),
            _node(skill, "Skill"),
            _edge(session.bob, team, "memberOf"),
        ]
    )
    schema = publish(client, f"tier-{session.word}", "feature_schema", schema_body())
    rollouts = _rollouts(skill, "revision:one", "revision:zero")
    log = service._send(
        "DecisionLog", {"op": dc.record_rollouts_op(TEST_TENANT, rollouts)}
    )
    asked = dc.promotion_request(
        TEST_TENANT,
        f"tier-{session.word}",
        _subject(skill, "domain"),
        log["receipt_digest"],
        "revision:one",
        schema,
        graph=GRAPH,
        tier_review={
            "tier": "domain",
            "reviewer_team": team,
            "approver_principal": session.bob,
        },
    )
    # The name is no field of the review any more, so the review can not be read.
    with contextlib.suppress(EngineResponseError):
        answer = service._send("Decide", {"request": asked})["records"][0]
        assert answer["outcome"]["outcome"] == "abstained", answer["outcome"]

    def ask(review: dict[str, Any]) -> dict[str, Any]:
        """What the service gets when it promotes on ``review``."""
        request_body = dc.promotion_request(
            TEST_TENANT,
            f"tier-{uuid.uuid4().hex[:8]}",
            _subject(skill, "domain"),
            log["receipt_digest"],
            "revision:one",
            schema,
            graph=GRAPH,
            tier_review=review,
        )
        return service._send("Decide", {"request": request_body})["records"][0]

    plain = {"tier": "domain", "reviewer_team": team}
    answer = ask(plain)
    assert "TIER_REVIEW_MISSING" in json.dumps(answer["outcome"]), answer["outcome"]
    receipt = log["receipt_digest"]
    named = {**plain, "approver": session.bob, "teams": [team]}
    approved = ask(_approved(named, skill, "revision:one", receipt))
    assert approved["outcome"]["outcome"] != "abstained", approved["outcome"]


@pytest.mark.spec(APPROVER)
def test_nobody_binds_a_policy_source_in_the_name_of_another(session: Session) -> None:
    client = session.of(TEST_AGENT_ID)
    name = f"bind-{session.word}"
    _, digest = _policy(client, name)
    bind = {
        "source_ref": SOURCE,
        "source_revision": REVISION,
        "source_digest": digest,
        "policy_iri": name,
        "component_version": "1.0.0",
        "approver": session.bob,
    }
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        client._send("PolicySourceBind", {"request": bind}, GRAPH)
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        own = {**bind, "approver": TEST_AGENT_ID}
        client._send("PolicySourceBind", {"request": own}, GRAPH)
    person = session.person(session.bob)
    bound = person._send("PolicySourceBind", {"request": bind}, GRAPH)
    assert bound["approver"] == session.bob
