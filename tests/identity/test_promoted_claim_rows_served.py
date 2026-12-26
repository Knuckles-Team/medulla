"""A promoted classification claim binds a query policy to a column, so only its review
writes one, by whatever way a row is written (MEDULLA-FEDERATED-QUERY-R706.7)."""

from __future__ import annotations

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
)
from .test_governance_record_paths_served import (
    AGENT,
    ANSWER_LIKE_AN_ABSENT_ROW,
    Scene,
    _refusal,
    _told,
    scene,
)

__all__ = ["scene"]
pytestmark = pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.7")

CLAIM = "ClassificationClaim"
#: An RDF statement names a property by its IRI, so it writes no `state` of a claim.
WRITES_NO_STATE = frozenset(
    {
        "envelope-triples",
        "graph-store-merge",
        "rdf-add",
        "rdf-staged",
        "sparql-insert",
        "transaction-axiom",
        "transaction-construct",
        "transaction-graphql",
    }
)


def _claim(scene: Scene) -> Target:
    return Target(
        scene.graph, f"<urn:claim:{uuid.uuid4().hex}>", "promoted", CLAIM, "state"
    )


@pytest.mark.parametrize(
    "write", sorted((CREATES | CREATES_ONLY).keys() - WRITES_NO_STATE)
)
def test_an_agent_writes_no_promoted_claim(scene: Scene, write: str) -> None:
    target, before = _claim(scene), scene.rows()
    refusal = _refusal(lambda: (CREATES | CREATES_ONLY)[write](scene.agent, target))
    assert "ACCESS_DENIED" in refusal and "review" in refusal
    assert scene.rows() == before


@pytest.mark.parametrize(
    "write", sorted(CREATES | CHANGES | MERGES | REMOVALS | {"promote": None})
)
def test_the_owner_of_a_promoted_claim_changes_and_removes_it_not(
    scene: Scene, write: str
) -> None:
    target = _claim(scene)
    row = {**labelled(CLAIM), "text": "original", "http://example.org/text": "original"}
    if write == "promote":
        scene.agent.nodes.add(target.node, {**row, "state": "proposed"})
        refusal = _refusal(
            lambda: scene.agent.nodes.compare_and_set(
                target.node, {}, {"state": "promoted"}
            )
        )
    else:
        scene.system.nodes.add(
            target.node, {**row, "state": "promoted", "_owner": AGENT}
        )
        before = scene.system.nodes.properties(target.node)
        assert scene.agent.nodes.properties(target.node)["state"] == "promoted"
        run = (CREATES | CHANGES | MERGES | REMOVALS)[write]
        if write in ANSWER_LIKE_AN_ABSENT_ROW:
            told = _told(run(scene.agent, target))
            assert told == _told(run(scene.agent, _claim(scene)))
            assert scene.system.nodes.properties(target.node) == before
            return
        refusal = _refusal(lambda: run(scene.agent, target))
        assert scene.system.nodes.properties(target.node) == before
    assert "ACCESS_DENIED" in refusal and "review" in refusal, refusal
    scene.system.nodes.remove(target.node)


def test_an_agent_proposes_changes_and_removes_its_own_proposal(scene: Scene) -> None:
    target = _claim(scene)
    scene.agent.nodes.add(target.node, {**labelled(CLAIM), "state": "proposed"})
    assert scene.agent.nodes.compare_and_set(target.node, {}, {"text": "new"})
    scene.agent.nodes.remove(target.node)
    assert not scene.system.nodes.has(target.node)
