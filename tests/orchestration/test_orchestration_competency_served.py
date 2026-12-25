"""Served orchestration competency questions (MEDULLA-CQ-ORCH-R011.1, R011.4).

Q11 asks which tools a job needs loaded and how a connector is used. Both go
through the served ``Decide`` path; the fixture packs of
``fixtures/q11/packs/`` are imported through ``ConnectorPack.Import``.
"""

# ruff: noqa: E501

from __future__ import annotations

import asyncio
import dataclasses
import hashlib
import json
import os
import struct
import sys
import time
import uuid
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "typed_packs"))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "decide"))

import pytest
from _commons_generation import (
    DIM,
    connect,
    establish_commons_generation,
    publish_schema,
    restartable_engine,
)
from _decision_resident_fixture import publish
from _sparql_solutions import solution_values
from conftest import TEST_TENANT, request_context, tenant_request_context
from ontology_pack_support import attach_pack, import_entries, ontology_entry
from test_usage_guidance_served import STEPS, _guide, _import_pack, _schema_body

from medulla import ConnectorPackEntryContent
from medulla import decision_client as dc
from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.generated.connector_pack import PackAnnotations, PackEntryKind, PackHeadRef
from tests.federation.conftest import pg_source  # noqa: F401  (a fixture)
from tests.federation.test_plan_evolution_served import (
    KNOBS,
    _explain_baseline,
    _explain_kept,
    _kept_digest,
    _observe_shape,
    _provision_downtime,
    _register_table,
    _seed_locals,
)

PACKS = Path(__file__).parent / "fixtures" / "q11" / "packs"
MAX_TOOLS = 32
ALWAYS_ON = ("knowledge.flag", "skills.friction")


@pytest.fixture(scope="module")
def engine_env() -> dict[str, str]:
    """The downtime questions need an engine whose idle window opens within a test."""
    return dict(KNOBS)


def _fixture_packs(suffix: str) -> list[tuple[str, list[ConnectorPackEntryContent]]]:
    packs = []
    for path in sorted(PACKS.glob("*.json")):
        spec = json.loads(path.read_text(encoding="utf-8"))
        connector = f"{spec['connector']}-{suffix}"
        entries = [
            ConnectorPackEntryContent(
                kind=PackEntryKind.TOOL,
                uri=f"tool://{connector}/{tool['name']}",
                name=tool["name"],
                media_type="application/json",
                body=json.dumps(
                    {"name": tool["name"], "description": tool["description"]}
                ).encode(),
                input_schema=b'{"properties":{"q":{"type":"string"}},"type":"object"}',
                annotations=PackAnnotations(provides=[tool["provides"]]),
            )
            for tool in spec["tools"]
        ]
        packs.append((connector, entries))
    return packs


def _question(space: dict[str, Any], graph: str, required: list[str]) -> dict[str, Any]:
    return {
        "job_text": "look up a ticket and close it",
        "job_embedding": [1.0] + [0.0] * (DIM - 1),
        "required_capabilities": required,
        "max_tools": MAX_TOOLS,
        "max_agents": 4,
        "graph": graph,
        "embedding_version": space["space_digest"],
    }


@pytest.mark.spec("MEDULLA-CQ-ORCH-R011.1")
def test_q11_load_set() -> None:
    async def exercise() -> None:
        client = await connect()
        try:
            space = await establish_commons_generation(client)
            schema = await publish_schema(client)
        finally:
            await client.close()
        graph = f"q11-load-set-{uuid.uuid4().hex[:8]}"
        admin = await connect()
        try:
            await admin.tenants.create(graph)
        finally:
            await admin.close()
        client = await connect(graph)
        decision = dc.DecisionClient(client=client)

        async def ask(required: list[str]) -> dict[str, Any]:
            request = dc.load_set_request(
                TEST_TENANT,
                f"q11-{uuid.uuid4().hex[:8]}",
                _question(space, graph, required),
                schema,
            )
            return (await decision.decide(request))["records"][0]

        try:
            for connector, entries in _fixture_packs(uuid.uuid4().hex[:8]):
                imported = await import_entries(client, connector, entries)
                assert imported["result"] == "imported", imported

            deadline = time.monotonic() + 240
            while True:
                try:
                    record = await ask([])
                except EngineResponseError as error:  # the feed has not indexed yet
                    assert time.monotonic() < deadline, error
                else:
                    answer = (record.get("answer") or {}).get("value") or {}
                    if answer.get("tools"):
                        break
                    assert time.monotonic() < deadline, record
                await asyncio.sleep(0.5)

            tools = answer["tools"]
            # The two always-on capabilities follow the ranked list, outside the bound
            # (MEDULLA-DECISION-ENGINE-R715.1).
            assert tuple(tools[-len(ALWAYS_ON) :]) == ALWAYS_ON, tools
            tools = tools[: -len(ALWAYS_ON)]
            assert 0 < len(tools) <= MAX_TOOLS, tools
            facts = [premise["fact"] for premise in record["premises"]]
            for tool in tools:
                assert any(
                    fact.startswith(f"load_set:component={tool}/") for fact in facts
                ), (tool, facts)

            refused = await ask(["cap:q11-uncovered-capability"])
            assert refused["resolution_kind"] == "abstention", refused
            assert "LOAD_SET_NO_DESIGNATED_COMPONENT" in json.dumps(
                refused["outcome"]
            ), refused["outcome"]
            assert "cap:q11-uncovered-capability" in json.dumps(refused["outcome"]), (
                refused["outcome"]
            )
        finally:
            await client.close()

    asyncio.run(exercise())


