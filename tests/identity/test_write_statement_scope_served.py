"""A write statement sees and changes only what its caller may.

MEDULLA-IDENTITY-R760.9.
"""

from __future__ import annotations

import hashlib
import os
import re
import uuid
from collections.abc import Iterator
from dataclasses import dataclass

import msgpack
import pytest
from _harness_envelope import governed_fields
from _sparql_solutions import solution_values

from identity.row_sight_setup import register_marking
from medulla.client import EngineResponseError, SyncMedullaClient

try:
    from conftest import (
        NAMED_ACTIONS,
        register_administrators,
        register_commons_agents,
        request_context,
        tenant_request_context,
    )
except ModuleNotFoundError:  # package-root import
    from tests.conftest import (
        NAMED_ACTIONS,
        register_administrators,
        register_commons_agents,
        request_context,
        tenant_request_context,
    )

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R760.9")

UPDATE = "sparql_http_update_v1"
LABEL = "http://www.w3.org/2004/02/skos/core#prefLabel"
NOTE = "http://www.w3.org/2004/02/skos/core#note"
RDF_TYPE = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type"
OWNER, OTHER = "scope-owner", "scope-other"
#: The owner lets everybody who reads the row change it (MEDULLA-IDENTITY-R760.35).
FOR_ALL = {"_shared_scope": "org", "_grant_rights": {"*": "write"}}


def _connect(graph: str, context: dict[str, object]) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=context,
    )


@dataclass
class Scene:
    """One graph that two agents of a tenant read and write."""

    graph: str
    admin: SyncMedullaClient
    owner: SyncMedullaClient
    other: SyncMedullaClient
    tag: str

    def iri(self, name: str) -> str:
        return f"<urn:scope:{self.tag}:{name}>"

    def add_private(self, name: str, text: str) -> str:
        node = self.iri(name)
        self.owner.nodes.add(
            node, {"type": "urn:scope:Note", "_shared_scope": "private", LABEL: text}
        )
        return node

    def labels(self, client: SyncMedullaClient, node: str) -> list[str]:
        rows = client.rdf.sparql(f"SELECT ?l WHERE {{ {node} <{LABEL}> ?l }}")
        return sorted(row["l"] for row in solution_values(rows))

    def update(self, client: SyncMedullaClient, text: str) -> dict:
        return client.apply_mutation(UPDATE, text)


@pytest.fixture
def scene() -> Iterator[Scene]:
    graph = f"medulla-scope-{uuid.uuid4().hex}"
    admin = _connect(graph, request_context())
    admin.tenants.create(graph, graph_type="Global")
    register_commons_agents(OWNER, OTHER, graph=graph)
    owner = _connect(graph, request_context(agent_id=OWNER))
    other = _connect(graph, request_context(agent_id=OTHER))
    try:
        yield Scene(graph, admin, owner, other, uuid.uuid4().hex)
    finally:
        owner.close()
        other.close()
        try:
            admin.tenants.delete(graph)
        finally:
            admin.close()


def _outcome(call) -> object:
    """What a caller learns from one call: its counts, or the text of its refusal."""
    try:
        answer = call()
    except EngineResponseError as error:
        return str(error)
    if isinstance(answer, dict):
        return {key: answer.get(key) for key in ("inserted", "deleted", "triples")}
    return answer


PATTERNS = {
    "basic": "{node} <{label}> ?o",
    "variable-predicate": "{node} ?p ?o FILTER(?p = <{label}>)",
    "sub-select": "{{ SELECT ?o WHERE {{ {node} <{label}> ?o }} }}",
    "path": '{node} (<urn:scope:to>|<urn:scope:none>) ?to BIND("seen" AS ?o)',
    "exists": 'BIND("seen" AS ?o) FILTER EXISTS {{ {node} <{label}> ?x }}',
    "aggregate": "{{ SELECT ?o (COUNT(?x) AS ?n) WHERE "
    "{{ {node} <{label}> ?o . {node} <{label}> ?x }} GROUP BY ?o }}",
    "minus": 'BIND("seen" AS ?o) {node} <{label}> ?x MINUS {{ {node} <urn:none> ?x }}',
    "union": "{{ {node} <{label}> ?o }} UNION {{ {node} <urn:scope:none> ?o }}",
}


