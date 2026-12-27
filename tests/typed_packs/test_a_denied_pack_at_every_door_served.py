"""A question reads the packs of its tenant, and a denied pack through no door.

Two connectors state the same things of themselves. A person whose role is denied one of
them asks each door once. The operator asks first, so a door that says nothing at all
does not count as one that keeps the rule.
"""

from __future__ import annotations

import asyncio
import json
import time
import uuid
from collections.abc import Awaitable, Callable, Iterator
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import pytest
from _commons_generation import (
    connect,
    establish_commons_generation,
    publish_schema,
)
from conftest import TEST_AGENT_ID, TEST_SIGNER_KEY, TEST_TENANT, request_context
from fleet_support import pack_graph
from ontology_pack_support import attach_pack, import_entries, ontology_entry

from medulla import ConnectorPackEntryContent
from medulla import decision_client as dc
from medulla.client import EngineResponseError, MedullaClient
from medulla.generated import storage
from medulla.generated.connector_pack import PackAnnotations, PackEntryKind

pytestmark = pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R768")

ONT = "https://knuckles-team.github.io/ontology/"
SPARQL_UPDATE_EVENT = "sparql_http_update_v1"
CONTRACT = (
    Path(__file__).resolve().parents[1]
    / "orchestration/fixtures/q11/packs/tickets.contracts.ttl"
)
SURFACE = """
@prefix core: <{ont}core#> .
@prefix cp: <{ont}connector-pack#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
<urn:scion:{connector}:Order> a owl:Class ; rdfs:subClassOf core:Agreement .
<mcp-server://{connector}> cp:providesFeature <urn:feature:{connector}> .
<urn:feature:{connector}> cp:realizedBy <tool://{connector}/find> .
<tool://{connector}/find> cp:operatesOn <urn:scion:{connector}:Order> ;
    cp:providesCapability <cap:{connector}:find> .
<cap:{connector}:find> a cp:Capability ;
    cp:descriptorVersion 1 ; cp:sideEffectClass "external" ; cp:cost 12 ;
    cp:latencyMs 300 ; cp:locality "network" ; cp:approvalClass "low" ;
    cp:scope "tenant" .
"""


@dataclass
class Doors:
    """Two connectors, the operator, and a person denied one of the two."""

    graph: str
    shut: str
    open: str
    person: dict[str, Any]
    schema: dict[str, Any]


def _entries(connector: str) -> list[ConnectorPackEntryContent]:
    tool = ConnectorPackEntryContent(
        kind=PackEntryKind.TOOL,
        uri=f"tool://{connector}/find",
        name="find",
        media_type="application/json",
        body=json.dumps({"name": "find", "description": "find an order"}).encode(),
        input_schema=b'{"type":"object"}',
        annotations=PackAnnotations(schema_tokens=10),
    )
    greeting = {
        "schema_version": "1.0",
        "task": "greet",
        "type": "prompt",
        "source": connector,
        "instructions": {"core_directive": "Say hello."},
    }
    parts = [
        ConnectorPackEntryContent(
            kind=kind,
            uri=f"{scheme}://{connector}/{name}",
            name=name,
            media_type=media,
            body=body.encode(),
            output_schema=b'{"type":"string"}' if scheme == "resource" else None,
            annotations=PackAnnotations(),
        )
        for kind, scheme, name, media, body in (
            (
                PackEntryKind.PROMPT,
                "prompt",
                "hello",
                "application/json",
                json.dumps(greeting),
            ),
            (PackEntryKind.RESOURCE, "resource", "orders", "text/plain", "The orders."),
        )
    ]
    contract = CONTRACT.read_text(encoding="utf-8").replace("{connector}", connector)
    return [
        tool,
        *parts,
        ontology_entry(
            connector, "surface", SURFACE.format(ont=ONT, connector=connector)
        ),
        ontology_entry(connector, "contracts", contract),
    ]


def _job(connector: str) -> str:
    """The steps of a job, stated in the graph that is asked."""
    step, skill = f"urn:step:{connector}", f"skill://{connector}"
    return (
        f"INSERT DATA {{ <urn:job:{connector}> <{ONT}core#hasStep> <{step}> ."
        f" <{step}> <{ONT}core#needsSkill> <{skill}> ."
        f" <{skill}> <{ONT}connector-pack#providesCapability> <cap:{connector}:find> }}"
    )


