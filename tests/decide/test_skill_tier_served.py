"""MEDULLA-DECISION-ENGINE-R714.6 served skill tiers.

L4: every call goes through the running engine over the wire client. A skill is
promoted through the ``promotion`` ``Decide`` question on paired rollouts published as
a ``RolloutSet`` (``learn`` write ``record_rollouts``); each winning record is committed
and the champion pointer moved, which stores the tier it carries.

* ``Domain`` needs a reviewer from the owning team: an approver outside the team is
  refused ``TIER_REVIEW_MISSING``, a member is admitted.
* ``Core`` needs the platform team and a healthy suite report of enough cases. The
  report is written by the served ``skill_eval`` job: a suite of 5 cases is refused
  ``PROMOTION_EVAL_TOO_SMALL``, a suite of 20 admits the promotion.
* ``AlwaysOn`` is admitted and sealed with its ``tier:always_on=<n>/100`` premise.
* A served ``load_set`` question for a persona lists the always-on skills first, then
  the persona's skills with the tiers they hold.

The count boundary of 99 and 100 always-on skills needs a tenant with a known number
of them; it is proven at L3 by
``crates/medulla-h-decide-served-tests/src/decide/stat_tests/skill_tier_tests.rs``.
"""

from __future__ import annotations

import asyncio
import json
import os
import re
import sys
import time
import uuid
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "typed_packs"))

import pytest
from _commons_generation import (
    DIM,
    establish_commons_generation,
    publish_schema,
)
from _commons_generation import (
    connect as commons_connect,
)
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    person_session,
    request_context,
)
from ontology_pack_support import import_entries

from medulla import ConnectorPackEntryContent
from medulla import decision_client as dc
from medulla.client import EngineResponseError, MedullaClient, SyncMedullaClient
from medulla.generated.connector_pack import PackAnnotations, PackEntryKind

TRAJECTORY = [{"kind": "tool", "name": "search"}]
ROLLOUTS = 60
GAIN_PPM = 150_000


def _subject(skill: str, tier: str | None) -> dict[str, Any]:
    subject: dict[str, Any] = {"kind": "skill", "skill_ref": skill}
    if tier is not None:
        subject["tier"] = tier
    return subject


def _rollouts(skill: str, challenger: str, champion: str) -> dict[str, Any]:
    return dc.rollout_set(
        skill,
        challenger,
        champion,
        (
            {
                "seed": index % 3,
                "task_id": f"task-{index}",
                "challenger_score_ppm": 600_000 + GAIN_PPM,
                "champion_score_ppm": 600_000,
                "trace_ref": f"trace-{index}",
            }
            for index in range(ROLLOUTS)
        ),
    )


def _review(
    tier: str, team: str, approver: str, *, member: bool = True
) -> dict[str, Any]:
    """``member``: whether an administrator registered the approver in the team."""
    teams = [team] if member else []
    review = {"tier": tier, "reviewer_team": team}
    return {**review, "approver": approver, "teams": teams}


def _approved(
    review: dict[str, Any], skill: str, revision: str, receipt: str
) -> dict[str, Any]:
    """``review`` with the approval its approver records in a session of their own."""
    named = {key: review[key] for key in ("tier", "reviewer_team")}
    person = person_session(review["approver"], *review["teams"])
    try:
        subject = {
            "approves": "skill_tier",
            "skill_ref": skill,
            "tier": review["tier"],
            "revision": revision,
            "receipt_digest": receipt,
        }
        op = {"op": "approve", "tenant_id": TEST_TENANT, "subject": subject}
        approval = person._send("DecisionLog", {"op": op})
    finally:
        person.close()
    assert approval["reviewer_principal"] == review["approver"], approval
    return {**named, "approval_ref": approval["approval_ref"]}


