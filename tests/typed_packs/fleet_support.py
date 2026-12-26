"""A fleet of connector packs in an engine of its own, and what its packs say.

What a test expects is written by hand here (:func:`small_fleet`) or read from the
packs themselves (:func:`counts`), never asked of the engine. With
``MEDULLA_TEST_PACKS`` the same tests run over a folder of real packs. Such a folder
holds one ``NAME.gz`` per pack: a line of JSON
(``{"pack": {"connector", "archive": {"server", "entries"}}}``) and then the bytes its
sections address. Its ``questions.json``, a list of
``{"name", "sparql" | "sql", "rows"}``, says what each question has to answer, and its
``stated.json`` names the connector of each class and access contract. Both are made
from the packs with a reader that is no part of the engine.
"""

from __future__ import annotations

import asyncio
import contextlib
import gzip
import json
import os
import time
import uuid
from collections import Counter
from collections.abc import Iterator
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from _sparql_solutions import solution_values
from conftest import (
    TEST_TENANT,
    _start_engine,
    request_context,
    second_tenant_engine,
    stop_server,
    wait_for_server,
)
from ontology_pack_support import import_entries
from test_connector_pack_planted import _context, pack_admin_client

from medulla import ConnectorPackClient, ConnectorPackEntryContent
from medulla.client import MedullaClient, SyncMedullaClient
from medulla.generated.agent_component import (
    AgentComponentKind,
    AgentComponentSearchRequest,
)
from medulla.generated.connector_pack import (
    ConnectorPackDescribeRequest,
    PackAnnotations,
    PackEntryKind,
    PackRef,
)
from medulla.generated.digest import framed_sha256
from medulla.generated.storage import send_agent_component_search

# The kinds of component that an entry of a pack becomes.
KINDS = [
    AgentComponentKind.TOOL,
    AgentComponentKind.SKILL,
    AgentComponentKind.MCP_PROMPT,
    AgentComponentKind.MCP_RESOURCE,
    AgentComponentKind.ONTOLOGY,
    AgentComponentKind.SHAPES,
    AgentComponentKind.SCHEMA,
]
SECRET = "test-medulla-secret"  # sanitizer:ignore
PACKS = os.environ.get("MEDULLA_TEST_PACKS")
GRAPH = "fleet"
ONTOLOGY = "https://knuckles-team.github.io/ontology/"
PREFIXES = f"""
PREFIX rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#>
PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
PREFIX owl: <http://www.w3.org/2002/07/owl#>
PREFIX core: <{ONTOLOGY}core#>
PREFIX cat: <{ONTOLOGY}catalog#>
PREFIX cp: <{ONTOLOGY}connector-pack#>
PREFIX sc: <{ONTOLOGY}surface-contract#>
PREFIX access: <{ONTOLOGY}access#>
PREFIX sh: <http://www.w3.org/ns/shacl#>
"""
#: The kinds that are counted, with the relation and the catalog class that show them.
RELATIONS = {
    "tool": ("connector_tools", "ToolAsset"),
    "skill": ("connector_skills", "SkillAsset"),
    "prompt": ("connector_prompts", "PromptAsset"),
    "resource": ("connector_resources", "ResourceAsset"),
    "template": ("agent_templates", "AgentTemplateAsset"),
}


@dataclass(frozen=True)
class Pack:
    connector: str
    entries: tuple[ConnectorPackEntryContent, ...]


@dataclass
class Question:
    name: str
    text: str
    rows: list[tuple[str, ...]]
    sql: bool = False


@dataclass
class Fleet:
    packs: list[Pack]
    questions: list[Question] = field(default_factory=list)
    #: The connector that states each term, by the type of the term.
    stated: dict[str, dict[str, str]] = field(default_factory=dict)


def _entry(
    kind: PackEntryKind,
    uri: str,
    name: str,
    body: str | dict[str, Any],
    facts: dict[str, Any] | None = None,
    media_type: str = "application/json",
) -> ConnectorPackEntryContent:
    text = body if isinstance(body, str) else json.dumps(body, sort_keys=True)
    return ConnectorPackEntryContent(
        kind=kind,
        uri=uri,
        name=name,
        media_type=media_type,
        body=text.encode(),
        annotations=PackAnnotations.model_validate(facts or {}),
        input_schema=b'{"type":"object"}' if kind is PackEntryKind.TOOL else None,
        output_schema=b'{"type":"object"}' if kind is PackEntryKind.RESOURCE else None,
    )


