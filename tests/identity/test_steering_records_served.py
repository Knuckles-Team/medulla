"""The records a landing is decided from are written by the operation that keeps them,
or by the ingest of their source, by whatever way a row is written
(MEDULLA-IDENTITY-R760.24). A layer of settings and a detector of sensitive data are
written by an administrator, and the own layer by its person
(MEDULLA-IDENTITY-R760.25)."""

from __future__ import annotations

import hashlib
import json
import uuid

import pytest

from ._write_paths import (
    CHANGES,
    CREATES,
    CREATES_ONLY,
    MERGES,
    REMOVALS,
    Target,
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
pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R760.24", "MEDULLA-IDENTITY-R760.25")

#: The operations of the development lifecycle keep these; an id alone names one too.
KEPT = {
    "LandingPolicy": ("urn:landing:", "LandingPolicy", "policy_record"),
    "policy-id": ("landing_policy:", "Note", "policy_record"),
    "ProjectMode": ("urn:mode:", "ProjectMode", "mode"),
    "mode-id": ("projectmode:", "Note", "mode"),
    "delivery": ("urn:delivery:", "Delivery", "delivery_record"),
}
#: These come from the source they were given in, and are one with a `proposal_id` only.
GIVEN = {
    "OwnerApproval": ("urn:approval:", "OwnerApproval", "proposal_id"),
    "Review": ("urn:review:", "Review", "proposal_id"),
}
#: An administrator writes these.
SET = {
    "ConfigLayer": ("urn:layer:", "ConfigLayer", "settings"),
    "layer-id": ("config-layer:", "Note", "settings"),
    "SensitiveDetector": ("urn:detector:", "SensitiveDetector", "field_names"),
}
ALL = KEPT | GIVEN | SET
#: An RDF statement names a property by its IRI, so it makes no row with one of these
#: keys, and the id of a policy is no IRI, so no statement names it.
NOT_IN_RDF = {"delivery", "policy-id", *GIVEN}
SPEAKS_IRIS = WRITES_NO_STATE | {"rdf-remove", "sparql-delete-where", "sparql-modify"}


def _record(scene: Scene, kind: str) -> Target:
    prefix, label, field = ALL[kind]
    name = uuid.uuid4().hex
    return Target(scene.graph, f"<{prefix}{name}:main>", name, label, field)


def _is_refused(refusal: str, kind: str) -> None:
    why = "administrator" if kind in SET else "ingest of its source"
    why = "development lifecycle" if kind in KEPT else why
    assert "ACCESS_DENIED" in refusal and why in refusal, refusal


@pytest.mark.parametrize(
    ("kind", "write"),
    [
        (kind, write)
        for kind in sorted(ALL)
        for write in sorted(CREATES | CREATES_ONLY)
        if not (kind in NOT_IN_RDF and write in WRITES_NO_STATE)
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
        if not (kind == "policy-id" and write in SPEAKS_IRIS)
    ],
)
def test_not_even_its_owner_changes_a_record_of_a_landing(
    scene: Scene, kind: str, write: str
) -> None:
    target = _record(scene, kind)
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
