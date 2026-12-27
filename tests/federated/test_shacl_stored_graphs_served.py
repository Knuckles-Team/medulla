"""Served acceptance of ``ShaclValidate`` over stored graphs (FEDERATED-QUERY-R753).

``ShaclValidate`` reads a stored data graph and a stored shapes graph by name, so a
caller holding a graph never sends it back through the wire. The report equals the
report of the same content sent inline, and a graph the caller cannot read is refused
without being named.
"""

from __future__ import annotations

import asyncio
import os
import uuid

import pytest
from conftest import register_commons_agents, request_context

from medulla.client import EngineResponseError, MedullaClient
from medulla.generated.rdf_report import ShaclValidationReport

OUTSIDER = "shacl-outsider"
SHAPES = """@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <http://example/> .
ex:Named a sh:NodeShape ; sh:targetClass ex:Person ;
  sh:property [ sh:path ex:name ; sh:minCount 1 ] .
"""
DATA = """@prefix ex: <http://example/> .
ex:alice a ex:Person ; ex:name "Alice" .
ex:bob a ex:Person ; ex:age "3" .
"""


async def _connect(graph: str, context: dict[str, object]) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=context,
        graph_name=graph,
    )


async def _stored(admin: MedullaClient, tag: str, turtle: str) -> str:
    graph = f"shacl-{tag}-{uuid.uuid4().hex[:8]}"
    await admin.tenants.create(graph)
    holder = await _connect(graph, request_context())
    try:
        await holder.rdf.add_triples(turtle=turtle)
    finally:
        await holder.close()
    return graph


def _verdicts(report: ShaclValidationReport) -> ShaclValidationReport:
    """The report with each blank-node ``source_shape`` label read as one placeholder.

    Every parsed document gets fresh blank-node identities, so the label of an
    anonymous source shape differs per document; the report equality of R753.2 is
    over the verdicts (the engine's own equality proof normalizes the label the
    same way).
    """
    return report.model_copy(
        update={
            "results": [
                result.model_copy(update={"source_shape": "_:anonymous"})
                if result.source_shape.startswith("_:")
                else result
                for result in report.results
            ]
        }
    )


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R753")
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R753.2")
def test_validation_by_stored_graph_names_matches_inline_validation() -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R753.2: stored data and shapes graphs give the
    report the same content gives inline, with one violation each, and a principal
    without read access to the data graph is refused ``ACCESS_DENIED``."""

    async def exercise() -> None:
        admin = await _connect("__commons__", request_context())
        data = await _stored(admin, "data", DATA)
        shapes = await _stored(admin, "shapes", SHAPES)
        caller = await _connect(data, request_context())
        # A principal that reads the shapes graph and holds no grant on the data graph.
        await asyncio.to_thread(register_commons_agents, OUTSIDER, graph=shapes)
        outsider = await _connect(shapes, request_context(agent_id=OUTSIDER))
        try:
            inline = await caller.rdf.validate_shacl(SHAPES, DATA)
            by_name = await caller.rdf.validate_shacl(
                data_graph_name=data, shapes_graph_name=shapes
            )
            mixed = await caller.rdf.validate_shacl(
                shapes_graph_name=shapes, data_graph=DATA
            )
            assert inline.conforms is False
            assert len(inline.results) == 1
            assert _verdicts(by_name) == _verdicts(inline)
            assert _verdicts(mixed) == _verdicts(inline)

            with pytest.raises(EngineResponseError, match="INVALID_ARGUMENT"):
                await caller.rdf.validate_shacl(SHAPES, DATA, data_graph_name=data)
            with pytest.raises(EngineResponseError, match="INVALID_ARGUMENT"):
                await caller.rdf.validate_shacl(SHAPES, shapes_graph_name=shapes)

            # An unreadable graph and an unknown one answer alike.
            absent = f"absent-{uuid.uuid4().hex[:8]}"
            answers = []
            for asked in (data, absent):
                with pytest.raises(EngineResponseError, match="ACCESS_DENIED") as no:
                    await outsider.rdf.validate_shacl(SHAPES, data_graph_name=asked)
                answers.append(str(no.value).replace(asked, "<asked>"))
            assert answers[0] == answers[1]
            with pytest.raises(
                EngineResponseError,
                match="ACCESS_DENIED.*a named graph is not readable",
            ):
                await caller.rdf.validate_shacl(SHAPES, data_graph_name=absent)
        finally:
            await outsider.close()
            await caller.close()
            for graph in (data, shapes):
                await admin.tenants.delete(graph)
            await admin.close()

    asyncio.run(exercise())
