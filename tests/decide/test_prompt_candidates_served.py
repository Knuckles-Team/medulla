"""MEDULLA-DECISION-ENGINE-R814: connector system prompts as assembly candidates.

The canonical prompt blueprint is R814.8.

R814.3 to R814.7: two connector packs, each shipping one system prompt and one tool that
provides the prompt's capability, are imported through ``ConnectorPack.Import``. Served
``AgentAssemble`` narrows the one system-prompt slot to the prompt that covers the
requested capability, names that prompt, its connector, digest and covered capability in
the sealed record's premises, and the same question reads as one graph query.

R814.8: a packaged prompt must match the canonical blueprint, refused through the served
``ConnectorPack.import`` with a code that names the field path and never the field's
value."""

from __future__ import annotations

import hashlib
import json
import sys
import uuid
from pathlib import Path
from typing import Any, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "typed_packs"))

import pytest
from _commons_generation import (
    Engine,
    connect,
    establish_commons_generation,
    publish_schema,
    restartable_engine,
)
from _sparql_solutions import solution_values
from conftest import TEST_AGENT_ID, TEST_TENANT
from ontology_pack_support import attach_pack, import_entries, ontology_entry
from test_connector_pack_planted import (
    IMPORTER,
    _bind,
    _import,
    pack_admin_client,
)

from medulla import ConnectorPackEntryContent
from medulla.generated.connector_pack import (
    PackAnnotations,
    PackEntryKind,
    PackModelFacts,
    PackPromptRole,
)
from medulla.testing.synthetic.packs.content import canonical_json
from medulla.testing.synthetic.packs.malformed import base_spec, edited

LEGACY_SECRET = "legacy-body-text-that-must-not-be-echoed"  # sanitizer:ignore fixture


async def _import_prompt(connector: str, body: dict[str, Any]) -> Any:
    # MEDULLA-TYPED-PACKS-R074.1/R074.2: the import runs as the provisioned
    # pack-admin importer the binding names.
    client = await pack_admin_client()
    try:
        await _bind(client, connector, IMPORTER)
        pack = edited(base_spec(0, connector), "prompt", body=canonical_json(body))
        return await _import(client, pack, expected_head=None)
    finally:
        await client.close()


@pytest.mark.asyncio
async def test_non_canonical_prompt_is_refused_with_field_path() -> None:
    good = await _import_prompt(
        "blueprint-good",
        {
            "schema_version": "1.0",
            "task": "incident-triage",
            "type": "prompt",
            "source": "blueprint-good",
            "instructions": {"core_directive": "Triage the incident."},
        },
    )
    assert good["result"] == "imported", good

    legacy = await _import_prompt(
        "blueprint-legacy", {"messages": [], "content": LEGACY_SECRET}
    )
    assert legacy["result"] == "rejected", legacy
    violations = [
        v for v in legacy["violations"] if v["code"] == "PROMPT_BLUEPRINT_INVALID"
    ]
    assert violations, legacy
    detail = violations[0]["detail"]
    assert "content" in detail and "instructions.core_directive" in detail
    assert LEGACY_SECRET not in repr(legacy)


FIXTURES = Path(__file__).resolve().parents[1] / "fixtures"
CAPABILITY_A = "eg:capability/analysis/classify"
CAPABILITY_B = "eg:capability/analysis/compare"
PACK_A = "prompt-pack-a"
PACK_B = "prompt-pack-b"
KINDS = {
    "prompt": PackEntryKind.PROMPT,
    "tool": PackEntryKind.TOOL,
}


def _entries(
    fixture: str, renames: dict[str, str]
) -> tuple[str, list[ConnectorPackEntryContent]]:
    """One fixture pack, its connector renamed per test.

    A connector's pack head is engine-wide, so a first import of other content under
    a name an earlier test already imported is refused PACK_HEAD_CONFLICT: every test
    imports its own connector names."""
    text = (FIXTURES / fixture).read_text()
    for name, renamed in renames.items():
        text = text.replace(name, renamed)
    pack = json.loads(text)
    entries = []
    for entry in pack["entries"]:
        annotations = dict(entry["annotations"])
        role = annotations.pop("prompt_role", None)
        entries.append(
            ConnectorPackEntryContent(
                kind=KINDS[entry["kind"]],
                uri=entry["uri"],
                name=entry["name"],
                media_type=entry["media_type"],
                body=json.dumps(entry["body"], sort_keys=True).encode(),
                # A tool entry declares its input schema (the pack contract).
                input_schema=(
                    b'{"type":"object"}' if entry["kind"] == "tool" else None
                ),
                annotations=PackAnnotations(
                    **annotations,
                    prompt_role=PackPromptRole(role) if role else None,
                ),
            )
        )
    # Attaching a pack needs an ontology body: each pack names one class, grounded
    # under the core concept like the base pack's.
    entries.append(_thing_ontology(pack["connector"]))
    return pack["connector"], entries


