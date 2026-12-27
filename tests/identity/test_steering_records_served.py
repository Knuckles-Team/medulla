"""The records a landing is decided from are written by the operation that keeps them,
or by the ingest of their source, by whatever way a row is written
(MEDULLA-IDENTITY-R760.24). A layer of settings and a detector of sensitive data are
written by an administrator, and the own layer by its person
(MEDULLA-IDENTITY-R760.25)."""

from __future__ import annotations

import hashlib
import json
import uuid
from dataclasses import replace
from typing import Any

import msgpack
import pytest
from conftest import TEST_AGENT_ID, request_context
from sdlc._landing_fixture import content_digest

from medulla.client import EngineResponseError

from ._write_paths import (
    CHANGES,
    CREATES,
    CREATES_ONLY,
    MERGES,
    RDF_TYPE,
    REMOVALS,
    UPDATE,
    Target,
    _transaction,
    envelope,
    labelled,
    send,
)
from .test_governance_record_paths_served import (
    AGENT,
    ANSWER_LIKE_AN_ABSENT_ROW,
    Scene,
    _refusal,
    _told,
    scene,
)
from .test_promoted_claim_rows_served import WRITES_NO_STATE

__all__ = ["scene"]
pytestmark = pytest.mark.spec(
    "MEDULLA-IDENTITY-R760.24",
    "MEDULLA-IDENTITY-R760.25",
    "MEDULLA-IDENTITY-R760.32",
    "MEDULLA-IDENTITY-R760.47",
)

#: The operations of the development lifecycle keep these; an id alone names one too.
KEPT = {
    "LandingPolicy": ("urn:landing:", "LandingPolicy", "policy_record"),
    "policy-id": ("landing_policy:", "Note", "policy_record"),
    "ProjectMode": ("urn:mode:", "ProjectMode", "mode"),
    "mode-id": ("projectmode:", "Note", "mode"),
    "delivery": ("urn:delivery:", "Delivery", "delivery_record"),
    "Proposal": ("urn:proposal:", "Proposal", "evidence"),
    "AssignmentLease": ("urn:lease:", "AssignmentLease", "assignment_id"),
    "AssignmentEffect": ("urn:effect:", "AssignmentEffect", "assignment_id"),
}
#: The engine keeps these for a stored query; their ids are read by a call.
QUERY = {
    "query": ("stored_query:", "Note", "query"),
    "query-head": ("stored_query_head:", "Note", "latest"),
    "query-result": ("stored_query_result:", "Note", "rows"),
}
#: These come from the source they were given in, and are one with a `proposal_id` only.
GIVEN = {
    "OwnerApproval": ("urn:approval:", "OwnerApproval", "proposal_id"),
    "Review": ("urn:review:", "Review", "proposal_id"),
    "Changeset": ("urn:changeset:", "Changeset", "proposal_id"),
    "Connector": ("urn:connector:", "Connector", "name"),
}
#: An administrator writes these.
SET = {
    "ConfigLayer": ("urn:layer:", "ConfigLayer", "settings"),
    "layer-id": ("config-layer:", "Note", "settings"),
    "SensitiveDetector": ("urn:detector:", "SensitiveDetector", "field_names"),
}
ALL = KEPT | GIVEN | SET | QUERY
#: A decision that no operation takes: a source tells of it, or its ingest computes it. Its
#: owner removes it, and writes beside what is decided.
DECIDED = {
    "OntologyProposal": ("urn:ontology:", "OntologyProposal", "proposal_id"),
    "PolicyCandidate": ("urn:candidate:", "PolicyCandidate", "candidate_set_digest"),
    "ApprovalRequest": ("urn:request:", "ApprovalRequest", "requestStatus"),
    "GateDecision": ("urn:gate:", "GateDecision", "gateOutcome"),
    "ActionRecord": ("urn:action:", "ActionRecord", "idempotencyKey"),
}
#: An RDF statement names a property by its IRI, so it makes no row with one of these
#: keys, and the id of a policy is no IRI, so no statement names it.
NOT_IN_RDF = {
    *("delivery", "policy-id", "Proposal", "AssignmentLease", "AssignmentEffect"),
    *GIVEN,
    *DECIDED,
}
#: The scheme of an IRI has no underscore, so no RDF statement parses that names one.
NO_IRI = set(QUERY)
SPEAKS_IRIS = WRITES_NO_STATE | {"rdf-remove", "sparql-delete-where", "sparql-modify"}