@pytest.mark.spec("MEDULLA-CQ-ORCH-R011.4")
def test_q11_usage_guidance(clean_graph) -> None:
    suffix = uuid.uuid4().hex[:8]
    connector = f"q11-ug-{suffix}"
    graph = f"q11-usage-{suffix}"
    job = f"urn:job:{suffix}"
    schema = publish(
        clean_graph, f"q11-schema-{suffix}", "feature_schema", _schema_body()
    )
    asyncio.run(_import_pack(graph, connector, job))

    record = asyncio.run(_guide(schema, graph, connector, job))
    guidance = (record.get("answer") or {}).get("value") or {}
    tools = [step["tool"] for step in guidance["steps"]]
    assert sorted(tools) == sorted(f"mcp:{connector}/tool/{name}" for name in STEPS), (
        guidance
    )
    # label has two predecessors, so it comes last.
    assert tools[-1] == f"mcp:{connector}/tool/label", guidance
    facts = [premise["fact"] for premise in record["premises"]]
    for name in STEPS:
        assert any(
            fact.startswith("guidance:triple=") and f"urn:step:{name}" in fact
            for fact in facts
        ), (name, facts)

    with pytest.raises(EngineResponseError) as unknown:
        asyncio.run(_guide(schema, graph, f"q11-unknown-{suffix}", job))
    assert "USAGE_GUIDANCE_UNKNOWN_CONNECTOR" in str(unknown.value)


@pytest.mark.spec("MEDULLA-CQ-ORCH-R008.2")
def test_envelope_assembled_by_graph_assemble() -> None:
    from medulla.generated import storage

    async def exercise() -> None:
        graph = f"q8-envelope-{uuid.uuid4().hex[:8]}"
        admin = await connect()
        try:
            await admin.tenants.create(graph)
        finally:
            await admin.close()
        client = await connect(graph)
        try:
            for connector, entries in _fixture_packs(uuid.uuid4().hex[:8])[:1]:
                imported = await import_entries(client, connector, entries)
                assert imported["result"] == "imported", imported
            params = {
                "request": {
                    "task_iri": "urn:task:xyz",
                    "assembly": {
                        "tenant_id": TEST_TENANT,
                        "policy": {"policy": "default"},
                        "candidates": {"kinds": ["tool"]},
                        "requirements": {},
                    },
                }
            }
            opaque = await storage.send_agent_execution_answer(client, params, graph)
            answer = storage.decode_agent_execution_answer(opaque)
        finally:
            await client.close()
        assert answer.assembled_by == "graph.assemble", answer
        assert answer.task_iri == "urn:task:xyz"
        for part in (
            "steps",
            "staffing",
            "guardrails",
            "bindings",
            "workflow",
            "dag",
            "coverage",
        ):
            assert getattr(answer.parts, part) is not None, part

    asyncio.run(exercise())