@pytest.mark.parametrize("shape", sorted(PATTERNS))
@pytest.mark.parametrize("target", ["own row", "new row"])
def test_a_where_clause_binds_only_rows_its_caller_may_read(
    scene: Scene, shape: str, target: str
) -> None:
    private = scene.add_private("private", "for the owner")
    scene.update(
        scene.owner,
        f"INSERT DATA {{ {private} <urn:scope:to> {scene.iri('to')} }}",
    )
    copy = scene.iri("copy")
    if target == "own row":
        scene.other.nodes.add(copy, {"type": "urn:scope:Note", **FOR_ALL})
    where = PATTERNS[shape].format(node=private, label=LABEL)
    statement = f"INSERT {{ {copy} <{LABEL}> ?o }} WHERE {{ {where} }}"

    report = scene.update(scene.other, statement)
    assert report["inserted"] == 0, report
    assert scene.labels(scene.other, copy) == []

    # The statement is well formed: it binds the row for the agent that may read it.
    assert scene.update(scene.owner, statement)["inserted"] == 1


def test_a_negated_pattern_does_not_tell_that_a_row_exists(scene: Scene) -> None:
    private = scene.add_private("private", "for the owner")
    absent = scene.iri("absent")
    for number, node in enumerate((private, absent)):
        mark = scene.iri(f"mark-{number}")
        report = scene.update(
            scene.other,
            f'INSERT {{ {mark} <{LABEL}> "no row" }} WHERE {{ '
            f'BIND("x" AS ?x) FILTER NOT EXISTS {{ {node} <{LABEL}> ?o }} }}',
        )
        assert report["inserted"] == 1, node


def test_a_private_row_does_not_travel_with_a_graph_copy(scene: Scene) -> None:
    private = scene.add_private("private", "for the owner")
    copy = f"urn:scope:{scene.tag}:copy"
    scene.admin.tenants.create(copy, graph_type="Global")
    try:
        # The writer needs write access to both graphs; one role grants the two.
        role = f"graph-access:{scene.graph}"
        for action in ("Read", "Write"):
            scene.admin.rbac.add_grant(role, {"Graph": copy}, action)
        mine = scene.iri("mine")
        # A graph copy takes triples, so both rows get theirs from an RDF write.
        scene.owner.rdf.add_triples(turtle=f'{private} <{NOTE}> "of the owner" .')
        scene.other.rdf.add_triples(turtle=f'{mine} <{LABEL}> "for all" .')
        scene.update(scene.other, f"ADD DEFAULT TO <{copy}>")
        reader = _connect(copy, request_context())
        try:
            rows = reader.rdf.sparql(f"SELECT ?p ?l WHERE {{ {private} ?p ?l }}")
            assert solution_values(rows) == []
            rows = reader.rdf.sparql(f"SELECT ?l WHERE {{ {mine} <{LABEL}> ?l }}")
            assert [row["l"] for row in solution_values(rows)] == ["for all"]
        finally:
            reader.close()
    finally:
        scene.admin.tenants.delete(copy)


CHANGES = {
    "update-delete-where": lambda s, c, n: s.update(c, f"DELETE WHERE {{ {n} ?p ?o }}"),
    "update-delete-data": lambda s, c, n: s.update(
        c, f'DELETE DATA {{ {n} <{LABEL}> "for the owner" }}'
    ),
    "update-modify": lambda s, c, n: s.update(
        c,
        f'DELETE {{ {n} <{LABEL}> ?o }} INSERT {{ {n} <{LABEL}> "changed" }} '
        f"WHERE {{ {n} <{LABEL}> ?o }}",
    ),
    "remove-triples": lambda s, c, n: c.rdf.remove_triples(
        turtle=f'{n} <{LABEL}> "for the owner" .'
    ),
}


@pytest.mark.parametrize("change", sorted(CHANGES))
def test_a_change_of_an_unreadable_row_answers_as_for_an_absent_row(
    scene: Scene, change: str
) -> None:
    private = scene.add_private("private", "for the owner")
    before = scene.admin.nodes.properties(private)
    run = CHANGES[change]
    unreadable = _outcome(lambda: run(scene, scene.other, private))
    absent = _outcome(lambda: run(scene, scene.other, scene.iri("absent")))
    assert unreadable == absent
    assert scene.admin.nodes.properties(private) == before