def _record(scene: Scene, kind: str) -> Target:
    prefix, label, field = (ALL | DECIDED)[kind]
    name = uuid.uuid4().hex
    return Target(scene.graph, f"<{prefix}{name}:main>", name, label, field)


def _is_refused(refusal: str, kind: str) -> None:
    why = "administrator" if kind in SET else "ingest of its source"
    why = "development lifecycle" if kind in KEPT else why
    why = "only the engine writes a stored query" if kind in QUERY else why
    why = "ingest that brings it in" if kind in DECIDED else why
    assert "ACCESS_DENIED" in refusal and why in refusal, refusal


@pytest.mark.parametrize(
    ("kind", "write"),
    [
        (kind, write)
        for kind in sorted(ALL | DECIDED)
        for write in sorted(CREATES | CREATES_ONLY)
        if not (kind in NOT_IN_RDF | NO_IRI and write in WRITES_NO_STATE)
    ],
)
def test_an_agent_creates_no_record_of_a_landing(
    scene: Scene, kind: str, write: str
) -> None:
    target, before = _record(scene, kind), scene.rows()
    run = (CREATES | CREATES_ONLY)[write]
    _is_refused(_refusal(lambda: run(scene.agent, target)), kind)
    assert scene.rows() == before


@pytest.mark.parametrize(
    ("kind", "write"),
    [
        (kind, write)
        for kind in sorted(ALL)
        for write in sorted(CREATES | CHANGES | MERGES | REMOVALS)
        if not (kind in {"policy-id"} | NO_IRI and write in SPEAKS_IRIS)
    ],
)
def test_not_even_its_owner_changes_a_record_of_a_landing(
    scene: Scene, kind: str, write: str
) -> None:
    target = _record(scene, kind)
    if target.field == "mode":
        # A project starts in the first state of its machine, whoever writes its record.
        target = replace(target, key="reference")
    row = {**labelled(target.label), target.field: target.key, "_owner": AGENT}
    text = {"text": "original", "http://example.org/text": "original"}
    scene.system.nodes.add(target.node, {**row, **text})
    before = scene.system.nodes.properties(target.node)
    run = (CREATES | CHANGES | MERGES | REMOVALS)[write]
    if write in ANSWER_LIKE_AN_ABSENT_ROW:
        assert _told(run(scene.agent, target)) == _told(
            run(scene.agent, _record(scene, kind))
        )
    else:
        _is_refused(_refusal(lambda: run(scene.agent, target)), kind)
    assert scene.system.nodes.properties(target.node) == before
    scene.system.nodes.remove(target.node)


def _branch_of(scene: Scene) -> tuple[dict[str, str], Any]:
    """A new branch of the agent, and what writes one mutation on it."""
    named = {"tenant": request_context()["tenant"], "graph": scene.graph}
    name = f"feature/{uuid.uuid4().hex[:8]}"
    send(scene.agent, "CreateBranch", {**named, "name": name})
    # The branch is a graph of its own, with grants of its own.
    key = "/".join(f"{len(part)}:{part}" for part in (*named.values(), name))
    own = f"{scene.graph}~branch~{hashlib.sha256(key.encode()).hexdigest()[:16]}"
    for action in ("Read", "Write"):
        scene.system.rbac.add_grant(
            f"graph-access:{scene.graph}", {"Graph": own}, action
        )

    def write(method: str, **params: Any) -> None:
        mutation = {"method": method, "params": params}
        send(
            scene.agent, "BranchWrite", {**named, "branch": name, "mutation": mutation}
        )

    return {**named, "source": name, "target": "main"}, write