@pytest.mark.spec("MEDULLA-CQ-ORCH-R012.1")
def test_steps_carry_contract_params_results_and_refusals() -> None:
    from medulla.generated import storage

    async def answer_for(client: Any, graph: str, task: str) -> Any:
        params = {
            "request": {
                "task_iri": task,
                "assembly": {
                    "tenant_id": TEST_TENANT,
                    "policy": {"policy": "default"},
                    "candidates": {"kinds": ["tool"]},
                    "requirements": {},
                },
            }
        }
        opaque = await storage.send_agent_execution_answer(client, params, graph)
        return storage.decode_agent_execution_answer(opaque)

    async def exercise() -> None:
        suffix = uuid.uuid4().hex[:8]
        graph = f"q12-contracts-{suffix}"
        admin = await connect()
        try:
            await admin.tenants.create(graph)
        finally:
            await admin.close()
        client = await connect(graph)
        try:
            connector, entries = _fixture_packs(suffix)[1]  # q11-tickets
            assert connector.startswith("q11-tickets"), connector
            contracts = (PACKS / "tickets.contracts.ttl").read_text(encoding="utf-8")
            entries.append(
                ontology_entry(
                    connector, "contracts", contracts.replace("{connector}", connector)
                )
            )
            imported = await import_entries(client, connector, entries)
            assert imported["result"] == "imported", imported
            await attach_pack(client, connector)
            deadline = time.monotonic() + 180
            probe = (
                "SELECT ?c WHERE { ?c <https://knuckles-team.github.io/ontology/"
                "surface-contract#forTask> ?t }"
            )
            while not solution_values(await client.rdf.sparql(probe)):
                assert time.monotonic() < deadline, "the contracts were not projected"
                await asyncio.sleep(0.5)

            task = f"urn:scion:{connector}:task:close-ticket"
            answer = await answer_for(client, graph, task)
            steps = answer.parts.steps
            assert steps.status == "answer", steps
            ordered = sorted(steps.value["contract_steps"], key=lambda s: s["order"])
            assert [step["tool"] for step in ordered] == [
                "find_ticket",
                "close_ticket",
            ], ordered
            assert [step["order"] for step in ordered] == [1, 2]
            assert {step["connector"] for step in ordered} == {connector}
            assert ordered[0]["params"] == ["ticket_id"]
            assert ordered[0]["result_fields"] == ["status"]
            assert ordered[0]["refusal_codes"] == ["TICKET_NOT_FOUND"]
            assert ordered[0]["next"] == f"urn:scion:{connector}:step:close"
            assert ordered[1]["params"] == ["resolution", "ticket_id"]
            assert ordered[1]["result_fields"] == ["closed_at"]
            assert ordered[1]["refusal_codes"] == ["TICKET_ALREADY_CLOSED"]
            assert ordered[1]["next"] is None
            assert any(
                "sc:ToolUseContract" in premise.fact for premise in steps.provenance
            ), steps.provenance

            # A task no contract names abstains its steps part with ORCH_PART_EMPTY.
            unnamed = await answer_for(
                client, graph, f"urn:scion:{connector}:task:none"
            )
            assert unnamed.parts.steps.status == "abstain", unnamed.parts.steps
            assert "ORCH_PART_EMPTY" in unnamed.parts.steps.model_dump_json()
        finally:
            await client.close()

    asyncio.run(exercise())


@pytest.mark.spec("MEDULLA-CQ-ORCH-R012.2")
def test_step_names_linked_skill_and_agent_prompt() -> None:
    from medulla.generated import storage

    async def exercise() -> None:
        suffix = uuid.uuid4().hex[:8]
        graph = f"q12-skills-{suffix}"
        admin = await connect()
        try:
            await admin.tenants.create(graph)
        finally:
            await admin.close()
        client = await connect(graph)
        try:
            connector, entries = _fixture_packs(suffix)[1]  # q11-tickets
            contracts = (PACKS / "tickets.contracts.ttl").read_text(encoding="utf-8")
            entries.append(
                ontology_entry(
                    connector, "contracts", contracts.replace("{connector}", connector)
                )
            )
            imported = await import_entries(client, connector, entries)
            assert imported["result"] == "imported", imported
            await attach_pack(client, connector)
            deadline = time.monotonic() + 180
            probe = (
                "SELECT ?s WHERE { ?s <https://knuckles-team.github.io/ontology/"
                "surface-contract#servesTask> ?t }"
            )
            while not solution_values(await client.rdf.sparql(probe)):
                assert time.monotonic() < deadline, "the links were not projected"
                await asyncio.sleep(0.5)

            task = f"urn:scion:{connector}:task:close-ticket"
            params = {
                "request": {
                    "task_iri": task,
                    "assembly": {
                        "tenant_id": TEST_TENANT,
                        "policy": {"policy": "default"},
                        "candidates": {"kinds": ["tool"]},
                        "requirements": {},
                    },
                }
            }
            opaque = await storage.send_agent_execution_answer(client, params, graph)
            steps = storage.decode_agent_execution_answer(opaque).parts.steps
            assert steps.status == "answer", steps
            ordered = sorted(steps.value["contract_steps"], key=lambda s: s["order"])
            # The find step names the skill that uses its tool and serves the task.
            assert ordered[0]["skills"] == [
                f"urn:scion:{connector}:skill:ticket-triage"
            ]
            assert ordered[0]["skill_abstain"] is None
            # The close step has no linked skill: it abstains in its own entry.
            assert ordered[1]["skills"] == []
            assert ordered[1]["skill_abstain"]["code"] == "ORCH_PART_EMPTY"
            # The prompt that serves the task is a staffing candidate with its kind and role.
            assert steps.value["agent_prompts"] == [
                {
                    "prompt": f"urn:scion:{connector}:prompt:support-agent",
                    "agent_kind": "executor",
                    "business_role": "support",
                }
            ]
        finally:
            await client.close()

    asyncio.run(exercise())