def _suite(skill: str, cases: int) -> list[dict[str, Any]]:
    suite = []
    for index in range(cases):
        kind = (
            "golden"
            if index == 0
            else "real_prompt"
            if index < cases - 3 or cases < 20
            else "author_judged"
        )
        suite.append(
            {
                "case_id": f"{skill}-case-{index}",
                "skill_ref": skill,
                "kind": kind,
                "input_digest": f"in-{index}",
                "expected_digest": f"out-{index}",
                "expected_trajectory": TRAJECTORY if kind == "real_prompt" else [],
                "source": "authored",
            }
        )
    return suite


def _eval_request(skill: str, cases: int, failing: int) -> dict[str, Any]:
    suite = _suite(skill, cases)
    runs = []
    for index, case in enumerate(suite):
        ok = index >= failing
        runs.append(
            {
                "case_id": case["case_id"],
                "actual_digest": f"out-{index}" if ok else "wrong",
                "actual_trajectory": TRAJECTORY if ok else [],
                "judged_passed": ok,
                "attestation": {
                    "sandbox_digest": "sandbox",
                    "env_digest": "env",
                    "host_paths_read": 0,
                },
                "run_trace_id": f"trace-{index}",
            }
        )
    return {
        "tenant_id": TEST_TENANT,
        "skill_ref": skill,
        "cases": suite,
        "runs": runs,
        "calibration": {
            "judge_ref": "judge-1",
            "annotated_set_ref": "set-1",
            "kappa_ppm": 700_000,
            "n": 60,
        },
        "known_tools": ["search"],
    }


def _node(node_id: str, node_type: str) -> dict[str, Any]:
    return {"op": "upsert_node", "id": node_id, "properties": {"type": node_type}}


def _edge(source: str, target: str, relationship: str) -> dict[str, Any]:
    return {
        "op": "upsert_edge",
        "source": source,
        "target": target,
        "properties": {"relationship": relationship},
    }


class _Journey:
    def __init__(
        self,
        decisions: dc.DecisionClient,
        schema: dict[str, Any],
        graph: str,
    ) -> None:
        self.decisions = decisions
        self.schema = schema
        self.graph = graph

    async def ask(
        self,
        skill: str,
        tier: str,
        challenger: str,
        champion: str,
        review: dict[str, Any] | None,
    ) -> dict[str, Any]:
        recorded = await self.decisions.log(
            dc.record_rollouts_op(TEST_TENANT, _rollouts(skill, challenger, champion))
        )
        if review and "approver" in review:
            receipt = recorded["receipt_digest"]
            review = await asyncio.to_thread(
                _approved, review, skill, challenger, receipt
            )
        request = dc.promotion_request(
            TEST_TENANT,
            f"tier-{uuid.uuid4().hex[:8]}",
            _subject(skill, tier),
            recorded["receipt_digest"],
            challenger,
            self.schema,
            graph=self.graph,
            tier_review=review,
        )
        return (await self.decisions.decide(request))["records"][0]

    async def promote(
        self,
        skill: str,
        tier: str,
        challenger: str,
        champion: str,
        review: dict[str, Any],
    ) -> dict[str, Any]:
        record = await self.ask(skill, tier, challenger, champion, review)
        assert record["outcome"]["outcome"] != "abstained", record["outcome"]
        await self.decisions.log(dc.commit_op(record))
        moved = await self.decisions.log(
            dc.activate_champion_op(
                TEST_TENANT, _subject(skill, None), challenger, record["record_id"]
            )
        )
        assert moved["recorded"] == "pointer", moved
        return record


def _facts(record: dict[str, Any]) -> str:
    return json.dumps(record["premises"])