def test_a_merge_names_the_decisions_an_administrator_has_to_merge(
    scene: Scene,
) -> None:
    """On a branch the rows of its graph are absent, so the merge is what is refused."""
    node, held, seen, unseen = (
        f"urn:{name}:{uuid.uuid4().hex}" for name in ("note", "held", "gate", "unseen")
    )
    shared = {"_shared_scope": "org"}
    gate = {**labelled("GateDecision"), "gateOutcome": "reject"}
    scene.system.nodes.add(held, {**labelled("Memory"), "legal_hold": True, **shared})
    scene.system.nodes.add(seen, {**gate, **shared})
    scene.system.nodes.add(unseen, gate)
    kept = [scene.system.nodes.properties(name) for name in (held, seen, unseen)]
    merge, write = _branch_of(scene)
    row = msgpack.packb(labelled("Note"))
    write("AddNode", node_id=node, properties_msgpack=row)
    write("RemoveNode", node_id=held)
    write("AddNode", node_id=seen, properties_msgpack=row)

    refusal = _refusal(lambda: send(scene.agent, "BranchMerge", merge))
    assert "ACCESS_DENIED" in refusal
    assert "An administrator merges this branch" in refusal, refusal
    named = refusal.split("An administrator merges")[1]
    assert held in named and seen in named
    assert node not in named
    # A row that is not shown to the caller is told as one that is absent.
    write("AddNode", node_id=unseen, properties_msgpack=row)
    refusal = _refusal(lambda: send(scene.agent, "BranchMerge", merge))
    assert f"node '{unseen}' does not exist" in refusal
    assert held not in refusal and seen not in refusal
    # Nothing of the branch is in the graph.
    assert not scene.system.nodes.has(node)
    after = [scene.system.nodes.properties(name) for name in (held, seen, unseen)]
    assert after == kept
    for name in (held, seen, unseen):
        scene.system.nodes.remove(name)


@pytest.mark.parametrize("place", ["legal_hold", "metadata"])
def test_not_even_its_owner_lifts_a_legal_hold(scene: Scene, place: str) -> None:
    hold = {"legal_hold": True}
    hold = {"metadata": hold} if place == "metadata" else hold
    for write in sorted(REMOVALS | {"node-add": CREATES["node-add"]}):
        name = uuid.uuid4().hex
        target = Target(scene.graph, f"<urn:held:{name}>", name)
        row = {**labelled("Note"), "key": name, "_owner": AGENT, **hold}
        text = {"text": "original", "http://example.org/text": "original"}
        scene.system.nodes.add(target.node, {**row, **text})
        before = scene.system.nodes.properties(target.node)
        run = (REMOVALS | CREATES)[write]
        if write in ANSWER_LIKE_AN_ABSENT_ROW:
            run(scene.agent, target)
        else:
            refusal = _refusal(lambda r=run, t=target: r(scene.agent, t))
            assert "ACCESS_DENIED" in refusal and "legal hold" in refusal, write
        assert scene.system.nodes.properties(target.node) == before, write
        scene.system.nodes.remove(target.node)


def test_a_review_of_another_trade_is_an_ordinary_row(scene: Scene) -> None:
    for label, field in (("Review", "proposal_id"), ("Delivery", "delivery_record")):
        node = f"<urn:shop:{uuid.uuid4().hex}>"
        write = scene.agent.nodes.compare_and_set
        scene.agent.nodes.add(node, {**labelled(label), "text": "five stars"})
        assert write(node, {}, {"text": "four stars"})
        # It does not become a record of a landing either.
        refusal = _refusal(lambda n=node, f=field, w=write: w(n, {}, {f: "1"}))
        assert "ACCESS_DENIED" in refusal
        scene.agent.nodes.remove(node)