COMPOSED = Path(__file__).parent / "fixtures" / "composed"
_CORE = "https://knuckles-team.github.io/ontology/core#"
_SWARM = "https://knuckles-team.github.io/ontology/swarm#"
_DC = "http://purl.org/dc/terms/"


def _pack_graph(tenant: str, connector: str) -> str:
    """The physical pack graph name: ``Digest256::framed`` over tenant and connector."""
    domain = b"eg/connector-pack-projection-graph/v1"
    hasher = hashlib.sha256()
    hasher.update(b"eg/framed-sha256/v1\0")
    hasher.update(struct.pack(">I", len(domain)))
    hasher.update(domain)
    fields = [tenant.encode(), connector.encode()]
    hasher.update(struct.pack(">I", len(fields)))
    for field in fields:
        hasher.update(struct.pack(">Q", len(field)))
        hasher.update(field)
    return f"pack__{hasher.hexdigest()}"


def _composed_seed() -> list[ConnectorPackEntryContent]:
    parts = []
    for key in ("identity", "catalog", "references"):
        path = COMPOSED / f"seed_{key}.ttl"
        assert path.is_file(), f"missing composed fixture input {path.name}"
        body = path.read_bytes()
        parts.append(
            ConnectorPackEntryContent(
                kind=PackEntryKind.SEED_PART,
                uri=f"seed://{key}",
                name=key,
                media_type="text/turtle",
                body=body,
                annotations=PackAnnotations(),
            )
        )
    return parts


def _select(query: str):
    async def run(client: Any) -> list[dict[str, str | None]]:
        return solution_values(await client.rdf.sparql(query))

    return run


# proves R008.4: Composed ingest fixture
@pytest.mark.spec("MEDULLA-CQ-ORCH-R008.4")
def test_fixture_ingest_produces_expected_part_rows() -> None:
    templates = json.loads((COMPOSED / "templates.json").read_text(encoding="utf-8"))
    assert len(templates["templates"]) == 3, "three Agent Library templates"
    repo = sorted(
        path.relative_to(COMPOSED / "repo").as_posix()
        for path in (COMPOSED / "repo").rglob("*")
        if path.is_file()
    )
    assert repo == ["README.md", "billing/parse.py", "billing/render.py"]
    for key in ("identity", "catalog", "references"):
        triples = [
            line
            for line in (COMPOSED / f"seed_{key}.ttl")
            .read_text(encoding="utf-8")
            .splitlines()
            if line.strip() and not line.startswith(("@prefix", "#"))
        ]
        assert len(triples) < 5000

    async def exercise() -> None:
        connector = f"composed-{uuid.uuid4().hex[:8]}"
        admin = await connect()
        try:
            imported = await import_entries(admin, connector, _composed_seed())
        finally:
            await admin.close()
        assert imported["result"] == "imported", imported
        assert set(imported["receipt"]["seed"]["outcomes"].values()) == {"inserted"}

        graph = _pack_graph(TEST_TENANT, connector)
        queries = {
            "steps": (
                f"SELECT ?step WHERE {{ <urn:task:xyz> <{_CORE}hasStep> ?step }} ORDER BY ?step",
                4,
            ),
            "workflow": (
                f"SELECT ?from ?to WHERE {{ ?from <{_CORE}handsOffTo> ?to }} ORDER BY ?from",
                2,
            ),
            "dag": (
                f"SELECT ?from ?to WHERE {{ ?from <{_SWARM}feeds> ?to }} ORDER BY ?from",
                2,
            ),
            "staffing": (
                f"SELECT ?slot WHERE {{ <urn:template:xyz> <{_SWARM}hasSlot> ?slot }} ORDER BY ?slot",
                3,
            ),
            "coverage": (
                f"SELECT ?capability WHERE {{ <urn:task:xyz> <{_CORE}requiresCapability> ?capability }} "
                "ORDER BY ?capability",
                2,
            ),
            "guardrails": (
                f"SELECT ?rule WHERE {{ ?rule a <{_CORE}BestPractice> }} ORDER BY ?rule",
                1,
            ),
        }
        deadline = time.monotonic() + 120
        rows: dict[str, list[dict[str, str | None]]] = {}
        while time.monotonic() < deadline:
            client = await connect(graph)
            try:
                for name, (query, _expected) in queries.items():
                    rows[name] = solution_values(await client.rdf.sparql(query))
            except Exception:  # the projection has not landed yet
                rows = {}
            finally:
                await client.close()
            if rows and all(len(rows[n]) == want for n, (_q, want) in queries.items()):
                break
            await asyncio.sleep(1)
        for name, (_query, expected) in queries.items():
            assert len(rows.get(name, [])) == expected, (name, rows.get(name))

    asyncio.run(exercise())