async def _journey(prefix: str) -> dict[str, Any]:
    context = request_context()
    admin = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"], verified_context=context
    )
    graph = f"tier-{prefix}"
    try:
        schema = await publish_schema(admin)
        await admin.tenants.create(graph)
    finally:
        await admin.close()
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=context,
        graph_name=graph,
    )
    try:
        decisions = dc.DecisionClient(client=client)
        journey = _Journey(decisions, schema, graph)
        domain_skill = f"skill:{prefix}-greet@1"
        core_skill = f"skill:{prefix}-refund@1"
        always_on_skill = f"skill:{prefix}-triage@3"
        ana, root, stranger = (
            f"principal:{prefix}-{n}" for n in ("ana", "root", "eve")
        )
        # The platform team is the engine's constant id (`PLATFORM_TEAM`).
        support = f"team:{prefix}-support"
        platform = "platform"
        persona = f"persona:{prefix}-support"
        await client.lifecycle.batch_update(
            [
                *(_node(node, "Entity") for node in (ana, root, stranger, support)),
                _node(persona, "Persona"),
                *(
                    _node(s, "Skill")
                    for s in (domain_skill, core_skill, always_on_skill)
                ),
                # A row of a graph makes a member of nothing.
                _edge(stranger, support, "memberOf"),
                _edge(persona, domain_skill, "includes"),
                _edge(persona, core_skill, "includes"),
            ]
        )

        out: dict[str, Any] = {}

        # Domain: an approver outside the team lacks the receipt; a member qualifies.
        outsider = await journey.ask(
            domain_skill,
            "domain",
            "revision:one",
            "revision:zero",
            _review("domain", support, stranger, member=False),
        )
        out["outsider"] = json.dumps(outsider["outcome"])
        out["domain"] = await journey.promote(
            domain_skill,
            "domain",
            "revision:one",
            "revision:zero",
            _review("domain", support, ana),
        )

        # Core: no suite report, then 5 cases, then 20 healthy ones.
        core_review = _review("core", platform, root)
        out["no_report"] = json.dumps(
            (
                await journey.ask(
                    core_skill, "core", "revision:one", "revision:zero", core_review
                )
            )["outcome"]
        )
        await decisions.skill_eval(_eval_request(core_skill, 5, 1))
        out["small"] = json.dumps(
            (
                await journey.ask(
                    core_skill, "core", "revision:one", "revision:zero", core_review
                )
            )["outcome"]
        )
        report = await decisions.skill_eval(_eval_request(core_skill, 20, 4))
        out["report"] = report["report"]
        out["core"] = await journey.promote(
            core_skill, "core", "revision:one", "revision:zero", core_review
        )

        # AlwaysOn: the gate admits it only for a revision that already holds
        # Core, so always_on_skill climbs through Core first — its own healthy
        # suite report, then the Core promotion, then AlwaysOn (the one-skill
        # climb the L3 proof runs, over the wire).
        await decisions.skill_eval(_eval_request(always_on_skill, 20, 4))
        out["always_on_core"] = await journey.promote(
            always_on_skill,
            "core",
            "revision:one",
            "revision:zero",
            _review("core", platform, root),
        )
        out["always_on"] = await journey.promote(
            always_on_skill,
            "always_on",
            "revision:one",
            "revision:zero",
            _review("always_on", platform, root),
        )

        # The load set of the persona: the always-on skills first.
        # A load set ranks by the job embedding (R715): the commons generation
        # names the space the embedding is read in.
        # The generation cycle runs on the engine's default graph, not the
        # journey's own graph.
        commons = await commons_connect()
        try:
            space = await establish_commons_generation(commons)
        finally:
            await commons.close()
        question = {
            "job_text": "look up an order and close the ticket",
            "job_embedding": [1.0] + [0.0] * (DIM - 1),
            "embedding_version": space["space_digest"],
            "max_tools": 64,
            "max_agents": 1,
            "graph": graph,
            "persona": persona,
        }
        # The load set fills from the designation index, and an index with no
        # visible component abstains (LOAD_SET_NO_DESIGNATED_COMPONENT, R176.4):
        # the job needs one tool in the library before the persona's skills are
        # listed beside it. The pack is imported through the one import path and
        # the feed indexes it asynchronously.
        connector = f"tier-pack-{prefix}"
        imported = await import_entries(
            client,
            connector,
            [
                ConnectorPackEntryContent(
                    kind=PackEntryKind.TOOL,
                    uri=f"tool://{connector}/lookup_order",
                    name="lookup_order",
                    media_type="application/json",
                    body=json.dumps(
                        {
                            "name": "lookup_order",
                            "description": "look up an order and close the ticket",
                        }
                    ).encode(),
                    input_schema=b'{"properties":{"q":{"type":"string"}},"type":"object"}',
                    annotations=PackAnnotations(provides=["cap:order-lookup"]),
                )
            ],
        )
        assert imported["result"] == "imported", imported
        request = dc.load_set_request(
            TEST_TENANT, f"tier-load-{prefix}", question, schema
        )
        deadline = time.monotonic() + 240
        while True:
            try:
                loaded = (await decisions.decide(request))["records"][0]
            except EngineResponseError as error:  # the feed has not indexed yet
                assert time.monotonic() < deadline, error
            else:
                if "answer" in loaded:
                    break
                assert time.monotonic() < deadline, loaded["outcome"]
            await asyncio.sleep(0.5)
        out["tiered"] = [
            (entry["skill_ref"], entry.get("tier"))
            for entry in loaded["answer"]["value"]["tiered_skills"]
        ]
        out["load_facts"] = _facts(loaded)
        out["skills"] = {
            "domain": domain_skill,
            "core": core_skill,
            "always_on": always_on_skill,
        }
        return out
    finally:
        await client.close()