WRITES = {
    "add-triples": lambda s, c, n: c.rdf.add_triples(turtle=f'{n} <{NOTE}> "more" .'),
    "add-type": lambda s, c, n: c.rdf.add_triples(turtle=f"{n} a <urn:scope:Other> ."),
    "update-insert-data": lambda s, c, n: s.update(
        c, f'INSERT DATA {{ {n} <{NOTE}> "more" }}'
    ),
    "add-link": lambda s, c, n: c.rdf.add_triples(
        turtle=f'{s.iri("mine")} <{NOTE}> "mine" ; <urn:scope:to> {n} .'
    ),
    "update-insert-link": lambda s, c, n: s.update(
        c, f'INSERT DATA {{ {s.iri("mine")} <{NOTE}> "mine" ; <urn:scope:to> {n} }}'
    ),
}


@pytest.mark.parametrize("write", sorted(WRITES))
def test_a_write_onto_an_unreadable_row_follows_the_node_write_rule(
    scene: Scene, write: str
) -> None:
    private = scene.add_private("private", "for the owner")

    def stored() -> tuple[object, ...]:
        return (
            scene.admin.nodes.properties(private),
            scene.admin.nodes.count(),
            sorted(map(str, scene.admin.edges.list())),
        )

    before = stored()
    with pytest.raises(EngineResponseError) as by_node_write:
        scene.other.nodes.add(private, {"type": "urn:scope:Note"})
    with pytest.raises(EngineResponseError) as by_statement:
        WRITES[write](scene, scene.other, private)
    assert str(by_statement.value) == str(by_node_write.value)
    assert stored() == before


ACCESS_KEYS = ("_owner_id", "_shared_scope", "_grants", "_visibility", "tenant")


@pytest.mark.parametrize("erasure", ["delete-where", "delete-other-predicates"])
def test_a_statement_never_changes_who_may_read_a_row(
    scene: Scene, erasure: str
) -> None:
    private = scene.add_private("private", "for the owner")
    access = {
        key: value
        for key, value in scene.admin.nodes.properties(private).items()
        if key in ACCESS_KEYS
    }
    assert access["_shared_scope"] == "private"
    keep = "" if erasure == "delete-where" else f"FILTER(?p != <{LABEL}>)"
    scene.update(
        scene.owner,
        f"DELETE {{ {private} ?p ?o }} WHERE {{ {private} ?p ?o {keep} }}",
    )
    stored = scene.admin.nodes.properties(private)
    assert {k: v for k, v in stored.items() if k in ACCESS_KEYS} == access
    assert scene.labels(scene.other, private) == []


def test_the_access_keys_of_a_row_are_no_statements(scene: Scene) -> None:
    private = scene.add_private("private", "for the owner")
    rows = scene.owner.rdf.sparql(f"SELECT ?p WHERE {{ {private} ?p ?o }}")
    predicates = {row["p"].strip("<>") for row in solution_values(rows)}
    assert LABEL in predicates
    assert predicates.isdisjoint(ACCESS_KEYS)


def test_a_row_an_update_creates_belongs_to_the_agent_that_ran_it(scene: Scene) -> None:
    node = scene.iri("mine")
    scene.update(scene.owner, f'INSERT DATA {{ {node} <{LABEL}> "for the owner" }}')
    stored = scene.admin.nodes.properties(node)
    assert stored["_owner_id"] == OWNER
    assert scene.labels(scene.other, node) == ["for the owner"]
    scene.owner.nodes.add(node, {**stored, "_shared_scope": "private"})
    assert scene.labels(scene.owner, node) == ["for the owner"]
    assert scene.labels(scene.other, node) == []


CLEARS = {
    "clear-default": lambda s, c: s.update(c, "CLEAR DEFAULT"),
    "clear-all": lambda s, c: s.update(c, "CLEAR ALL"),
    "drop-default": lambda s, c: s.update(c, "DROP DEFAULT"),
    "clear-silent": lambda s, c: s.update(c, "CLEAR SILENT DEFAULT"),
    "drop-named-graph": lambda s, c: c.rdf.drop_named_graph(s.graph),
    "clear-graph": lambda s, c: c.graph.clear(),
    "envelope-clear": lambda s, c: c.changes.apply(
        _envelope(s.graph, ("ClearGraph", None))
    ),
}


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.parametrize("clear", sorted(CLEARS))
def test_nobody_clears_a_graph_with_a_marking_the_request_lacks(
    scene: Scene, clear: str
) -> None:
    marking = f"clear-{scene.tag}"
    holder = _connect(scene.graph, request_context(scopes=["*", f"marking:{marking}"]))
    try:
        register_marking(holder, marking)
        node = scene.iri("marked")
        holder.nodes.add(node, {"type": "urn:scope:Note", "_markings": [marking]})
        with pytest.raises(EngineResponseError) as refused:
            CLEARS[clear](scene, scene.admin)
        assert scene.tag not in str(refused.value), "the refusal names no row"
        assert holder.nodes.properties(node)["_markings"] == [marking]
        CLEARS[clear](scene, holder)
        assert not holder.nodes.has(node)
    finally:
        holder.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.parametrize("by", ["holder", "administrator"])