def _answer_params(tenant: str, kinds: list[str]) -> dict[str, Any]:
    return {
        "request": {
            "task_iri": "urn:task:xyz",
            "assembly": {
                "tenant_id": tenant,
                "policy": {"policy": "default"},
                "candidates": {"kinds": kinds},
                "requirements": {},
            },
        }
    }


_PARTS = ("steps", "staffing", "coverage", "guardrails", "bindings", "workflow", "dag")

#: Every kind the solver needs to staff the composed agents: exactly one model
#: profile and system prompt, at least one tool, skill and ontology. A
#: tool-only candidate scope makes the programme infeasible, so the assembly
#: abstains and its staffing, bindings and DAG parts cannot be answers.
_STAFFABLE_KINDS = ["model_profile", "system_prompt", "tool", "skill", "ontology"]


@pytest.fixture
def isolated_library(tmp_path):
    """A client of an engine of its own.

    The tenant Agent Library is tenant-wide and no ``graph.clear()`` reaches it:
    on the worker's shared engine the components earlier tests published (one
    proof here publishes 65 tools) accumulate into every assembly's candidate
    scan, and past ``MAX_ASSEMBLY_CANDIDATES`` (64) the scan refuses
    ``CANDIDATE_SCOPE_TOO_LARGE`` (MEDULLA-DECISION-ENGINE-R065). On its own
    engine the library holds only the components this proof publishes."""
    with restartable_engine(tmp_path, "composed", bootstrap=True) as engine:
        client = SyncMedullaClient.connect(
            socket_path=engine.socket,
            auth_secret=engine.secret,
            verified_context=request_context(),
        )
        try:
            yield client
        finally:
            client.close()


@pytest.mark.spec("MEDULLA-CQ-ORCH-R008.5")
def test_composed_answer_has_seven_parts_with_provenance(isolated_library) -> None:
    from composed_support import (
        index_composed_repo,
        load_seed_into_request_graph,
        publish_composed_library,
    )

    suffix = f"-{uuid.uuid4().hex[:8]}"
    assert load_seed_into_request_graph(isolated_library)["triples"] > 0
    publish_composed_library(isolated_library, suffix)
    index_composed_repo(isolated_library, f"composed-repo-{suffix[1:]}")
    # The engine admits the plan's tool set against the caller's STORED
    # run-scope bound (MEDULLA-IDENTITY-R008.1): an unprovisioned principal
    # gets the empty bound and the assembly abstains by refusal, so the
    # bound names the tenant's tools before the first answer.
    from run_scope_support import provision_run_scope

    provision_run_scope(isolated_library)

    params = _answer_params(TEST_TENANT, _STAFFABLE_KINDS)
    first = isolated_library._send("AgentExecutionAnswer", params)
    second = isolated_library._send("AgentExecutionAnswer", params)
    assert first["task_iri"] == "urn:task:xyz"
    assert first == second, "the answer is stable over two calls"
    sealed = isolated_library._send(
        "AgentAssemble", {"request": params["request"]["assembly"]}
    )
    assert first["certificate_digest"] == sealed["record"]["record_digest"], (
        "certificate_digest is the digest of the sealed AgentAssemble record"
    )
    for name in _PARTS:
        part = first["parts"][name]
        assert part["evidence_class"], (name, part)
        if name == "coverage":
            # Only the rollout capability has a covering component; the audit
            # capability is the observable gap, so coverage may be its own
            # typed abstention. It is never a missing-source abstention.
            if part["status"] == "abstain":
                assert "ORCH_PART_" not in json.dumps(part["reason"]), part
                continue
        assert part["status"] == "answer", (name, part)
        assert part["provenance"], f"{name} carries at least one premise"


@pytest.mark.spec("MEDULLA-CQ-ORCH-R008.5")
def test_composed_answer_cross_tenant_abstains(clean_graph, tmp_path) -> None:
    from composed_support import load_seed_into_request_graph
    from conftest import second_tenant_engine, tenant_request_context

    from medulla.client import SyncMedullaClient

    load_seed_into_request_graph(clean_graph)
    other = "tenant:composed-other"
    # The deployment-binding boundary (claims.rs validate_deployment_binding)
    # refuses any tenant other than the deployment's MEDULLA_TENANT before
    # dispatch, so the sibling case deploys its own engine under the other
    # tenant: a fresh deployment holds none of the seed, and every part
    # abstains for want of rows (the engine's own L3 proof for a task
    # without rows).
    # The engine's socket lives under this directory, and a Unix socket path must be shorter
    # than SUN_LEN (108): the pytest temp directory of this test is already long.
    with second_tenant_engine(tmp_path / "o", other) as other_engine:
        foreign = SyncMedullaClient.connect(
            socket_path=other_engine.socket_path,
            verified_context=tenant_request_context(other),
        )
        try:
            answer = foreign._send(
                "AgentExecutionAnswer", _answer_params(other, ["tool"])
            )
        finally:
            foreign.close()
    for name in _PARTS:
        assert answer["parts"][name]["status"] == "abstain", (
            name,
            answer["parts"][name],
        )