# spec: MEDULLA-DECISION-ENGINE-R714
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R714.6")
def test_a_skill_climbs_tiers_and_the_load_set_follows(clean_graph) -> None:
    # spec: MEDULLA-DECISION-ENGINE-R714.6
    out = asyncio.run(_journey(uuid.uuid4().hex[:8]))
    skills = out["skills"]

    assert "TIER_REVIEW_MISSING" in out["outsider"], out["outsider"]
    assert "tier:target=domain" in _facts(out["domain"])

    assert "TIER_REVIEW_MISSING" in out["no_report"], out["no_report"]
    assert "PROMOTION_EVAL_TOO_SMALL" in out["small"], out["small"]
    assert out["report"]["band"] == "healthy", out["report"]
    assert out["report"]["case_count"] == 20, out["report"]
    assert "tier:target=core" in _facts(out["core"])
    assert "tier:target=core" in _facts(out["always_on_core"])

    assert "tier:target=always_on" in _facts(out["always_on"])
    sealed = re.search(r"tier:always_on=(\d+)/100", _facts(out["always_on"]))
    assert sealed is not None, _facts(out["always_on"])

    tiered = out["tiered"]
    refs = [ref for ref, _ in tiered]
    held = dict(tiered)
    assert held[skills["always_on"]] == "always_on", tiered
    assert held[skills["domain"]] == "domain", tiered
    assert held[skills["core"]] == "core", tiered
    first_other = min(refs.index(skills["domain"]), refs.index(skills["core"]))
    assert all(tier == "always_on" for _, tier in tiered[:first_other]), tiered
    assert refs.index(skills["always_on"]) < first_other, tiered
    assert re.search(r"tier:always_on=\d+/100", out["load_facts"]), out["load_facts"]