def _thing_ontology(connector: str) -> ConnectorPackEntryContent:
    """A one-class ontology grounded under the core concept."""
    return ontology_entry(
        connector,
        "agent",
        "@prefix owl: <http://www.w3.org/2002/07/owl#> .\n"
        "@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n"
        f"<https://example.org/{connector}/Thing> a owl:Class ;\n"
        "    rdfs:subClassOf "
        "<https://knuckles-team.github.io/ontology/core#Concept> .\n",
    )


def _base_pack(suffix: str) -> tuple[str, list[ConnectorPackEntryContent]]:
    """The model, skill and ontology a runnable agent needs."""
    connector = f"prompt-base-{suffix}"

    def entry(
        kind: PackEntryKind,
        uri: str,
        name: str,
        body: bytes | None = None,
        media_type: str = "application/json",
        **annotations: Any,
    ):
        return ConnectorPackEntryContent(
            kind=kind,
            uri=uri,
            name=name,
            media_type=media_type,
            body=body if body is not None else json.dumps({"name": name}).encode(),
            annotations=PackAnnotations(**annotations),
        )

    model = PackModelFacts(
        provider="provider",
        model_identity="model",
        context_window_tokens=128_000,
        max_output_tokens=4_096,
        supports_tools=True,
        supports_structured_output=True,
        supports_vision=False,
    )
    return connector, [
        entry(
            PackEntryKind.MODEL_PROFILE,
            f"model-profile://{connector}/model",
            "model",
            model=model,
        ),
        # MEDULLA-TYPED-PACKS-R029: a skill entry's body is a SKILL.md whose
        # restricted front matter names the entry and declares a description;
        # a JSON body is refused MALFORMED_BODY.
        entry(
            PackEntryKind.SKILL,
            f"skill://{connector}/skill",
            "skill",
            body=b"---\nname: skill\ndescription: base pack skill\n---\n# skill\n",
            media_type="text/markdown",
        ),
        _thing_ontology(connector),
    ]


async def _provision_run_scope(client: Any, graph: str) -> None:
    """Store the caller's ``:RunScopePolicy`` naming the tenant's candidate components.

    ``AgentAssemble`` admits the candidate tools against the caller's stored run-scope
    bound (MEDULLA-IDENTITY-R008.1); a principal with none gets the empty bound and
    every pack tool is refused ``SCOPE_EXCEEDS_POLICY``. The bound is stored after
    the packs are attached and before the first assembly."""
    tools: list[str] = []
    cursor: str | None = None
    while True:
        request: dict[str, Any] = {
            "tenant_id": TEST_TENANT,
            # The packs carry an ontology entry and plan_tool_iris gates every
            # candidate including mcp:<connector>/ontology/agent, so the bound
            # must name the ontology components too.
            "kinds": [
                "tool",
                "model_profile",
                "system_prompt",
                "skill",
                "ontology",
            ],
        }
        if cursor is not None:
            request["cursor"] = cursor
        page = await client._send(
            "AgentComponent", {"op": {"op": "search", "request": request}}
        )
        tools.extend(entry["component_id"] for entry in page["entries"])
        cursor = page["next_cursor"]
        if cursor is None:
            break
    principal = hashlib.sha256(TEST_AGENT_ID.encode("utf-8")).hexdigest()
    await client.nodes.add(
        f"urn:policy:run-scope:principal:sha256:{principal}",
        {
            "node_type": "RunScopePolicy",
            "tenant_id": TEST_TENANT,
            "allowed_tools": tools,
            "allowed_graphs": [graph],
        },
    )


class _Packs(NamedTuple):
    client: Any
    prompt_a: str
    prompt_b: str
    connector_a: str
    connector_b: str