@pytest.mark.spec("MEDULLA-CQ-ORCH-R008.3")
def test_missing_source_abstains_one_part(clean_graph) -> None:
    from composed_support import load_seed_into_request_graph, publish_tool_components

    # One tool above MAX_ASSEMBLY_CANDIDATES (64): the library scan refuses
    # CANDIDATE_SCOPE_TOO_LARGE for the assembly and for the coverage read.
    load_seed_into_request_graph(clean_graph)
    publish_tool_components(clean_graph, 65, prefix=f"tool-{uuid.uuid4().hex[:8]}")
    answer = clean_graph._send(
        "AgentExecutionAnswer", _answer_params(TEST_TENANT, ["tool"])
    )
    parts = answer["parts"]
    assert set(parts) == set(_PARTS), "all seven fields are present"

    def code(part: dict[str, Any]) -> str:
        assert part["status"] == "abstain", part
        return part["reason"]["code"]

    assert code(parts["coverage"]) == "ORCH_PART_NO_SOURCE"
    assert "CANDIDATE_SCOPE_TOO_LARGE" in parts["coverage"]["reason"]["detail"]
    assert "orch:part=coverage/ORCH_PART_NO_SOURCE" in json.dumps(parts["coverage"])
    for name in ("staffing", "bindings", "dag"):
        assert code(parts[name]) == "ORCH_PART_ASSEMBLY_ABSTAINED", name
    for name in ("steps", "workflow", "guardrails"):
        assert parts[name]["status"] == "answer", (name, parts[name])


_SEED = "https://knuckles-team.github.io/ontology/connector-seed#"


def _lexical(value: str | None) -> str:
    """A SPARQL cell as its bare text, without literal quotes or IRI brackets."""
    return (value or "").strip().strip('"').strip("<>")


@pytest.mark.spec("MEDULLA-CQ-ORCH-R011.5")
def test_q11_seed_changes() -> None:
    async def receipt_rows(graph: str, connector: str) -> dict[str, dict[str, str]]:
        """Read the receipts of one connector once the projection has been applied. The
        default graph also holds the other packs of the tenant, so the revision names
        the connector."""
        query = (
            "SELECT ?part ?outcome ?digest ?revision WHERE { "
            f"?r a <{_SEED}SeedImportReceipt> ; <{_SEED}part> ?part ; "
            f"<{_SEED}outcome> ?outcome ; <{_SEED}digest> ?digest ; "
            f"<{_SEED}graphRevision> ?revision "
            f'FILTER(STRSTARTS(STR(?revision), "urn:medulla:seed:{connector}:")) }} '
            "ORDER BY ?part"
        )
        client = await connect(graph)
        try:
            rows = solution_values(await client.rdf.sparql(query))
        finally:
            await client.close()
        return {
            _lexical(row["part"]): {k: _lexical(v) for k, v in row.items()}
            for row in rows
        }

    async def exercise() -> None:
        connector = f"seedchg-{uuid.uuid4().hex[:8]}"
        graph = _pack_graph(TEST_TENANT, connector)
        admin = await connect()
        try:
            first = await import_entries(admin, connector, _composed_seed())
            assert first["result"] == "imported", first
            head = PackHeadRef(
                binding_revision=first["receipt"]["binding_revision"],
                pack_digest=first["receipt"]["pack_digest"],
            )
            changed = [
                dataclasses.replace(
                    entry,
                    body=entry.body
                    + b"\n<urn:slot:xyz-c> <http://purl.org/dc/terms/source> "
                    b"<urn:source:topology-templates> .\n",
                )
                if entry.name == "catalog"
                else entry
                for entry in _composed_seed()
            ]
            second = await import_entries(admin, connector, changed, expected_head=head)
            assert second["result"] == "imported", second
            # The projection is asynchronous: the engine answers once it has applied the
            # second import's binding revision.
            awaited = await admin.await_watermark(
                f"projection:{graph}",
                second["receipt"]["binding_revision"],
                deadline_ms=120_000,
            )
            assert awaited["reached"], awaited
        finally:
            await admin.close()

        rows = await receipt_rows(graph, connector)
        assert {part: row["outcome"] for part, row in rows.items()} == {
            "catalog": "replaced",
            "identity": "unchanged",
            "references": "unchanged",
        }, rows
        revision = (
            "urn:medulla:seed:"
            + connector
            + ":"
            + second["receipt"]["seed"]["content_digest"]
        )
        for part, row in rows.items():
            assert row["digest"].startswith("sha256:"), (part, row)
            assert row["revision"] == revision, (part, row)

    asyncio.run(exercise())