def test_the_operation_that_keeps_a_policy_writes_it(scene: Scene) -> None:
    repo = f"repo-{uuid.uuid4().hex[:8]}"
    node = f"landing_policy:{repo}:main"

    def put(gates: list[str]) -> None:
        policy = {"repo": repo, "branch": "main", "required_gates": gates}
        request = {"request": {"policy": policy}}
        send(scene.agent, "LandingPolicyPut", request)

    put(["unit"])
    refusal = _refusal(lambda: scene.agent.nodes.remove(node))
    _is_refused(refusal, "LandingPolicy")
    # To ask for less still needs the approval of an operator.
    assert "LANDING_POLICY_APPROVAL_REQUIRED" in _refusal(lambda: put([]))
    put(["lint", "unit"])
    stored = json.loads(scene.system.nodes.properties(node)["policy_record"])
    assert stored["required_gates"] == ["lint", "unit"]


def _approval(approver: str) -> dict[str, object]:
    return {"approver": approver, "approved_at_ms": 1, "reason": "it is needed"}


def test_the_approver_of_a_change_is_its_caller(scene: Scene) -> None:
    """No body names another approver, and no agent approves its own change."""
    repo = f"repo-{uuid.uuid4().hex[:8]}"
    policy = {"repo": repo, "branch": "main", "required_gates": ["unit"]}
    opens = {"policy": {**policy, "approval_source": AGENT}}
    mode = {"project": repo, "mode": "evolving"}
    asked = (
        ("LandingPolicyPut", opens, "LANDING_POLICY_APPROVAL_REQUIRED"),
        ("ProjectModeSet", mode, "MODE_APPROVAL_REQUIRED"),
    )
    for method, body, code in asked:
        for approver in ("operator", TEST_AGENT_ID, AGENT):
            request = {"request": {**body, "approval": _approval(approver)}}
            refusal = _refusal(lambda m=method, r=request: send(scene.agent, m, r))
            assert code in refusal, (method, approver, refusal)
        # The first policy that names a source of approvals asks for one too.
        assert code in _refusal(
            lambda m=method, b=body: send(scene.agent, m, {"request": b})
        )
        request = {"request": {**body, "approval": _approval("operator")}}
        assert code in _refusal(lambda m=method, r=request: send(scene.system, m, r))
        request["request"]["approval"] = _approval(TEST_AGENT_ID)
        send(scene.system, method, request)
    stored = scene.system.nodes.properties(f"landing_policy:{repo}:main")
    assert stored["approver"] == TEST_AGENT_ID and stored["approved_at_ms"] > 1


def _proposed(scene: Scene) -> dict[str, Any]:
    """A proposal that cites a stored fact, in a project that takes proposals."""
    project = f"project-{uuid.uuid4().hex[:8]}"
    mode = {"request": {"project": project, "mode": "development"}}
    send(scene.system, "ProjectModeSet", mode)
    fact = f"fact:{project}"
    scene.system.nodes.add(fact, {"type": "CodeFact", "_shared_scope": "org"})
    digest = content_digest(scene.system.nodes.properties(fact))
    cited = {"kind": "code_graph_fact", "record_id": fact, "digest": digest}
    return {
        **{"project": project, "kind": "row_add", "target": "ROW-1"},
        **{"statement": "Add the row.", "evidence": [cited]},
    }


def _proposal_id(proposal: dict[str, Any]) -> str:
    names = ("project", "kind", "target", "statement")
    key = "|".join(proposal[name] for name in names)
    return f"proposal:{hashlib.sha256(key.encode()).hexdigest()[:32]}"