async def _graph_with_both_packs(engine: Engine) -> _Packs:
    admin = await connect(engine=engine)
    try:
        # A fresh engine holds no commons generation and no feature schema:
        # establish them before the pack work, the way the load-set probes
        # do on the engines of their own.
        await establish_commons_generation(admin)
        await publish_schema(admin)
    finally:
        await admin.close()
    suffix = uuid.uuid4().hex[:8]
    graph = f"prompt-candidates-{suffix}"
    admin = await connect(engine=engine)
    try:
        await admin.tenants.create(graph)
    finally:
        await admin.close()
    client = await connect(graph, engine=engine)
    renames = {PACK_A: f"{PACK_A}-{suffix}", PACK_B: f"{PACK_B}-{suffix}"}
    packs = [_base_pack(suffix)] + [
        _entries(fixture, renames)
        for fixture in ("prompt_pack_a.json", "prompt_pack_b.json")
    ]
    for connector, entries in packs:
        imported = await import_entries(client, connector, entries)
        assert imported["result"] == "imported", imported
        await attach_pack(client, connector)
    await _provision_run_scope(client, graph)
    return _Packs(
        client,
        f"mcp:{renames[PACK_A]}/prompt/triage-system",
        f"mcp:{renames[PACK_B]}/prompt/billing-system",
        renames[PACK_A],
        renames[PACK_B],
    )


def _request(capability: str) -> dict[str, Any]:
    """The assembly request for one required capability over every candidate kind."""
    return {
        "tenant_id": TEST_TENANT,
        "requirements": {"capabilities": [capability]},
        "candidates": {
            "kinds": ["model_profile", "system_prompt", "tool", "skill", "ontology"],
            "classification_under": None,
        },
        "policy": {"policy": "default"},
    }


async def _assemble(client: Any, capability: str) -> dict[str, Any]:
    return await client._send("AgentAssemble", {"request": _request(capability)})


# spec: MEDULLA-DECISION-ENGINE-R814.3
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R814.3")
@pytest.mark.asyncio
async def test_assemble_reads_candidates_from_imported_pack(tmp_path) -> None:
    # The assembly reads the tenant's whole Agent Library, which no
    # graph.clear() reaches: on the worker's shared engine the prompt
    # components earlier tests published stay candidates, and the
    # documented lowest-component-id tie-break can then answer with a
    # foreign connector. This proof drives an engine of its own, so the
    # library holds only its own packs.
    with restartable_engine(tmp_path, "candidates-import", bootstrap=True) as engine:
        packs = await _graph_with_both_packs(engine)
        client = packs.client
        try:
            answer = await _assemble(client, CAPABILITY_A)
            agent = answer["agents"][0]
            assert agent["system_prompt"]["component_id"] == packs.prompt_a, agent
            other = await _assemble(client, CAPABILITY_B)
            assert other["agents"][0]["system_prompt"]["component_id"] == packs.prompt_b
        finally:
            await client.close()


# spec: MEDULLA-DECISION-ENGINE-R814.5
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R814.5")
@pytest.mark.asyncio
async def test_record_names_prompt_connector_digest_and_capability(tmp_path) -> None:
    # Isolated like the R814.3 proof above: its own engine, so the record
    # names this test's connector and no foreign pack's.
    with restartable_engine(tmp_path, "candidates-record", bootstrap=True) as engine:
        packs = await _graph_with_both_packs(engine)
        client = packs.client
        try:
            answer = await _assemble(client, CAPABILITY_A)
            facts = {premise["fact"] for premise in answer["record"]["premises"]}
            assert f"prompt_component_id={packs.prompt_a}" in facts, facts
            assert f"connector={packs.connector_a}" in facts, facts
            assert f"covered_capability={CAPABILITY_A}" in facts, facts
            assert any(fact.startswith("digest=") for fact in facts), facts
            assert any(fact.startswith("prompt_score_q32=") for fact in facts), facts
            assert not any(packs.connector_b in fact for fact in facts), facts
        finally:
            await client.close()


# spec: MEDULLA-DECISION-ENGINE-R814.6
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R814.6")
@pytest.mark.asyncio
async def test_dynamic_agent_gets_the_matching_connector_system_prompt(
    tmp_path,
) -> None:
    # Isolated like the proofs above: on the shared engine an earlier
    # test's prompt-pack-a component can win the lowest-component-id
    # tie-break, and the engine then names the foreign connector. Its own
    # engine holds only this test's packs, so the match is its own.
    with restartable_engine(tmp_path, "candidates-dynamic", bootstrap=True) as engine:
        packs = await _graph_with_both_packs(engine)
        client = packs.client
        try:
            for capability, expected in (
                (CAPABILITY_A, packs.prompt_a),
                (CAPABILITY_B, packs.prompt_b),
            ):
                answer = await _assemble(client, capability)
                assert answer["record"]["outcome"]["outcome"] == "solved", answer[
                    "record"
                ]
                assert answer["agents"][0]["system_prompt"]["component_id"] == expected
        finally:
            await client.close()