def _tool(connector: str, name: str, **facts: Any) -> ConnectorPackEntryContent:
    body = {"name": name, "description": f"Does {name}."}
    return _entry(PackEntryKind.TOOL, f"tool://{connector}/{name}", name, body, facts)


def _skill(name: str) -> ConnectorPackEntryContent:
    body = f"---\nname: {name}\ndescription: How it is done.\n---\n# {name}\n"
    uri = f"skill://{name}/SKILL.md"
    return _entry(PackEntryKind.SKILL, uri, name, body, media_type="text/markdown")


def _prompt(connector: str, name: str, agent: dict[str, Any] | None = None):
    body: dict[str, Any] = {
        "schema_version": "1.0",
        "task": name,
        "type": "prompt",
        "source": connector,
        "instructions": {"core_directive": "Look after the work."},
        "name": name,
        "title": name,
        "description": "Looks after the work.",
        "identity": {"role": "Clerk", "goal": "The work is done"},
    }
    if agent:
        body["agent"] = agent
    return _entry(PackEntryKind.PROMPT, f"prompt://{connector}/{name}", name, body)


def _resource(connector: str, name: str) -> ConnectorPackEntryContent:
    return _entry(PackEntryKind.RESOURCE, f"data://{connector}/{name}", name, {"a": 1})


def _turtle(
    connector: str, statements: str, kind: PackEntryKind = PackEntryKind.ONTOLOGY
) -> ConnectorPackEntryContent:
    own = f"@prefix own: <urn:scion:{connector}:class:> .\n"
    own += f"@prefix tool: <urn:scion:{connector}:tool:> .\n"
    own += f"@prefix place: <urn:scion:{connector}:location:> .\n"
    prefixes = PREFIXES.replace("PREFIX", "@prefix").replace(">\n", "> .\n")
    uri = f"{kind.value}://{connector}/{kind.value}.ttl"
    if kind is PackEntryKind.SEED_PART:
        uri = "seed://catalog"
    text = prefixes + own + statements
    return _entry(kind, uri, uri, text, media_type="text/turtle")