def test_only_an_administrator_deletes_a_graph_with_a_marking_it_lacks(by: str) -> None:
    graph, marking = f"medulla-marked-{uuid.uuid4().hex}", f"delete-{uuid.uuid4().hex}"
    holds = ["*", *NAMED_ACTIONS, f"marking:{marking}"]
    with (
        _connect(graph, request_context()) as admin,
        _connect(graph, request_context(agent_id=OWNER)) as member,
        _connect(graph, request_context(agent_id=OWNER, scopes=holds)) as holder,
    ):
        admin.tenants.create(graph, graph_type="Global")
        register_commons_agents(OWNER, graph=graph)
        register_marking(admin, marking)
        member.nodes.add("marked", {"type": "Note", "_markings": [marking]})
        for _ in range(2):
            refusal = _outcome(lambda: member.tenants.delete(graph))
            assert str(refusal).startswith("ACCESS_DENIED"), refusal
            assert marking not in str(refusal) and "'marked'" not in str(refusal)
            assert admin.nodes.has("marked"), "the graph is whole"
        # The refusal took no right away: the member still writes the graph.
        member.nodes.add("open", {"type": "Note"})
        # The marking alone gives no right to delete a graph.
        refused = _outcome(lambda: holder.tenants.delete(graph))
        assert str(refused).startswith("ACCESS_DENIED"), refused
        if by == "holder":
            register_administrators(OWNER, graph=graph)
        try:
            (holder if by == "holder" else admin).tenants.delete(graph)
        finally:
            register_commons_agents(OWNER)
        assert graph not in {entry["name"] for entry in admin.tenants.list()}


@pytest.mark.parametrize("clear", sorted(CLEARS))
def test_only_the_graphs_owner_or_an_admin_clears_rows_of_others(
    scene: Scene, clear: str
) -> None:
    private = scene.add_private("private", "for the owner")
    mine = scene.iri("mine")
    scene.other.nodes.add(mine, {"type": "urn:scope:Note", LABEL: "for all"})
    before = {node: scene.admin.nodes.properties(node) for node in (private, mine)}
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        CLEARS[clear](scene, scene.other)
    after = {node: scene.admin.nodes.properties(node) for node in (private, mine)}
    assert after == before, "a refused clear removes nothing"


def test_an_agent_clears_a_graph_that_holds_only_its_own_rows(scene: Scene) -> None:
    mine = scene.iri("mine")
    scene.other.rdf.add_triples(turtle=f'{mine} <{LABEL}> "for all" .')
    scene.update(scene.other, "CLEAR DEFAULT")
    assert scene.labels(scene.admin, mine) == []


@pytest.mark.parametrize("change", ["set", "remove", "delete", "read-into-own-row"])
def test_a_cypher_write_follows_the_same_rule(scene: Scene, change: str) -> None:
    scene.owner.nodes.add(
        "private", {"type": "Note", "_shared_scope": "private", "text": "for the owner"}
    )
    before = scene.admin.nodes.properties("private")
    text = {
        "set": "MATCH (n:Note {text: 'for the owner'}) SET n.text = 'changed'",
        "remove": "MATCH (n:Note {text: 'for the owner'}) REMOVE n.text",
        "delete": "MATCH (n:Note {text: 'for the owner'}) DETACH DELETE n",
        "read-into-own-row": "MATCH (n:Note {text: 'for the owner'}) "
        "CREATE (:Copy {text: 'seen'})",
    }[change]
    scene.other.query.cypher_write(text)
    assert scene.admin.nodes.properties("private") == before
    assert scene.admin.query.cypher_read("MATCH (n:Copy) RETURN n.text") == []