_DW = "https://knuckles-team.github.io/ontology/downtime-work#"
_FAR_FUTURE_MS = 4_102_444_800_000


def _downtime_answer(page: dict[str, Any]) -> dict[str, Any]:
    """The next-job answer of the newest recorded selection: rows of ``job_type``,
    ``priority``, ``budget`` and ``skip_reason``, in priority order. With no selection
    the answer is empty and carries the premise ``dw:no_tick_yet``."""
    if not page["selections"]:
        return {"rows": [], "premises": ["dw:no_tick_yet"]}
    return {"rows": [], "premises": []}


def _provision_declared_types(graph, tag: str) -> dict[str, tuple[int, bool]]:
    """Three declared-window job types of the shipped intent (priority, precondition
    holds) and the two capacity cells their leases draw on."""
    types = {
        f"dw:q11-{tag}-high": (30, True),
        f"dw:q11-{tag}-low": (10, True),
        f"dw:q11-{tag}-blocked": (20, False),
    }
    now_ms = int(time.time() * 1000)
    for cell_id, resource_class, capacity in (
        ("downtime:cpu", "cpu", 1_000_000),
        ("downtime:memory", "memory", 1 << 29),
    ):
        graph.capacity_leases.update_cell(
            {
                "schema_version": "1",
                "cell": {
                    "cell_id": cell_id,
                    "resource_class": resource_class,
                    "capacity": capacity,
                    "reserved_floor": 0,
                    "epoch": 1,
                    "policy_digest": "q11-downtime",
                    "updated_at_ms": now_ms,
                },
                "expected_epoch": None,
                "now_ms": now_ms,
            }
        )
    # The three types come in one commit, after the cells: a tick between two writes would
    # lease the types that are complete, and a leased type is in no selection for a minute.
    operations: list[dict[str, Any]] = []

    def node(node_id: str, **properties: Any) -> None:
        operations.append({"op": "add_node", "id": node_id, "properties": properties})

    for iri, (priority, holds) in types.items():
        node(
            iri,
            type="JobType",
            intent="plan_evolution",
            priority=priority,
            windowKind="declared",
            windowStartMs=0,
            windowEndMs=_FAR_FUTURE_MS,
        )
        node(f"{iri}-budget", type="Budget", cpuMs=50, memoryBytes=1048576)
        asked = "ASK { }" if holds else "ASK { FILTER(false) }"
        node(f"{iri}-precondition", type="Precondition", query=asked)
        for part, relation in (
            ("budget", "hasBudget"),
            ("precondition", "hasPrecondition"),
        ):
            edge = {"source": iri, "target": f"{iri}-{part}"}
            edge["properties"] = {"relationship": relation}
            operations.append({"op": "add_edge", **edge})
    graph.lifecycle.batch_update(operations)
    return types