def small_fleet() -> Fleet:
    """Four connectors, each answer known by hand.

    The classes of ``fleet-people`` reach ``core:Person`` over ``core:Contractor1099``
    alone, which no pack states: only the tree of the core leads there.
    """
    paid = {"currency": "EUR", "per_call_micros": 20_000}
    books, people, hosts, plain = (
        "fleet-books",
        "fleet-people",
        "fleet-hosts",
        "fleet-plain",
    )
    packs = [
        Pack(
            books,
            (
                _tool(books, "list_invoices", read_only_hint=True),
                _tool(
                    books,
                    "delete_invoice",
                    read_only_hint=False,
                    destructive_hint=True,
                    required_scopes=["books:write"],
                ),
                _tool(books, "send_invoice", read_only_hint=False, cost=paid),
                _skill("fleet-books-how"),
                _prompt(
                    books,
                    "bookkeeper",
                    {
                        "kind": "worker",
                        "tools": ["list_invoices"],
                        "skills": ["fleet-books-how"],
                        "outputs": ["A list."],
                    },
                ),
                _turtle(
                    books,
                    "own:Bill a owl:Class ; rdfs:subClassOf core:PurchaseInvoice .\n"
                    "own:PaidBill a owl:Class ; rdfs:subClassOf own:Bill .\n"
                    "place:bills a sc:DataLocation ; sc:holdsClass own:PaidBill ;"
                    " sc:readTool tool:list_invoices .\n"
                    "tool:delete_invoice sc:writesClass own:PaidBill .\n"
                    "tool:send_invoice sc:writesClass own:Bill .\n",
                ),
            ),
        ),
        Pack(
            people,
            (
                _tool(people, "list_clerks", read_only_hint=True),
                _tool(people, "change_clerk"),
                _resource(people, "clerks"),
                _turtle(
                    people,
                    "own:Clerk a owl:Class ; rdfs:subClassOf core:Contractor1099 .\n"
                    "own:HeadClerk a owl:Class ; rdfs:subClassOf own:Clerk .\n"
                    "place:clerks a sc:DataLocation ; sc:holdsClass own:HeadClerk ;"
                    " sc:readTool tool:list_clerks .\n"
                    "own:clerks a access:AccessContract ; access:classIri own:Clerk ;"
                    f' access:sourceId "{people}" ; access:entity "clerk" ;'
                    ' access:keyField "id" ; access:accessKind "mcp_tool" ;'
                    ' access:operation "list_clerks" ; access:pagination "none" .\n',
                ),
                _turtle(
                    people,
                    "own:ClerkShape a sh:NodeShape ; sh:targetClass own:Clerk .\n",
                    PackEntryKind.SHAPES,
                ),
                _turtle(
                    people,
                    "own:readClerks a sc:ToolUseContract ;"
                    " sc:forTask own:clerkTask .\n",
                    PackEntryKind.SEED_PART,
                ),
            ),
        ),
        Pack(
            hosts,
            (
                _tool(
                    hosts,
                    "restart_container",
                    read_only_hint=False,
                    destructive_hint=False,
                    required_scopes=["hosts:control"],
                    requires_capabilities=["cap:container-runtime"],
                    side_effects="external_write",
                ),
                _skill("fleet-hosts-how"),
                _prompt(hosts, "plain-text"),
                _turtle(
                    hosts,
                    "own:Container a owl:Class ;"
                    " rdfs:subClassOf core:ConfigurationItem .\n",
                ),
            ),
        ),
        Pack(plain, (_tool(plain, "ping"),)),
    ]
    tool = "urn:scion:{}:tool:{}".format
    own = "urn:scion:{}:class:{}".format
    core = f"{ONTOLOGY}core#"
    questions = [
        Question(
            "tools that write an invoice or a kind of it",
            "SELECT DISTINCT ?tool WHERE {"
            " ?class rdfs:subClassOf* core:PurchaseInvoice ."
            " ?tool sc:writesClass ?class }",
            [(tool(books, "delete_invoice"),), (tool(books, "send_invoice"),)],
        ),
        Question(
            "tools that read data about people",
            "SELECT DISTINCT ?tool WHERE { ?class rdfs:subClassOf* core:Person ."
            " ?place sc:holdsClass ?class ; sc:readTool ?tool }",
            [(tool(people, "list_clerks"),)],
        ),
        Question(
            "the classes of the packs under a person",
            "SELECT DISTINCT ?class WHERE { ?class a owl:Class ;"
            " rdfs:subClassOf+ core:Person }",
            [(own(people, "Clerk"),), (own(people, "HeadClerk"),)],
        ),
        Question(
            "what leads from a head clerk to a person",
            f"SELECT DISTINCT ?over WHERE {{ <{own(people, 'HeadClerk')}>"
            " rdfs:subClassOf+ ?over . ?over rdfs:subClassOf* core:Person }",
            [
                (own(people, "Clerk"),),
                (f"{core}Contractor1099",),
                (f"{core}Person",),
            ],
        ),
        Question(
            "what a restart of a container needs",
            "SELECT connector, name, required_scopes, requires_capabilities,"
            " side_effects FROM connector_tools WHERE name LIKE '%restart%'",
            [
                (
                    hosts,
                    "restart_container",
                    '["hosts:control"]',
                    '["cap:container-runtime"]',
                    "external_write",
                )
            ],
            sql=True,
        ),
        Question(
            "tools that delete or cost money",
            "SELECT name FROM connector_tools WHERE destructive OR cost IS NOT NULL",
            [("delete_invoice",), ("send_invoice",)],
            sql=True,
        ),
        Question(
            "tools that do not say whether they delete, and what they cost",
            "SELECT count(*) - count(destructive) AS deletes,"
            " count(*) - count(cost) AS cost FROM connector_tools",
            [("5", "6")],
            sql=True,
        ),
        Question(
            "the agent that lists invoices",
            "SELECT t.template_id, t.startable FROM agent_templates t"
            " JOIN agent_template_tools u ON u.template_id = t.template_id"
            " WHERE u.tool = 'list_invoices'",
            [(f"{books}/bookkeeper", "True")],
            sql=True,
        ),
    ]
    stated = {
        "owl:Class": {
            own(books, "Bill"): books,
            own(books, "PaidBill"): books,
            own(people, "Clerk"): people,
            own(people, "HeadClerk"): people,
            own(hosts, "Container"): hosts,
        },
        "access:AccessContract": {own(people, "clerks"): people},
    }
    return Fleet(packs, questions, stated)