async def _sparql(client: MedullaClient, doors: Doors, connector: str) -> bool:
    of = f"urn:scion:{connector}:Order"
    result = await client.rdf.sparql(f"SELECT ?p WHERE {{ <{of}> ?p ?o }}")
    return bool(result.rows)


async def _explained(client: MedullaClient, doors: Doors, connector: str) -> bool:
    of = f"urn:scion:{connector}:Order"
    text = f"SELECT ?p WHERE {{ <{of}> ?p ?o }}"
    result = await client.rdf.sparql(text, explain=True)
    return pack_graph(connector) in result.model_dump_json() or bool(result.rows)


async def _execution_answer(
    client: MedullaClient, doors: Doors, connector: str
) -> bool:
    params = {
        "request": {
            "task_iri": f"urn:scion:{connector}:task:close-ticket",
            "assembly": {
                "tenant_id": TEST_TENANT,
                "policy": {"policy": "default"},
                "candidates": {"kinds": ["tool"]},
                "requirements": {},
            },
        }
    }
    opaque = await storage.send_agent_execution_answer(client, params, doors.graph)
    steps = storage.decode_agent_execution_answer(opaque).parts.steps
    if steps.status != "answer":
        assert "find_ticket" not in steps.model_dump_json(), steps
        return False
    return bool(steps.value["contract_steps"])


def _value(answer: dict[str, Any]) -> dict[str, Any]:
    return (answer["records"][0].get("answer") or {}).get("value") or {}


async def _usage_guidance(client: MedullaClient, doors: Doors, connector: str) -> bool:
    request = dc.usage_guidance_request(
        TEST_TENANT,
        f"door-{uuid.uuid4().hex[:8]}",
        f"mcp-server://{connector}",
        f"urn:job:{connector}",
        doors.schema,
        graph=doors.graph,
        servers=[doors.shut, doors.open],
    )
    try:
        answer = await dc.DecisionClient(client=client).decide(request)
    except EngineResponseError as refused:
        assert "GUIDANCE" in str(refused), refused
        return False
    tools = [step.get("tool") for step in _value(answer).get("steps", [])]
    return f"mcp:{connector}/tool/find" in tools


Door = Callable[[MedullaClient, Doors, str], Awaitable[bool]]

#: The doors whose answer is made from the graphs of all packs.
OVER_ALL: dict[str, Door] = {
    "sparql": _sparql,
    "sparql_explain": _explained,
    "execution_answer": _execution_answer,
    "usage_guidance": _usage_guidance,
}


async def _set_up(doors: Doors) -> None:
    system = await connect()
    try:
        await establish_commons_generation(system)
        doors.schema.update(await publish_schema(system))
        await system.tenants.create(doors.graph)
    finally:
        await system.close()
    client = await connect(doors.graph)
    try:
        for connector in (doors.shut, doors.open):
            result = await import_entries(client, connector, _entries(connector))
            assert result["result"] == "imported", result
            await attach_pack(client, connector)
    finally:
        await client.close()


@pytest.fixture(scope="module")
def doors() -> Iterator[Doors]:
    suffix = uuid.uuid4().hex[:8]
    person = f"service:door-{suffix}"
    found = Doors(
        graph=f"doors-{suffix}",
        shut=f"shut-{suffix}",
        open=f"open-{suffix}",
        person=request_context(agent_id=person),
        schema={},
    )
    asyncio.run(_set_up(found))
    asyncio.run(_deny(found, person, f"suite:door-{suffix}"))
    yield found


