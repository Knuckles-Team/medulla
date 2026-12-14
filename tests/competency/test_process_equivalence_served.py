"""MEDULLA-CQ-ORCH-R701.9 served cross-source equivalence.

L4: one invoice approval process authored as BPMN 2.0 and as an EPC canonical form
enters through the wire client (``process_document_import`` then ``process_compile``,
and ``process_model_import``), and ``Decide`` with the ``process_plan`` question gives
both stored workflows one plan digest.
"""

from __future__ import annotations

import asyncio
import json
import os
import uuid
from pathlib import Path
from typing import Any
from xml.etree import ElementTree

import pytest
from _decision_resident_fixture import publish, schema_body
from _harness_envelope import graph_name as _graph_name
from conftest import TEST_TENANT, request_context

from medulla import decision_client as dc
from medulla.client import MedullaClient

FIXTURES = (
    Path(__file__).resolve().parents[2]
    / "crates/medulla-core-exchange/tests/fixtures/process_equivalence"
)


_KINDS = ("call", "branch", "join", "decision", "approval")


def _bpmn_process_element_id(document: bytes) -> str:
    """The id of the BPMN process element, read from the imported document itself."""
    for element in ElementTree.fromstring(document).iter():
        if element.tag.rsplit("}", 1)[-1] == "process":
            return element.attrib["id"]
    raise AssertionError("the BPMN fixture has no process element")


def _shape(plan: dict[str, Any]) -> list[tuple[str, str, list[str]]]:
    """Per task: its id, its kind and its sorted dependencies."""
    return [
        (
            task["task_id"],
            next((kind for kind in _KINDS if task.get(kind) is not None), "prompt"),
            sorted(task.get("depends_on", [])),
        )
        for task in plan["tasks"]
    ]


async def _connect(graph: str) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
        graph_name=graph,
    )


# An unbound step refuses the plan (PROCESS_STEP_UNBOUND): an agent step binds
# through its step node's `usesTool` link and a decision step without a stated
# reference through its `evaluatesDecision` link (R704.2). Neither import writes
# those links, so the proof writes them. Both stored trees link the one tool node
# and the one decision node, so the two sealed plans carry the same bindings.
_TOOL_NODE = "tool:invoice-post"
_DECISION_NODE = "dmn:invoice-route"


def _binding_ops(bpmn_node: str, epc_node: str) -> list[dict[str, Any]]:
    """The tool and decision links of both stored trees' step nodes."""

    def step(node: str, step_id: str) -> str:
        return f"{node}:step:{step_id}"

    ops: list[dict[str, Any]] = [
        {
            "op": "upsert_node",
            "id": _TOOL_NODE,
            "properties": {"name": "invoice_post", "ofConnector": "back-office"},
        },
        {
            "op": "upsert_node",
            "id": _DECISION_NODE,
            "properties": {"name": "invoice-route"},
        },
    ]
    for node in (bpmn_node, epc_node):
        ops.append(
            {
                "op": "upsert_edge",
                "source": step(node, "s3"),
                "target": _DECISION_NODE,
                "properties": {"relationship": "evaluatesDecision"},
            }
        )
        for step_id in ("s7", "s9", "s10"):
            ops.append(
                {
                    "op": "upsert_edge",
                    "source": step(node, step_id),
                    "target": _TOOL_NODE,
                    "properties": {"relationship": "usesTool"},
                }
            )
    return ops


async def _import_both(
    graph: str, suffix: str
) -> tuple[dict[str, Any], dict[str, Any], str]:
    client = await _connect(graph)
    try:
        model_iri = f"urn:model:invoice-{suffix}"
        document = (FIXTURES / "invoice-approval.bpmn").read_bytes()
        imported = await client.graph.process_document_import(
            {"format": "bpmn20", "document": document}, model_iri, 0
        )
        # A document import stores one versioned model batch: an element's node id
        # carries the model's version scope (`process:<model_iri>:v<n>:<element id>`),
        # so the compile address takes the version the import itself stored.
        process_iri = (
            f"process:{model_iri}:v{imported['version']}:"
            f"{_bpmn_process_element_id(document)}"
        )
        bpmn = await client.graph.process_compile(process_iri, 0)
        epc_workflow = json.loads(
            (FIXTURES / "invoice-approval.epc.canonical.json").read_text()
        )
        epc = await client.graph.process_model_import(
            epc_workflow, f"invoice-epc-{suffix}", 0
        )
        await client.lifecycle.batch_update(
            _binding_ops(bpmn["workflow_id"], epc["workflow_id"])
        )
        return bpmn, epc, process_iri
    finally:
        await client.close()


async def _plan(
    schema: dict[str, Any], graph: str, workflow_id: str, version: int
) -> Any:
    client = await _connect(graph)
    try:
        request = dc.process_plan_request(
            TEST_TENANT,
            f"q:r701-9:{workflow_id}:{version}",
            schema,
            graph=graph,
            workflow_id=workflow_id,
            version=version,
        )
        payload = await dc.DecisionClient(client=client).decide(request)
        return payload["records"][0]["answer"]["value"]
    finally:
        await client.close()


@pytest.mark.spec("MEDULLA-CQ-ORCH-R701.9")
def test_bpmn_and_epc_plan_digests_match(clean_graph):
    # spec: MEDULLA-CQ-ORCH-R701.9
    suffix = uuid.uuid4().hex[:8]
    graph = _graph_name(clean_graph)
    schema = publish(
        clean_graph, f"r701-9-schema-{suffix}", "feature_schema", schema_body()
    )
    golden = json.loads((FIXTURES / "invoice-approval.canonical.json").read_text())

    bpmn, epc, process_iri = asyncio.run(_import_both(graph, suffix))
    assert bpmn["workflow_digest"] == golden["digest"]
    assert epc["workflow_digest"] == golden["digest"]

    bpmn_plan = asyncio.run(_plan(schema, graph, process_iri, bpmn["version"]))
    epc_plan = asyncio.run(
        _plan(schema, graph, f"invoice-epc-{suffix}", epc["version"])
    )
    assert bpmn_plan["plan_digest"] == epc_plan["plan_digest"]
    assert len(bpmn_plan["tasks"]) == len(epc_plan["tasks"])
    assert _shape(bpmn_plan) == _shape(epc_plan)