def _read_pack(path: Path) -> Pack:
    raw = gzip.decompress(path.read_bytes())
    cut = raw.index(b"\n")
    pack, data = json.loads(raw[:cut])["pack"], raw[cut + 1 :]

    def section(place: dict[str, Any] | None) -> bytes | None:
        if place is None:
            return None
        return data[place["offset"] : place["offset"] + place["length"]]

    entries = tuple(
        ConnectorPackEntryContent(
            kind=PackEntryKind(entry["kind"]),
            uri=entry["uri"],
            name=entry["name"],
            media_type=entry["media_type"],
            body=section(entry["body"]) or b"",
            input_schema=section(entry["input_schema"]),
            output_schema=section(entry["output_schema"]),
            annotations=PackAnnotations.model_validate(entry["annotations"]),
            references=tuple(PackRef.model_validate(r) for r in entry["references"]),
        )
        for entry in pack["archive"]["entries"]
    )
    return Pack(pack["connector"], entries)


def the_fleet() -> Fleet:
    if not PACKS:
        return small_fleet()
    folder = Path(PACKS)
    asked = json.loads((folder / "questions.json").read_text())
    questions = [
        Question(
            one["name"],
            one.get("sparql") or one["sql"],
            [tuple(row) for row in one["rows"]],
            sql="sql" in one,
        )
        for one in asked
    ]
    stated = json.loads((folder / "stated.json").read_text())
    packs = [_read_pack(path) for path in sorted(folder.glob("*.gz"))]
    return Fleet(packs, questions, stated)


def _makes_a_template(entry: ConnectorPackEntryContent) -> bool:
    if entry.kind is not PackEntryKind.PROMPT:
        return False
    try:
        return bool(json.loads(entry.body).get("agent"))
    except (ValueError, AttributeError):
        return False


def counts(pack: Pack) -> Counter[str]:
    """How many entries of each kind the pack holds."""
    found = Counter(entry.kind.value for entry in pack.entries)
    found["template"] = sum(map(_makes_a_template, pack.entries))
    return +found


async def _load(socket_path: str, packs: list[Pack]) -> None:
    client = await MedullaClient.connect(
        socket_path=socket_path,
        auth_secret=SECRET,
        verified_context=request_context(),
    )
    importer = await pack_admin_client(
        socket_path=socket_path, tenant=TEST_TENANT, auth_secret=SECRET
    )
    try:
        await client.tenants.create(GRAPH)
        for pack in packs:
            result = await import_entries(client, pack.connector, list(pack.entries))
            assert result["result"] == "imported", (pack.connector, result)
        library = ConnectorPackClient(importer)
        held = await _held(library)
        key = f"fleet:describe:{uuid.uuid4().hex}"
        statements = [
            {
                "connector": connector,
                "pack_digest": pack.pack_digest,
                "server_version": pack.server_package_version,
                "receipt": {
                    "receipt_id": f"receipt:{connector}",
                    "evidence_digest": pack.pack_digest,
                    "admitted_at_ms": 1,
                },
            }
            for connector, pack in held.items()
        ]
        request = ConnectorPackDescribeRequest.model_validate(
            {"context": _context(key), "graph": GRAPH, "statements": statements}
        )
        described = await ConnectorPackClient(client).describe(
            request, idempotency_key=key
        )
        refused = [one for one in described.outcomes if one.outcome != "accepted"]
        assert not refused, refused
        await _until_written(library, len(packs))
    finally:
        await importer.close()
        await client.close()


async def _held(library: ConnectorPackClient) -> dict[str, Any]:
    held, after = {}, None
    while True:
        page = await library.overview(tenant_id=TEST_TENANT, after=after)
        held |= {row.connector: row.held for row in page.connectors if row.held}
        after = page.next
        if after is None:
            return held