def _envelope(graph: str, *operations: tuple[str, dict | None]) -> dict:
    name = f"envelope:{uuid.uuid4().hex}"
    return {
        "schema_version": 1,
        "envelope_id": name,
        "mutation": {
            "batch_id": f"batch:{name}",
            "graph": graph,
            "idempotency_key": f"scope:{name}",
            "operations": [
                {
                    "ordinal": ordinal,
                    "surface": "graph",
                    "domain": "graph_rows",
                    "method": {"method": method}
                    | ({} if params is None else {"params": params}),
                }
                for ordinal, (method, params) in enumerate(operations)
            ],
            "outbox": [],
        },
        "content_version": {
            "object_id": name,
            "digest_algorithm": "sha256",
            "digest": hashlib.sha256(name.encode()).hexdigest(),
            "source_version": {"kind": "sequence", "value": 1},
        },
        **governed_fields(name),
    }


def _triples(ntriples: str) -> dict:
    return {"turtle": "", "ntriples": ntriples}


ENVELOPE_WRITES = {
    "add-triples": lambda n: ("AddTriples", _triples(f'{n} <{NOTE}> "more" .\n')),
    "add-node": lambda n: (
        "AddNode",
        {"node_id": n, "properties_msgpack": msgpack.packb({"type": "Note"})},
    ),
    "remove-node": lambda n: ("RemoveNode", {"node_id": n}),
}


@pytest.mark.parametrize("write", sorted(ENVELOPE_WRITES))
def test_a_change_envelope_follows_the_node_write_rule(
    scene: Scene, write: str
) -> None:
    private = scene.add_private("private", "for the owner")
    before = scene.admin.nodes.properties(private)
    with pytest.raises(EngineResponseError) as by_node_write:
        scene.other.nodes.add(private, {"type": "urn:scope:Note"})
    envelope = _envelope(scene.graph, ENVELOPE_WRITES[write](private))
    with pytest.raises(EngineResponseError) as by_envelope:
        scene.other.changes.apply(envelope)
    assert str(by_envelope.value) == str(by_node_write.value)
    assert scene.admin.nodes.properties(private) == before


# spec: MEDULLA-UNIFIED-DATA-PLANE-R794.3
@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R794.3")
def test_a_staged_load_that_breaks_a_shape_writes_nothing_and_shows_no_foreign_row(
    scene: Scene,
) -> None:
    """The refusal has the code, the shape and the node of the load. It reads the same
    for a node the caller may not read as for one that does not exist."""
    private = scene.add_private("private", "for the owner")
    absent = scene.iri("absent")
    before = scene.admin.nodes.properties(private)
    # A core Tool with no classification breaks a shape every graph enforces.
    tool = "<https://knuckles-team.github.io/ontology/core#Tool>"

    def refusal(client: SyncMedullaClient, node: str, mode: str) -> str:
        with pytest.raises(EngineResponseError) as refused:
            client.rdf.add_triples_chunked(
                [
                    f"{node} <{RDF_TYPE}> {tool} .\n".encode(),
                    f'{node} <{NOTE}> "sent-value" .\n'.encode(),
                ],
                graph=scene.graph,
                media_type="application/n-triples",
                mode=mode,
            )
        return str(refused.value)

    for mode in ("merge", "replace"):
        text = refusal(scene.owner, absent, mode)
        assert text.startswith("SHACL_VIOLATION"), text
        assert "ontology/core#" in text and "ConstraintComponent" in text, text
        assert f"for node {absent.strip('<>')}" in text, text
        assert "sent-value" not in text, text

    of_private = refusal(scene.other, private, "merge")
    of_absent = refusal(scene.other, absent, "merge")
    assert of_private.replace(private.strip("<>"), absent.strip("<>")) == of_absent
    assert "for the owner" not in of_private
    assert scene.admin.nodes.properties(private) == before
    assert not scene.admin.nodes.has(absent)