async def _deny(doors: Doors, person: str, role: str) -> None:
    system = await connect()
    try:
        await system.rbac.add_role(role)
        packs = [pack_graph(name) for name in (doors.shut, doors.open)]
        for graph in ("__commons__", doors.graph, *packs):
            await system.rbac.add_grant(role, {"Graph": graph}, "Read", "Allow")
        await system.rbac.add_grant(role, {"Graph": doors.graph}, "Write", "Allow")
        await system.rbac.add_grant(role, {"Graph": packs[0]}, "Read", "Deny")
        await system.consensus.register_identity(
            person,
            "Agent",
            [],
            [role],
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
    finally:
        await system.close()
    # The person states the jobs: nobody but the operator sees the rows of another one.
    client = await connect(doors.graph, context=doors.person)
    try:
        for connector in (doors.shut, doors.open):
            await client.apply_mutation(SPARQL_UPDATE_EVENT, _job(connector))
    finally:
        await client.close()


@pytest.mark.parametrize("door", OVER_ALL)
def test_a_denied_pack_is_in_no_answer_over_all_packs(doors: Doors, door: str) -> None:
    ask = OVER_ALL[door]

    async def exercise() -> None:
        system = await connect(doors.graph)
        person = await connect(doors.graph, context=doors.person)
        try:
            deadline = time.monotonic() + 180
            for connector in (doors.shut, doors.open):
                while not await ask(system, doors, connector):
                    assert time.monotonic() < deadline, f"no answer of {connector}"
                    await asyncio.sleep(0.5)
            assert await ask(person, doors, doors.open)
            assert not await ask(person, doors, doors.shut)
        finally:
            await person.close()
            await system.close()

    asyncio.run(exercise())


ONE_ROW = "SELECT ?s WHERE { ?s ?p ?o } LIMIT 1"
Named = Callable[[MedullaClient, str], Awaitable[Any]]

#: The doors that read the graph the caller names; each is asked for a pack graph.
BY_NAME: dict[str, Named] = {
    "nodes": lambda c, graph: c.nodes.list(),
    "label": lambda c, graph: c.nodes.list_by_label("Tool"),
    "sparql": lambda c, graph: c.rdf.sparql(ONE_ROW),
    "uql": lambda c, graph: c.query.uql("MATCH () |> LIMIT 1"),
    "text": lambda c, graph: c.query.uql("MATCH () |> TEXT 'order' |> LIMIT 1"),
    "sql": lambda c, graph: c.query.sql("SELECT id FROM nodes LIMIT 1"),
    "cypher": lambda c, graph: c.query.cypher_read("MATCH (n) RETURN n.id LIMIT 1"),
    "vector": lambda c, graph: c.graph.semantic_search([1.0, 0.0], 1),
}
#: The doors that read several graphs; each is asked for its own and a pack graph.
BESIDE: dict[str, Named] = {
    "union": lambda c, graph: c.nodes.list_by_label_union(
        "Class", [c._graph_name, graph]
    ),
    "sparql_of": lambda c, graph: c.rdf.sparql(ONE_ROW, graph=graph),
    # The client refuses a graph that is no IRI here, so the request goes out as it is.
    "default_graph": lambda c, graph: c._send(
        "Sparql", {"query": ONE_ROW, "default_graph_uris": [c._graph_name, graph]}
    ),
    "named_graph": lambda c, graph: c._send(
        "Sparql",
        {
            "query": "SELECT ?s WHERE { GRAPH ?g { ?s ?p ?o } } LIMIT 1",
            "named_graph_uris": [graph],
        },
    ),
}


@pytest.mark.parametrize("door", [*BY_NAME, *BESIDE])
def test_a_denied_pack_is_refused_by_name(doors: Doors, door: str) -> None:
    async def ask(connector: str) -> Any:
        graph = pack_graph(connector)
        bound = graph if door in BY_NAME else doors.graph
        client = await connect(bound, context=doors.person)
        try:
            return await {**BY_NAME, **BESIDE}[door](client, graph)
        finally:
            await client.close()

    asyncio.run(ask(doors.open))
    with pytest.raises(EngineResponseError) as refused:
        asyncio.run(ask(doors.shut))
    assert "ACCESS_DENIED" in str(refused.value), refused.value


#: The feature schema that a question names.
SCHEMAS: dict[str, Any] = {}
KINDS = ["tool", "mcp_prompt", "mcp_resource"]


def _library(op: str, **request: Any) -> Named:
    """The library asked with `op`; `ID` and `SERVER` stand for the connector."""

    def filled(connector: str) -> dict[str, Any]:
        known = {"ID": f"mcp:{connector}/tool/find", "SERVER": connector}
        return {
            key: known.get(value, value) if isinstance(value, str) else value
            for key, value in request.items()
        }

    async def ask(client: MedullaClient, connector: str) -> Any:
        body = {"tenant_id": TEST_TENANT, **filled(connector)}
        flat = op in ("current", "history")
        asked = {"op": op, **body} if flat else {"op": op, "request": body}
        return await client._send("AgentComponent", {"op": asked})

    return ask


async def _whole_library(client: MedullaClient, connector: str) -> Any:
    """Every page of the library's tools, prompts and resources."""
    pages, cursor = [], None
    while True:
        page = await _library("search", kinds=KINDS, limit=2, cursor=cursor)(
            client, connector
        )
        pages.append([entry["component_id"] for entry in page["entries"]])
        cursor = page.get("next_cursor")
        if cursor is None:
            return [
                name for page in pages for name in page if f"mcp:{connector}/" in name
            ]


async def _tool_list(client: MedullaClient, connector: str) -> Any:
    op = {"operation": "list", "tenant_id": TEST_TENANT, "kind": "tool", "limit": 200}
    page = await client._send("AgentLibrary", {"op": op})
    return [each for each in page["entries"] if f"mcp:{connector}/" in str(each)]


async def _tool_get(client: MedullaClient, connector: str) -> Any:
    name = f"mcp:{connector}/tool/find"
    op = {"operation": "get", "tenant_id": TEST_TENANT, "kind": "tool", "id": name}
    return await client._send("AgentLibrary", {"op": op})


async def _tool_search(client: MedullaClient, connector: str) -> Any:
    request = dc.tool_assignment_request(
        TEST_TENANT,
        "door.tools",
        SCHEMAS,
        task_text="find an order",
        servers=[connector],
    )
    record = (await client._send("Decide", {"request": request}))["records"][0]
    facts = [each["fact"] for each in record["premises"]]
    return record["outcome"], [fact for fact in facts if "tool" in fact]


#: The doors of the library of agents, tools, prompts and resources.
LIBRARY: dict[str, Named] = {
    "search": _whole_library,
    "search_server": _library("search", kinds=KINDS, server_name="SERVER"),
    "current": _library("current", component_id="ID"),
    "history": _library("history", component_id="ID"),
    "content": _library("content", component_id="ID"),
    "content_of": _library("content", component_id="ID", entry_revision=1),
    "tool_list": _tool_list,
    "tool_get": _tool_get,
    "tool_search": _tool_search,
}


@pytest.mark.parametrize("door", LIBRARY)
def test_a_denied_pack_answers_in_the_library_as_one_nobody_imported(
    doors: Doors, door: str
) -> None:
    """The person hears of it what it hears of a connector that is not there."""
    SCHEMAS.update(doors.schema)

    async def told(client: MedullaClient, connector: str) -> str:
        try:
            answer = str(await LIBRARY[door](client, connector))
        except EngineResponseError as refused:
            answer = f"refused: {refused}"
        return answer.replace(connector, "CONNECTOR")

    async def exercise() -> None:
        system = await connect(doors.graph)
        person = await connect(doors.graph, context=doors.person)
        gone = f"gone-{uuid.uuid4().hex[:8]}"
        try:
            deadline = time.monotonic() + 180
            nobody = await told(person, gone)
            for connector in (doors.shut, doors.open):
                while await told(system, connector) == nobody:
                    assert time.monotonic() < deadline, f"no answer of {connector}"
                    await asyncio.sleep(0.5)
            assert await told(person, doors.open) != nobody
            assert await told(person, doors.shut) == nobody
        finally:
            await person.close()
            await system.close()

    asyncio.run(exercise())


#: The doors that read one graph and no pack beside it, whoever asks.
OF_ONE_GRAPH: dict[str, Callable[[MedullaClient], Awaitable[Any]]] = {
    "uql": lambda c: c.query.uql("MATCH () |> LIMIT 1000"),
    "sql": lambda c: c.query.sql("SELECT id FROM nodes"),
    "cypher": lambda c: c.query.cypher_read("MATCH (n) RETURN n.id"),
    "text": lambda c: c.query.uql("MATCH () |> TEXT 'order' |> LIMIT 1000"),
    "vector": lambda c: c.graph.semantic_search([1.0, 0.0], 1000),
}


@pytest.mark.parametrize("door", OF_ONE_GRAPH)
def test_a_read_of_one_graph_has_no_statement_of_a_pack(
    doors: Doors, door: str
) -> None:
    async def exercise() -> str:
        client = await connect(doors.graph, context=doors.person)
        try:
            return str(await OF_ONE_GRAPH[door](client))
        finally:
            await client.close()

    answer = asyncio.run(exercise())
    for connector in (doors.shut, doors.open):
        assert f"urn:scion:{connector}:Order" not in answer
        assert pack_graph(connector) not in answer