async def _until_written(library: ConnectorPackClient, connectors: int) -> None:
    deadline = time.monotonic() + 300 + 10 * connectors
    while True:
        held = await _held(library)
        failed = {name: p.failed_detail for name, p in held.items() if p.failed_detail}
        assert not failed, failed
        waiting = [n for n, p in held.items() if p.catalog.value != "written"]
        if not waiting:
            assert len(held) == connectors
            return
        assert time.monotonic() < deadline, f"not written: {waiting}"
        await asyncio.sleep(0.5)


def pack_graph(connector: str) -> str:
    """The name of the graph a pack is kept in."""
    domain = b"eg/connector-pack-projection-graph/v1"
    digest = framed_sha256(domain, [TEST_TENANT.encode(), connector.encode()])
    return f"pack__{digest.removeprefix('sha256:')}"


@dataclass
class Asker:
    """One connection that asks questions of the fleet."""

    client: SyncMedullaClient
    socket_path: str

    def sparql(self, text: str) -> list[tuple[str, ...]]:
        rows = solution_values(self.client.rdf.sparql(PREFIXES + text))
        return sorted(tuple(str(cell) for cell in row.values()) for row in rows)

    def sql(self, text: str) -> list[tuple[str, ...]]:
        rows = self.client.query.sql(text)
        return sorted(tuple(_shown(cell) for cell in row.values()) for row in rows)

    def ask(self, question: Question) -> list[tuple[str, ...]]:
        return (self.sql if question.sql else self.sparql)(question.text)

    def answers(self, questions: list[Question]) -> dict[str, list[tuple[str, ...]]]:
        return {question.name: self.ask(question) for question in questions}

    def components(self) -> Counter[tuple[str, str]]:
        """What the store holds of each connector, by the kind in its ids."""

        async def read() -> Counter[tuple[str, str]]:
            client = await MedullaClient.connect(
                socket_path=self.socket_path,
                auth_secret=SECRET,
                verified_context=request_context(),
            )
            found: Counter[tuple[str, str]] = Counter()
            cursor = None
            try:
                while True:
                    request = AgentComponentSearchRequest(
                        tenant_id=TEST_TENANT,
                        kinds=KINDS,
                        limit=256,
                        cursor=cursor,
                    )
                    page = await send_agent_component_search(client, request)
                    for entry in page.entries:
                        if entry.component_id.startswith("mcp:"):
                            connector, kind = entry.component_id[4:].split("/")[:2]
                            found[connector, kind] += 1
                    cursor = page.next_cursor
                    if cursor is None:
                        return found
            finally:
                await client.close()

        return asyncio.run(read())


def _shown(cell: Any) -> str:
    return json.dumps(cell) if isinstance(cell, (list, dict)) else str(cell)


def _connect(socket_path: str, context: dict[str, Any] | None = None) -> Asker:
    client = SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret=SECRET,
        graph_name=GRAPH,
        verified_context=context or request_context(),
    )
    return Asker(client, socket_path)


@contextlib.contextmanager
def asker(socket_path: str, context: dict[str, Any] | None = None) -> Iterator[Asker]:
    """A connection to the fleet, as the operator or as the person of ``context``."""
    found = _connect(socket_path, context)
    try:
        yield found
    finally:
        found.client.close()


@contextlib.contextmanager
def loaded(folder: Path, packs: list[Pack]) -> Iterator[Asker]:
    """An engine of its own that has just imported ``packs`` in this order."""
    with second_tenant_engine(folder, TEST_TENANT) as engine:
        asyncio.run(_load(engine.socket_path, packs))
        with asker(engine.socket_path) as found:
            yield found


@contextlib.contextmanager
def restarted(folder: Path) -> Iterator[Asker]:
    """The engine of ``folder`` after a start; the connection asked nothing yet."""
    config = {"MEDULLA_TENANT": TEST_TENANT}
    process, socket_path, log_path = _start_engine(folder, "solo", config)
    try:
        wait_for_server(process, socket_path, name="solo", log_path=log_path)
        with asker(socket_path) as found:
            yield found
    finally:
        stop_server(process, name="solo", log_path=log_path)