def test_a_staged_rdf_commit_follows_the_same_rules(scene: Scene) -> None:
    private = scene.add_private("private", "for the owner")
    before = scene.admin.nodes.properties(private)

    def commit(node: str, mode: str) -> object:
        return scene.other.rdf.add_triples_chunked(
            [f'{node} <{NOTE}> "more" .\n'.encode()],
            graph=scene.graph,
            media_type="application/n-triples",
            mode=mode,
        )

    with pytest.raises(EngineResponseError) as by_node_write:
        scene.other.nodes.add(private, {"type": "urn:scope:Note"})
    with pytest.raises(EngineResponseError) as by_commit:
        commit(private, "merge")
    assert str(by_commit.value) == str(by_node_write.value)
    mine = scene.iri("mine")
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        commit(mine, "replace")
    assert scene.admin.nodes.properties(private) == before
    commit(mine, "merge")
    assert scene.admin.nodes.properties(mine)["_owner_id"] == OTHER


@pytest.mark.parametrize("change", ["update", "delete"])
def test_a_graphql_mutation_answers_as_for_an_absent_row(
    scene: Scene, change: str
) -> None:
    scene.owner.nodes.add("n-private", {"type": "Note", "_shared_scope": "private"})
    before = scene.admin.nodes.properties("n-private")

    def run(node: str) -> object:
        field = {
            "update": f'updateNode(id: "{node}", props: {{text: "changed"}}) {{ id }}',
            "delete": f'deleteNode(id: "{node}") {{ id deleted }}',
        }[change]
        try:
            answer = scene.other.query.graphql(f"mutation {{ {field} }}")
        except EngineResponseError as error:
            # The cause id of an unclassified refusal is a digest of its text.
            answer = re.sub(r"cause-\w+", "cause", str(error))
        return str(answer).replace(node, "NODE")

    assert run("n-private") == run("n-absent")
    assert scene.admin.nodes.properties("n-private") == before


FUTURE_MS = 4_102_444_800_000


def _apply_edge(client: SyncMedullaClient, method: str, a: str, b: str) -> str:
    params: dict = {"source_id": a, "target_id": b}
    if method == "AddEdge":
        params["properties_msgpack"] = msgpack.packb({"relationship": KNOWS})
    else:
        params["relationship"] = None
    graph = client._client._graph_name
    client.changes.apply(_envelope(graph, (method, params)))
    return "applied"


OPEN_A, OPEN_B = "<urn:edge:open-a>", "<urn:edge:open-b>"
KNOWS = "urn:edge:knows"

EDGE_WRITES = {
    "add": lambda c, a, b: c.edges.add(a, b, {"relationship": KNOWS}),
    "remove": lambda c, a, b: c.edges.remove(a, b),
    "invalidate": lambda c, a, b: c.edges.invalidate_edge(
        a, b, KNOWS, FUTURE_MS, FUTURE_MS
    ),
    "supersede-new": lambda c, a, b: c.edges.supersede_edge(
        a,
        b,
        OPEN_A,
        OPEN_B,
        KNOWS,
        FUTURE_MS,
        FUTURE_MS,
        {"relationship": KNOWS},
    ),
    "supersede-prior": lambda c, a, b: c.edges.supersede_edge(
        OPEN_A,
        OPEN_B,
        a,
        b,
        KNOWS,
        FUTURE_MS,
        FUTURE_MS,
        {"relationship": KNOWS},
    ),
    "batch-add": lambda c, a, b: c.lifecycle.batch_update(
        [{"op": "add_edge", "source": a, "target": b, "properties": {}}]
    ),
    "batch-remove": lambda c, a, b: c.lifecycle.batch_update(
        [{"op": "remove_edge", "source": a, "target": b}]
    ),
    "envelope-add": lambda c, a, b: _apply_edge(c, "AddEdge", a, b),
    "envelope-remove": lambda c, a, b: _apply_edge(c, "RemoveEdge", a, b),
    "sparql-remove": lambda c, a, b: c.apply_mutation(
        UPDATE, f"DELETE DATA {{ {a} <{KNOWS}> {b} }}"
    ),
    "sparql-remove-where": lambda c, a, b: c.apply_mutation(
        UPDATE, f"DELETE {{ {a} ?p {b} }} WHERE {{ {a} ?p {b} }}"
    ),
    "rdf-remove": lambda c, a, b: c.rdf.remove_triples(turtle=f"{a} <{KNOWS}> {b} ."),
}


def _answer(call) -> str:
    """What a caller learns from a write, without the digests of its own text: two
    writes that name different rows differ in those."""
    try:
        text = str(call())
    except EngineResponseError as error:
        text = str(error)
    return re.sub(r"cause-\w+|'(request_sha256|batch_id)': '[^']*'", "digest", text)