async def _review_journey(prefix: str) -> dict[str, Any]:
    """A person reviews: the reviewer is the verified caller (MEDULLA-IDENTITY-R739)."""
    admin_context = request_context()
    person = f"reviewer-{prefix}"
    # A person: the principal is its own effective agent, with no delegation.
    person_context = request_context(agent_id=person, principal=person)
    admin = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"], verified_context=admin_context
    )
    graph, support = f"review-{prefix}", f"team:{prefix}-support"
    try:
        schema = await publish_schema(admin)
        await admin.tenants.create(graph)
    finally:
        await admin.close()
    # A person is a verified caller like any other: under a provisioned identity
    # policy an unregistered caller is denied every graph, so register the
    # person through the System identity before they write. Two roles, the
    # suite's established second-principal mechanism (the pack importer's):
    # `graph-access:<graph>` reads and writes the review graph, and a `suite:`
    # role carries the RBAC Admin grant the journey's closing champion-pointer
    # move needs — a Govern act (`admin:decision-head`) that a non-System
    # identity holds through that grant. Registration is an isolation grant,
    # not a change of who the caller is: the claims still name the person as
    # their own principal with no delegation, so R739 still binds the reviewer
    # to the caller and the engine still reads the person's graph role from it.
    system = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        graph_role = f"graph-access:{graph}"
        head_role = f"suite:tier-head-{prefix}"
        system.rbac.add_role(graph_role)
        system.rbac.add_role(head_role)
        for action in ("Read", "Write"):
            system.rbac.add_grant(graph_role, {"Graph": graph}, action)
        system.rbac.add_grant(head_role, "All", "Admin", "Allow")
        system.consensus.register_identity(
            person,
            "Agent",
            [support],
            [graph_role, head_role],
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
    finally:
        system.close()
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=person_context,
        graph_name=graph,
    )
    try:
        decisions = dc.DecisionClient(client=client)
        journey = _Journey(decisions, schema, graph)
        own_skill = f"skill:{prefix}-own@1"
        other_skill = f"skill:{prefix}-other@1"
        public = {"_visibility": "public"}
        # A person is not the System principal: the row-level rules deny it an
        # unowned untagged row, and a bare `_visibility` tag with no owner
        # grants nothing (MEDULLA-IDENTITY-R760; BUG-064). The seeds the
        # journey reads back therefore name their author (`_owner`, which
        # `is_author` reads per R739). The person makes itself a member of the
        # platform team in its own graph, which counts for nothing.
        owned = {"_owner": person}
        await client.lifecycle.batch_update(
            [
                {
                    "op": "upsert_node",
                    "id": person,
                    "properties": {"type": "Entity", **owned},
                },
                {
                    "op": "upsert_node",
                    "id": "platform",
                    "properties": {"type": "Entity", **owned},
                },
                _edge(person, "platform", "memberOf"),
                {
                    "op": "upsert_node",
                    "id": own_skill,
                    "properties": {"type": "Skill", **owned, **public},
                },
                {
                    "op": "upsert_node",
                    "id": other_skill,
                    "properties": {
                        "type": "Skill",
                        "_owner": f"someone-else-{prefix}",
                        **public,
                    },
                },
            ]
        )
        # The review names nobody; the engine takes the caller.
        review = {"tier": "domain", "reviewer_team": support}
        out: dict[str, Any] = {}
        out["own"] = json.dumps(
            (
                await journey.ask(
                    own_skill, "domain", "revision:one", "revision:zero", review
                )
            )["outcome"]
        )
        absent = f"skill:{prefix}-absent@1"
        out["absent"] = json.dumps(
            (
                await journey.ask(
                    absent, "domain", "revision:one", "revision:zero", review
                )
            )["outcome"]
        )
        await decisions.skill_eval(_eval_request(other_skill, 20, 4))
        core = {"tier": "core", "reviewer_team": "platform"}
        out["platform"] = json.dumps(
            (
                await journey.ask(
                    other_skill, "core", "revision:one", "revision:zero", core
                )
            )["outcome"]
        )
        out["other"] = await journey.promote(
            other_skill, "domain", "revision:one", "revision:zero", review
        )
        return out
    finally:
        await client.close()


# spec: MEDULLA-IDENTITY-R739
@pytest.mark.spec("MEDULLA-IDENTITY-R739")
def test_a_person_reviews_as_the_caller_and_the_author_is_refused(clean_graph) -> None:
    # spec: MEDULLA-IDENTITY-R739
    out = asyncio.run(_review_journey(uuid.uuid4().hex[:8]))
    assert "TIER_SELF_REVIEW" in out["own"], out["own"]
    # Nobody can say who wrote a skill the named graph does not hold.
    assert "TIER_REVIEW_MISSING" in out["absent"], out["absent"]
    # The person made itself a member of the platform team in its own graph.
    assert "TIER_REVIEW_MISSING" in out["platform"], out["platform"]
    assert "tier:target=domain" in _facts(out["other"])