def test_no_row_lends_a_proposal_its_state(scene: Scene) -> None:
    """Its id can be computed, so a row may stand there before the proposal does."""
    refused = "ACCESS_DENIED: only an event of ProposalMachine"
    for client in (scene.agent, scene.system):
        proposal = _proposed(scene)
        node = _proposal_id(proposal)
        row = {"type": "Proposal", "status": "approved", "project": proposal["project"]}
        assert refused in _refusal(lambda c=client, n=node, r=row: c.nodes.add(n, r))
        # Another trade may have such an id; its row lends no state either.
        client.nodes.add(node, {**row, "type": "Card", "_shared_scope": "org"})
        put = send(scene.system, "ProposalPut", {"proposal": proposal})
        assert put["node_id"] == node
        assert scene.system.nodes.properties(node)["status"] == "proposed"
        decision = {"id": node, "decision": "approve", "reason": "it holds"}
        wrong = {"request": {**decision, "reviewer": "operator"}}
        told = _refusal(lambda w=wrong: send(scene.system, "ProposalDecide", w))
        assert "INVALID_ARGUMENT" in told, told
        for reviewer in (AGENT, TEST_AGENT_ID):
            own = {"request": {**decision, "reviewer": reviewer}}
            assert _refusal(lambda o=own: send(scene.agent, "ProposalDecide", o))
        assert scene.system.nodes.properties(node)["status"] == "proposed"
        decided = {"request": {**decision, "reviewer": TEST_AGENT_ID}}
        send(scene.system, "ProposalDecide", decided)
        stored = scene.system.nodes.properties(node)
        assert (stored["status"], stored["reviewer"]) == ("approved", TEST_AGENT_ID)
        # Brought again, it keeps its place in review.
        send(scene.system, "ProposalPut", {"proposal": proposal})
        assert scene.system.nodes.properties(node)["status"] == "approved"


#: The records with a state: a label, what makes a row the record, the field and a state
#: no record starts in.
STATES = {
    "Proposal": ({"evidence": "[]", "project": "p"}, "status", "proposed", "approved"),
    "ProjectMode": ({}, "mode", "reference", "evolving"),
}


@pytest.mark.parametrize("kind", sorted(STATES))
def test_nobody_writes_the_state_of_a_record_past_its_machine(
    scene: Scene, kind: str
) -> None:
    marks, field, first, later = STATES[kind]
    nodes, node = scene.system.nodes, f"urn:state:{uuid.uuid4().hex}"
    row = {**labelled(kind), **marks}
    told = f"ACCESS_DENIED: only an event of {kind}Machine"
    with pytest.raises(Exception, match=told):
        nodes.add(node, {**row, field: later})
    assert not nodes.has(node)
    nodes.add(node, {**row, field: first})

    def staged() -> None:
        txn = send(scene.system, "BeginTxn", {"graph": None, "isolation": None})
        txn = txn["txn_id"] if isinstance(txn, dict) else txn
        properties = msgpack.packb({**row, field: later})
        write = {"node_id": node, "properties_msgpack": properties, "graph": None}
        send(scene.system, "TxnAddNode", {"txn_id": txn, **write})
        send(scene.system, "Commit", {"txn_id": txn, "idempotency_key": None})

    statement = f"UPDATE nodes SET {field} = '{later}' WHERE id = '{node}'"
    for write in (
        lambda: nodes.add(node, {**row, field: later}),
        lambda: nodes.compare_and_set(node, {}, {field: later}),
        staged,
        lambda: send(scene.system, "Sql", {"query": statement, "params_msgpack": b""}),
    ):
        with pytest.raises(Exception, match=told):
            write()
        assert nodes.properties(node)[field] == first
    assert nodes.compare_and_set(node, {}, {"note": "seen"})
    nodes.remove(node)

    # The second write of one envelope is judged on the row the first one leaves.
    new = {"node_id": node, "properties_msgpack": msgpack.packb({**row, field: first})}
    moves = {
        "node_id": node,
        "conditions_msgpack": msgpack.packb({}),
        "updates_msgpack": msgpack.packb({field: later}),
    }
    both = (("AddNode", new), ("CompareAndSetNodeFields", moves))
    with pytest.raises(Exception, match=told):
        scene.system.changes.apply(envelope(scene.graph, *both))
    assert not nodes.has(node)


def test_an_agent_makes_up_no_verdict_of_a_gate(scene: Scene) -> None:
    node = f"gate_verdict:{'a' * 64}:unit"
    row = {**labelled("GateVerdict"), "verdict_record": "{}", "verdict_seal": "b" * 64}
    refusal = _refusal(lambda: scene.agent.nodes.add(node, row))
    _is_refused(refusal, "LandingPolicy")
    assert not scene.system.nodes.has(node)