@pytest.mark.parametrize("right", ["changes", "reads"])
@pytest.mark.parametrize("end", ["source", "target"])
@pytest.mark.parametrize("write", sorted(EDGE_WRITES))
def test_an_edge_write_with_an_unreadable_end_answers_as_for_a_missing_end(
    scene: Scene, write: str, end: str, right: str
) -> None:
    """Also when the writer only reads the other end and is refused for that."""
    hidden, absent = "<urn:edge:hidden>", "<urn:edge:absent>"
    scene.owner.nodes.add(hidden, {"type": "Note", "_shared_scope": "private"})
    for node in (OPEN_A, OPEN_B):
        opened = FOR_ALL if right == "changes" else {}
        scene.owner.nodes.add(node, {"type": "Note", **opened})
    ends = {"source": (hidden, OPEN_A), "target": (OPEN_A, hidden)}[end]
    scene.owner.edges.add(*ends, {"relationship": KNOWS})
    scene.owner.edges.add(OPEN_A, OPEN_B, {"relationship": KNOWS})
    before = sorted(map(str, scene.admin.edges.list()))

    def run(node: str) -> str:
        pair = [node if name == hidden else name for name in ends]
        answer = _answer(lambda: EDGE_WRITES[write](scene.other, *pair))
        return answer.replace(node, "NODE").replace(node.strip("<>"), "NODE")

    assert run(hidden) == run(absent)
    assert sorted(map(str, scene.admin.edges.list())) == before


def test_a_constraint_message_names_no_unreadable_row(scene: Scene) -> None:
    private = scene.add_private("private", "for the owner")
    scene.admin.rdf.icv_configure(
        "@prefix sh: <http://www.w3.org/ns/shacl#> . "
        "<urn:scope:Shape> a sh:NodeShape ; sh:targetClass <urn:scope:Note> ; "
        f"sh:property [ sh:path <{NOTE}> ; sh:minCount 1 ] ."
    )
    mine = scene.iri("mine")
    with pytest.raises(EngineResponseError) as refused:
        scene.other.rdf.add_triples(turtle=f"{mine} a <urn:scope:Note> .")
    assert mine.strip("<>") in str(refused.value)
    assert private.strip("<>") not in str(refused.value)
    # A row the writer cannot read does not stand in the way of its own correct write.
    scene.other.rdf.add_triples(turtle=f'{mine} a <urn:scope:Note> ; <{NOTE}> "n" .')


def test_the_violation_log_answers_only_what_its_reader_may_read(scene: Scene) -> None:
    scene.admin.rdf.icv_configure(
        "@prefix sh: <http://www.w3.org/ns/shacl#> . "
        "<urn:scope:Shape> a sh:NodeShape ; sh:targetClass <urn:scope:Note> ; "
        f"sh:property [ sh:path <{NOTE}> ; sh:minCount 1 ] .",
        mode="record",
    )
    private = scene.add_private("private", "for the owner")
    scene.owner.rdf.add_triples(turtle=f'{private} <{LABEL}> "more" .')
    scene.owner.rdf.add_triples(turtle=f"{private} a <urn:scope:Note> .")
    mine = scene.iri("mine")
    scene.other.rdf.add_triples(turtle=f"{mine} a <urn:scope:Note> .")

    def focus(client: SyncMedullaClient) -> set[str]:
        return {record["focus_node"] for record in client.rdf.icv_violations()}

    assert focus(scene.other) == {mine}
    assert mine in focus(scene.owner)
    record = "__icv_violation__:00000000000000000000"
    with pytest.raises(EngineResponseError):
        scene.other.nodes.add(record, {"type": "IcvViolation", "focus_node": private})


def test_a_caller_of_another_tenant_runs_no_statement(scene: Scene) -> None:
    private = scene.add_private("private", "for the owner")
    foreign = _connect(
        scene.graph, tenant_request_context("tenant-of-others", agent_id=OTHER)
    )
    try:
        for run in (*CHANGES.values(), *WRITES.values()):
            with pytest.raises(EngineResponseError, match="AUTH_TENANT_MISMATCH"):
                run(scene, foreign, private)
        for edge in EDGE_WRITES.values():
            with pytest.raises(EngineResponseError, match="AUTH_TENANT_MISMATCH"):
                edge(foreign, private, private)
    finally:
        foreign.close()
    assert scene.labels(scene.owner, private) == ["for the owner"]