SPARQL = (
    "PREFIX : <https://knuckles-team.github.io/ontology/core#> "
    "PREFIX cp: <https://knuckles-team.github.io/ontology/connector-pack#> "
    "SELECT ?prompt ?connector ?digest WHERE { "
    "?prompt a :PromptCandidate ; :systemPromptFor ?t ; cp:ofConnector ?connector ; "
    "cp:digest ?digest . ?t :requiresCapability ?need . "
    "<urn:task:incident-triage> :requiresCapability ?need }"
)
CORE = "https://knuckles-team.github.io/ontology/core#"
TASK = "<urn:task:incident-triage>"
# UQL has no variable-bound joins: the prompts of the tasks that share a required
# capability with the task are one traversal chain, each predicate a quoted IRI.
UQL = (
    f"MATCH () WHERE id = '{TASK}' "
    f"|> TRAVERSE -[:`{CORE}requiresCapability`]-> "
    f"|> TRAVERSE <-[:`{CORE}requiresCapability`]- "
    f"|> TRAVERSE <-[:`{CORE}systemPromptFor`]-"
)


# spec: MEDULLA-DECISION-ENGINE-R814.7
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R814.7")
@pytest.mark.asyncio
async def test_system_prompt_query_lists_candidates_for_a_task(tmp_path) -> None:
    # Isolated like the proofs above: the query reads this test's own graph,
    # and its own engine keeps the module's pack imports off the worker's
    # shared Agent Library.
    with restartable_engine(tmp_path, "candidates-query", bootstrap=True) as engine:
        packs = await _graph_with_both_packs(engine)
        client = packs.client
        try:
            # R814.1.1 ships the vocabulary only: the candidate instances are written
            # through the normal RDF write path, one prompt per task.
            cp = "https://knuckles-team.github.io/ontology/connector-pack#"
            prompts = {"a": "urn:prompt:a", "b": "urn:prompt:b"}
            await client.rdf.add_triples(
                turtle=(
                    f"@prefix : <{CORE}> . @prefix cp: <{cp}> .\n"
                    "<urn:task:incident-triage> :requiresCapability <urn:cap:a> .\n"
                    "<urn:task:other> :requiresCapability <urn:cap:b> .\n"
                    f"<{prompts['a']}> a :PromptCandidate ; "
                    ":systemPromptFor <urn:task:incident-triage> ; "
                    f'cp:ofConnector "{packs.connector_a}" ; cp:digest "sha256:a" .\n'
                    f"<{prompts['b']}> a :PromptCandidate ; "
                    ":systemPromptFor <urn:task:other> ; "
                    f'cp:ofConnector "{packs.connector_b}" ; cp:digest "sha256:b" .\n'
                )
            )
            sparql_rows = solution_values(await client.rdf.sparql(SPARQL))
            uql = await client.query.uql(UQL)
            assert uql["kind"] == "rows", uql
            sparql_set = {
                (row["prompt"], row["connector"], row["digest"]) for row in sparql_rows
            }
            uql_set = set()
            for row in uql["rows"]:
                props = await client.nodes.properties(row["id"])

                def cell(suffix: str, props: dict[str, Any] = props) -> Any:
                    v = next(v for k, v in props.items() if k.endswith(suffix))
                    # An RDF literal is stored as a typed cell {value, datatype}
                    # (crates/medulla-rdf/src/mapping.rs literal_to_cell, R106.5),
                    # so the property value is a dict; the SPARQL side answers the
                    # literal's lexical form. Unwrap the cell before set
                    # membership/comparison — a dict is unhashable and would never
                    # equal the SPARQL string either.
                    return v["value"] if isinstance(v, dict) else v

                uql_set.add(
                    (row["id"].strip("<>"), cell("#ofConnector"), cell("#digest"))
                )
            assert sparql_set == uql_set
            assert {prompt for prompt, _, _ in sparql_set} == {prompts["a"]}, sparql_set
        finally:
            await client.close()