def test_a_person_writes_the_own_layer_of_settings_only(scene: Scene) -> None:
    own = "principal:sha256:" + hashlib.sha256(AGENT.encode()).hexdigest()
    tenant = f"tenant-{uuid.uuid4().hex[:8]}"

    def layer(kind: str, scope: str) -> tuple[str, dict[str, str]]:
        node = f"config-layer:{len(tenant)}:{tenant}:{kind}:{scope}"
        row = {**labelled("ConfigLayer"), "layer": kind, "scope": scope}
        return node, {**row, "settings": "{}"}

    node, row = layer("user", own)
    scene.agent.nodes.add(node, row)
    assert scene.agent.nodes.compare_and_set(node, {}, {"settings": '{"a": 1}'})
    for change in ({"layer": "company"}, {"scope": "another"}):
        refusal = _refusal(
            lambda c=change: scene.agent.nodes.compare_and_set(node, {}, c)
        )
        _is_refused(refusal, "ConfigLayer")
    scene.agent.nodes.remove(node)
    for kind, scope in (("company", ""), ("team", "a"), ("user", "another")):
        node, row = layer(kind, scope)
        refusal = _refusal(lambda n=node, r=row: scene.agent.nodes.add(n, r))
        _is_refused(refusal, "ConfigLayer")
        scene.system.nodes.add(node, {**row, "_shared_scope": "org"})
        refusal = _refusal(lambda n=node: scene.agent.nodes.remove(n))
        _is_refused(refusal, "ConfigLayer")
        scene.system.nodes.remove(node)


@pytest.mark.parametrize("write", sorted(SPEAKS_IRIS))
def test_the_id_of_a_policy_is_no_iri_of_a_statement(scene: Scene, write: str) -> None:
    target, before = _record(scene, "policy-id"), scene.rows()
    run = (CREATES | CHANGES | MERGES | REMOVALS)[write]
    refusal = _refusal(lambda: run(scene.agent, target))
    assert "INVALID_ARGUMENT" in refusal or "RDF_PARSE_FAILED" in refusal, refusal
    assert scene.rows() == before


#: Whose names a statement can use: those of the engine, of anybody, and none.
NAMES = (
    "https://knuckles-team.github.io/ontology/core#",
    "http://example.org/",
    "urn:",
)
#: What a statement never makes: a label, and the key without which no row is that one.
RECORDS = {
    **{kind: (ALL | DECIDED)[kind][1:] for kind in NOT_IN_RDF - {"policy-id"}},
    "change-request": ("CatalogChangeRequest", "request_id"),
    "term": ("CatalogGlossaryTerm", "record"),
    "policy-source": ("PolicySourceBinding", "policy_iri"),
}


@pytest.mark.parametrize("kind", sorted(RECORDS))
@pytest.mark.parametrize("write", ["rdf-add", "sparql-insert", "transaction-axiom"])
def test_a_statement_makes_no_record_that_somebody_acts_on(
    scene: Scene, kind: str, write: str
) -> None:
    """It names a property by its IRI, so the key that makes the record stays absent."""
    label, field = RECORDS[kind]
    target = Target(scene.graph, "", "said", label, field)
    for name in NAMES:
        node = f"<urn:said:{uuid.uuid4().hex}>"
        said = (
            f'{node} <{name}{field}> "said" .\n{node} <{RDF_TYPE}> <{name}{label}> .\n'
        )
        try:
            if write == "rdf-add":
                scene.agent.rdf.add_triples(ntriples=said)
            elif write == "sparql-insert":
                scene.agent.apply_mutation(UPDATE, f"INSERT DATA {{ {said} }}")
            else:
                _transaction(
                    scene.agent,
                    target,
                    lambda txn, tid, text=said: txn.axiom(tid, text, graph=scene.graph),
                )
        except EngineResponseError as refused:
            # A connector is known by its label alone, and some labels have a shape.
            known = "ACCESS_DENIED" if kind == "Connector" else "SHACL_VIOLATION"
            assert known in str(refused), (name, refused)
            assert not scene.system.nodes.has(node)
            continue
        stored = scene.system.nodes.properties(node)
        assert "said" in str(stored) and field not in stored, (name, stored)
        scene.agent.nodes.remove(node)