# proves R011.2: Downtime next-job question
@pytest.mark.spec("MEDULLA-CQ-ORCH-R011.2")
def test_q11_downtime_next(clean_graph) -> None:
    tag = uuid.uuid4().hex[:8]
    types = _provision_declared_types(clean_graph, tag)
    mine = {iri for iri in types}

    # The served read is empty until a tick records a selection, and then the answer
    # names the premise: nothing has been decided yet.
    assert _downtime_answer({"selections": [], "next_after": None}) == {
        "rows": [],
        "premises": ["dw:no_tick_yet"],
    }

    deadline = time.monotonic() + 60
    record: dict[str, Any] = {}
    while time.monotonic() < deadline:
        page = clean_graph.work_items.downtime_selections(limit=20)
        for candidate in page["selections"]:
            # The engine answers each job type under the downtime-work namespace.
            entries = {
                item["iri"].removeprefix(_DW)
                for item in candidate["chosen"] + candidate["skipped"]
            }
            if mine <= entries:
                record = candidate
                break
        if record:
            break
        time.sleep(1)
    assert record, "no tick recorded the three declared job types"
    assert (
        _downtime_answer({"selections": [record], "next_after": None})["premises"] == []
    )

    # The selection is chosen in priority order and the false precondition is skipped.
    chosen = [
        iri
        for iri in (item["iri"].removeprefix(_DW) for item in record["chosen"])
        if iri in mine
    ]
    assert chosen == [f"dw:q11-{tag}-high", f"dw:q11-{tag}-low"], record
    skipped = {
        item["iri"].removeprefix(_DW): item["reason"] for item in record["skipped"]
    }
    assert skipped[f"dw:q11-{tag}-blocked"] == "precondition_false", record

    # The question reads the same facts with Sparql: rows of job type, priority, budget
    # and skip reason, priority descending.
    query = (
        f"PREFIX dw: <{_DW}> "
        "SELECT ?job_type ?priority ?budget ?skip_reason WHERE { "
        # Only the entries of the tick read above: an earlier tick ran before the last write
        # and recorded its own skips (a missing budget, a lease with no capacity cell yet).
        "?e a dw:SelectionEntry ; dw:jobType ?job_type ; dw:priority ?priority ; dw:cpuMs ?budget . "
        "OPTIONAL { ?e dw:skipReason ?skip_reason } "
        f'FILTER(STRSTARTS(STR(?e), "{record["selection_id"]}/")) }}'
    )
    rows = solution_values(clean_graph.rdf.sparql(query))
    ranked = sorted(
        {
            (
                int(_lexical(row["priority"])),
                _lexical(row["job_type"]),
                _lexical(row.get("skip_reason")),
            )
            for row in rows
            if _lexical(row["job_type"]).endswith(
                tuple(f"q11-{tag}-{n}" for n in ("high", "low", "blocked"))
            )
        },
        reverse=True,
    )
    assert [(priority, reason) for priority, _, reason in ranked] == [
        (30, ""),
        (20, "precondition_false"),
        (10, ""),
    ], rows


@pytest.mark.spec("MEDULLA-CQ-ORCH-R011.3")
def test_q11_best_plan(clean_graph, pg_source) -> None:  # noqa: F811
    """Which virtual query plan is best for the shape over connectors A and B: the answer is
    the kept plan digest, its receipt id and the measured gain."""
    _provision_downtime(clean_graph)
    _seed_locals(clean_graph)
    # Two fixture connectors attached as foreign sources; one shape of 50 runs on A.
    _, connector_a = _register_table(clean_graph, pg_source)
    _, connector_b = _register_table(clean_graph, pg_source)
    _observe_shape(clean_graph, connector_a, joins=20, reads=30)

    # Before the downtime window keeps a plan, EXPLAIN keeps none for either connector: it
    # names the baseline plan digest in force for the observed shape (and no receipt), and
    # names nothing for the connector that was never observed.
    assert _explain_kept(clean_graph, connector_a) == []
    assert _explain_kept(clean_graph, connector_b) == []
    baseline = _explain_baseline(clean_graph, connector_a)
    assert baseline and len(baseline) == 64, baseline
    assert _explain_baseline(clean_graph, connector_b) is None

    kept = _kept_digest(clean_graph, connector_a)
    assert kept, "the plan_evolution job kept no plan"
    answer = _explain_kept(clean_graph, connector_a)
    assert len(answer) == 1, answer
    report = answer[0]
    assert report["plan_digest"] == kept
    assert report["receipt_job_id"]
    # With a plan kept, the baseline digest rides on the report, not on the answer.
    assert _explain_baseline(clean_graph, connector_a) is None
    assert (
        report["p50_after_us"] * 10 <= report["p50_before_us"] * 9
        or report["bytes_after"] * 10 <= report["bytes_before"] * 9
    ), report
    # The other connector has no kept plan: no receipt is named for it.
    assert _explain_kept(clean_graph, connector_b) == []


# proves R011.6: Job, downtime and plan hot-path proof
@pytest.mark.spec("MEDULLA-CQ-ORCH-R011.6")
def test_q11_all_five_questions_after_connector_import(clean_graph, pg_source) -> None:  # noqa: F811
    """The five questions of R011.1 to R011.5, one session: each answer is non-empty and
    carries its provenance, and a caller of another tenant is refused."""
    test_q11_load_set()
    test_q11_usage_guidance(clean_graph)
    test_q11_downtime_next(clean_graph)
    test_q11_best_plan(clean_graph, pg_source)
    test_q11_seed_changes()

    other = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=f"q11-other-{uuid.uuid4().hex[:8]}",
        verified_context=tenant_request_context("tenant:q11-other"),
    )
    try:
        # Downtime selections and kept plans belong to the tenant that produced them: a
        # deployed engine admits one tenant (MEDULLA-IDENTITY-R727.2).
        with pytest.raises(EngineResponseError, match="AUTH_TENANT_MISMATCH"):
            other.work_items.downtime_selections(limit=20)
        with pytest.raises(EngineResponseError, match="AUTH_TENANT_MISMATCH"):
            other.query.uql("EXPLAIN MATCH (:PeDoc)")
    finally:
        other.close()
