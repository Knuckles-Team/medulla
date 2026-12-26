"""A tenant with thousands of tools: none is refused for their number, none is hidden.

A connector brings one tool per operation of its system, so a tenant with all its
connectors holds many thousands. The rules of the tenant, the search and a decision
read past all of them.
`MEDULLA_TEST_LIBRARY_TOOLS` sets the number; the release run uses 13,000.
"""

from __future__ import annotations

import asyncio
import os
import time

import pytest
from _commons_generation import restartable_engine
from composed_support import MODEL_FACTS, PROMPT_FACTS, _publish_component
from conftest import TEST_TENANT, request_context
from run_scope_support import provision_run_scope, tenant_component_ids
from test_connector_pack_planted import IMPORTER, _bind, _import, pack_admin_client
from test_guardrail_entailment_served import _publish_rule

from medulla.client import MedullaClient, SyncMedullaClient
from medulla.generated import storage
from medulla.testing.synthetic.packs.malformed import base_spec
from medulla.testing.synthetic.packs.malformed_index import _tools
from medulla.testing.synthetic.packs.spec import assemble

pytestmark = pytest.mark.no_engine  # The test owns its engine.

TOOLS = int(os.environ.get("MEDULLA_TEST_LIBRARY_TOOLS", "5000"))
OF_ONE_CONNECTOR = 5_000
KINDS = ["model_profile", "system_prompt", "tool", "skill", "ontology"]
WANTED = "eg:capability/retrieval/web-search"


async def _load(engine) -> None:
    """The tools of the tenant, from as many connectors as it takes.

    One connector sends its tools in one request, whose number of values the server
    bounds; a tenant has several connectors.
    """
    client = await pack_admin_client(engine.socket, auth_secret=engine.secret)
    try:
        for number, start in enumerate(range(0, TOOLS, OF_ONE_CONNECTOR)):
            name = f"large-library-{number}"
            spec = base_spec(number, name)
            tools = _tools(spec, min(OF_ONE_CONNECTOR, TOOLS - start))
            await _bind(client, name, IMPORTER)
            pack = assemble(spec.with_entries(tools))
            result = await _import(client, pack, expected_head=None)
            assert result["result"] == "imported", result
    finally:
        await client.close()


async def _rules(engine) -> dict:
    client = await MedullaClient.connect(
        socket_path=engine.socket,
        auth_secret=engine.secret,
        verified_context=request_context(),
    )
    try:
        for name in ("rule:first", "zz:rule:last"):
            await _publish_rule(client, name, "eg:task", "generation-1")
        asked = {"tenant_id": TEST_TENANT, "task_iri": "eg:task/research"}
        answer = await storage.send_guardrail_entailment(client, {"request": asked})
        return storage.decode_guardrail_entailment(answer)
    finally:
        await client.close()


@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R065.1", "MEDULLA-DECISION-ENGINE-R127.2.1")
def test_a_tenant_with_thousands_of_tools_is_served(tmp_path) -> None:
    with restartable_engine(tmp_path, "large", bootstrap=True) as engine:
        asyncio.run(_load(engine))
        rules = asyncio.run(_rules(engine))
        assert rules.judgement == "applies"
        assert {rule.rule_id for rule in rules.rules} == {"rule:first", "zz:rule:last"}

        client = SyncMedullaClient.connect(
            socket_path=engine.socket,
            auth_secret=engine.secret,
            verified_context=request_context(),
        )
        try:
            _publish_component(client, "zz-search", "tool", "searches", [WANTED])
            _publish_component(
                client, "zz-model", "model_profile", "m", [], MODEL_FACTS
            )
            _publish_component(
                client, "zz-prompt", "system_prompt", "p", [], PROMPT_FACTS
            )
            _publish_component(client, "zz-skill", "skill", "s", [])
            _publish_component(client, "zz-ontology", "ontology", "o", [])
            start = time.perf_counter()
            held = tenant_component_ids(client)
            print(
                f"{len(held)} components listed in {time.perf_counter() - start:.2f} s"
            )
            assert len(held) == len(set(held)) >= TOOLS + 5
            provision_run_scope(client)

            request = {
                "tenant_id": TEST_TENANT,
                "policy": {"policy": "default"},
                "candidates": {"kinds": KINDS},
                "requirements": {"capabilities": [WANTED]},
            }
            start = time.perf_counter()
            answer = client._send("AgentAssemble", {"request": request})
            print(f"decided over {len(held)} in {time.perf_counter() - start:.2f} s")
            inputs = answer["record"]["inputs"]
            assert len(inputs["candidates"]) == 64
            assert inputs["candidate_cut"]["matched"] == len(held)
            assert 64 <= inputs["candidate_cut"]["last_rank"] <= len(held)
            kept = {candidate["component_id"] for candidate in inputs["candidates"]}
            assert {"zz-model", "zz-prompt", "zz-skill", "zz-ontology"} <= kept

            # A component the question names is never among what is left out.
            named = min(set(held) - kept)
            entry = client._send(
                "AgentComponent",
                {
                    "op": {
                        "op": "current",
                        "tenant_id": TEST_TENANT,
                        "component_id": named,
                    }
                },
            )
            entry = entry.get("component", entry)
            pin = {
                "component_id": named,
                "kind": entry["kind"],
                "definition_digest": entry["definition_digest"],
            }
            request["requirements"]["pins"] = [pin]
            answer = client._send("AgentAssemble", {"request": request})
            candidates = answer["record"]["inputs"]["candidates"]
            assert named in {candidate["component_id"] for candidate in candidates}
        finally:
            client.close()
