"""Every served way to write one node row or one edge, as one table.

The row and record rules hold on each entry of the table, so a test that walks it
covers a new way to write as soon as its entry exists.
"""

from __future__ import annotations

import asyncio
import hashlib
import json
import uuid
from collections.abc import Callable
from dataclasses import dataclass
from typing import Any

import msgpack
from _harness_envelope import governed_fields

from medulla.client import SyncMedullaClient

UPDATE = "sparql_http_update_v1"
GRAPH_WRITE = "rdf_graph_write"
TEXT = "http://example.org/text"
RDF_TYPE = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type"


def labelled(label: str) -> dict[str, Any]:
    """The two label properties: a Cypher pattern reads `node_type` only."""
    return {"type": label, "node_type": label}


@dataclass(frozen=True)
class Target:
    """One row a write names: its id, a value only it holds in `field`, and its label.

    `more` is what a write of the whole row carries beside them.
    """

    graph: str
    node: str
    key: str
    label: str = "Note"
    field: str = "key"
    more: tuple[tuple[str, Any], ...] = ()

    def row(self) -> dict[str, Any]:
        return {
            **labelled(self.label),
            self.field: self.key,
            "text": "changed",
            **dict(self.more),
        }


def envelope(graph: str, *operations: tuple[str, dict]) -> dict:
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
                    "method": {"method": method, "params": params},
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


def _envelope(client: SyncMedullaClient, t: Target, method: str, params: dict) -> None:
    client.changes.apply(envelope(t.graph, (method, params)))


def _transaction(client: SyncMedullaClient, t: Target, stage: Callable) -> object:
    txn = client.txn.begin(graph=t.graph)
    stage(client.txn, txn)
    return client.txn.commit(txn)


def _graphql_transaction(client: SyncMedullaClient, t: Target) -> object:
    """Triples staged by one GraphQL request and committed by another."""

    def ask(field: str) -> dict[str, Any]:
        answer = client.query.graphql(f"mutation {{ {field} }}")
        if answer.get("errors"):
            raise RefusedInAnswer(str(answer["errors"]))
        return answer.get("data", answer)

    txn = ask("beginTransaction { txnId }")["beginTransaction"]["txnId"]
    update = json.dumps(f"INSERT DATA {{ {_triples(t)} }}")
    ask(f'sparqlUpdate(txnId: "{txn}", update: {update}) {{ staged }}')
    return ask(f'commitTransaction(txnId: "{txn}") {{ committed }}')


def _batch(client: SyncMedullaClient, operation: dict) -> object:
    return client.lifecycle.batch_update([operation])


def _many_graphs(client: SyncMedullaClient, t: Target, operation: dict) -> object:
    answer = client.lifecycle.multi_graph_batch_update({t.graph: [operation]})
    if answer["errors"]:
        raise RefusedInAnswer(str(answer["errors"]))
    return answer


class RefusedInAnswer(Exception):
    """A refusal that an operation on several graphs reports in its answer."""


def send(client: SyncMedullaClient, method: str, params: dict[str, Any]) -> Any:
    """Send one engine method that has no short form in the client."""
    call = client._client._send(method, params)
    return asyncio.run_coroutine_threadsafe(call, client._loop).result(timeout=60)


def _served_batch(client: SyncMedullaClient, op: str, **fields: Any) -> object:
    """One `Batch` of the engine: a harmless read, then the operation."""
    first = {"op": "GetNodeProperties", "node_id": f"none-{uuid.uuid4().hex}"}
    return send(client, "Batch", {"operations": [first, {"op": op, **fields}]})


CHANGED = msgpack.packb({"text": "changed"})
POSE = msgpack.packb(
    {
        "translation": {"x": 1.0, "y": 0.0, "z": 0.0},
        "rotation": {"x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0},
        "scale": {"x": 1.0, "y": 1.0, "z": 1.0},
    }
)


def _match(t: Target) -> str:
    return f"MATCH (n:{t.label} {{{t.field}: '{t.key}'}})"


def _triples(t: Target) -> str:
    return (
        f'{t.node} <{TEXT}> "changed" .\n'
        f"{t.node} <{RDF_TYPE}> <http://example.org/{t.label}> .\n"
    )


def _graph_write(t: Target) -> str:
    return json.dumps(
        {"media_type": "application/n-triples", "mode": "merge", "body": _triples(t)}
    )


#: Writes that create the row when it is absent, by whether the caller names its id.
CREATES: dict[str, Callable[[SyncMedullaClient, Target], object]] = {
    "node-add": lambda c, t: c.nodes.add(t.node, t.row()),
    "batch-add": lambda c, t: _batch(
        c, {"op": "add_node", "id": t.node, "properties": t.row()}
    ),
    "batch-upsert": lambda c, t: _batch(
        c, {"op": "upsert_node", "id": t.node, "properties": t.row()}
    ),
    "many-graphs-add": lambda c, t: _many_graphs(
        c, t, {"op": "add_node", "id": t.node, "properties": t.row()}
    ),
    "envelope-add": lambda c, t: _envelope(
        c,
        t,
        "AddNode",
        {"node_id": t.node, "properties_msgpack": msgpack.packb(t.row())},
    ),
    "envelope-triples": lambda c, t: _envelope(
        c,
        t,
        "AddTriples",
        {"turtle": "", "ntriples": _triples(t), "nquads": "", "trig": ""},
    ),
    "transaction-add": lambda c, t: _transaction(
        c, t, lambda txn, tid: txn.add_node(tid, t.node, t.row(), graph=t.graph)
    ),
    "transaction-axiom": lambda c, t: _transaction(
        c, t, lambda txn, tid: txn.axiom(tid, _triples(t), graph=t.graph)
    ),
    "transaction-construct": lambda c, t: _transaction(
        c,
        t,
        lambda txn, tid: txn.construct(
            tid, f"CONSTRUCT {{ {_triples(t)} }} WHERE {{}}", graph=t.graph
        ),
    ),
    "transaction-graphql": _graphql_transaction,
    "rdf-add": lambda c, t: c.rdf.add_triples(ntriples=_triples(t)),
    "rdf-staged": lambda c, t: c.rdf.add_triples_chunked(
        [_triples(t).encode()],
        graph=t.graph,
        media_type="application/n-triples",
        mode="merge",
    ),
    "graph-store-merge": lambda c, t: c.apply_mutation(GRAPH_WRITE, _graph_write(t)),
    "sparql-insert": lambda c, t: c.apply_mutation(
        UPDATE, f"INSERT DATA {{ {_triples(t)} }}"
    ),
}

#: The creates that keep the properties of a stored row they do not name; every other
#: one replaces the row.
ADDS_TO_A_ROW = frozenset(
    {
        "batch-upsert",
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

#: Creates that leave a stored row as it is.
CREATES_ONLY: dict[str, Callable[[SyncMedullaClient, Target], object]] = {
    "node-create-if-absent": lambda c, t: c.nodes.create_if_absent(t.node, t.row()),
    "served-batch-create": lambda c, t: _served_batch(
        c,
        "CreateNodeIfAbsent",
        node_id=t.node,
        properties_msgpack=msgpack.packb(t.row()),
    ),
    "cypher-create": lambda c, t: c.query.cypher_write(
        f"CREATE (:{t.label} {{id: '{t.node}', {t.field}: '{t.key}', text: 'changed'}})"
    ),
    "graphql-create": lambda c, t: c.query.graphql(
        f'mutation {{ createNode(label: "{t.label}", id: "{t.node}", '
        f'props: {{{t.field}: "{t.key}", text: "changed"}}) {{ id }} }}'
    ),
    "sql-insert": lambda c, t: c.query.sql(
        f"INSERT INTO nodes (id, type, node_type, {t.field}, text) VALUES "
        f"('{t.node}', '{t.label}', '{t.label}', '{t.key}', 'changed')"
    ),
}

#: The creates that say by name that the id is taken; the others say so in their answer.
REFUSES_A_TAKEN_ID = frozenset({"cypher-create", "graphql-create", "sql-insert"})

#: Writes that change a stored row and do nothing to an absent one.
CHANGES: dict[str, Callable[[SyncMedullaClient, Target], object]] = {
    "node-cas": lambda c, t: c.nodes.compare_and_set(t.node, {}, {"text": "changed"}),
    "envelope-cas": lambda c, t: _envelope(
        c,
        t,
        "CompareAndSetNodeFields",
        {
            "node_id": t.node,
            "conditions_msgpack": msgpack.packb({}),
            "updates_msgpack": msgpack.packb({"text": "changed"}),
        },
    ),
    "transaction-cas": lambda c, t: _transaction(
        c,
        t,
        lambda txn, tid: txn.cas(tid, t.node, {}, {"text": "changed"}, graph=t.graph),
    ),
    "served-batch-cas": lambda c, t: _served_batch(
        c,
        "CompareAndSetNodeFields",
        node_id=t.node,
        conditions_msgpack=msgpack.packb({}),
        updates_msgpack=CHANGED,
    ),
    "served-batch-reinforce": lambda c, t: _served_batch(
        c, "Reinforce", node_id=t.node, now_ms=5, weight=3.0
    ),
    "reinforce": lambda c, t: send(
        c, "Reinforce", {"node_id": t.node, "now_ms": 5, "weight": 3.0}
    ),
    "set-pose": lambda c, t: send(
        c, "SetPose", {"node_id": t.node, "pose_msgpack": POSE}
    ),
    "cypher-set": lambda c, t: c.query.cypher_write(
        f"{_match(t)} SET n.text = 'changed'"
    ),
    "cypher-remove": lambda c, t: c.query.cypher_write(f"{_match(t)} REMOVE n.text"),
    "graphql-update": lambda c, t: c.query.graphql(
        f'mutation {{ updateNode(id: "{t.node}", '
        f'props: {{text: "changed"}}) {{ id }} }}'
    ),
    "sql-update": lambda c, t: c.query.sql(
        f"UPDATE nodes SET text = 'changed' WHERE id = '{t.node}'"
    ),
    "sparql-modify": lambda c, t: c.apply_mutation(
        UPDATE,
        f'DELETE {{ {t.node} <{TEXT}> ?o }} INSERT {{ {t.node} <{TEXT}> "changed" }} '
        f"WHERE {{ {t.node} <{TEXT}> ?o }}",
    ),
    "sparql-delete-where": lambda c, t: c.apply_mutation(
        UPDATE, f"DELETE WHERE {{ {t.node} <{TEXT}> ?o }}"
    ),
    "rdf-remove": lambda c, t: c.rdf.remove_triples(
        ntriples=f'{t.node} <{TEXT}> "original" .\n'
    ),
}

#: A Cypher MERGE changes the row it matches, else it creates one of its own.
MERGES: dict[str, Callable[[SyncMedullaClient, Target], object]] = {
    "cypher-merge": lambda c, t: c.query.cypher_write(
        f"MERGE (n:{t.label} {{{t.field}: '{t.key}'}}) SET n.text = 'changed'"
    ),
}

#: Writes that remove a stored row and do nothing to an absent one.
REMOVALS: dict[str, Callable[[SyncMedullaClient, Target], object]] = {
    "node-remove": lambda c, t: c.nodes.remove(t.node),
    "batch-remove": lambda c, t: _batch(c, {"op": "remove_node", "id": t.node}),
    "envelope-remove": lambda c, t: _envelope(c, t, "RemoveNode", {"node_id": t.node}),
    "transaction-remove": lambda c, t: _transaction(
        c, t, lambda txn, tid: txn.remove_node(tid, t.node, graph=t.graph)
    ),
    "evict-below": lambda c, t: send(
        c, "EvictBelow", {"ids": [t.node], "threshold": 1e9, "delete": True}
    ),
    "cypher-delete": lambda c, t: c.query.cypher_write(f"{_match(t)} DELETE n"),
    "cypher-detach-delete": lambda c, t: c.query.cypher_write(
        f"{_match(t)} DETACH DELETE n"
    ),
    "graphql-delete": lambda c, t: c.query.graphql(
        f'mutation {{ deleteNode(id: "{t.node}") {{ id deleted }} }}'
    ),
    "sql-delete": lambda c, t: c.query.sql(f"DELETE FROM nodes WHERE id = '{t.node}'"),
}

KNOWS = "urn:edge:knows"
FUTURE_MS = 4_102_444_800_000

#: Writes of one edge, each given the graph, the two ends and two open rows.
EDGES: dict[str, Callable[[SyncMedullaClient, str, str, str, str, str], object]] = {
    "add": lambda c, g, a, b, x, y: c.edges.add(a, b, {"relationship": KNOWS}),
    "remove": lambda c, g, a, b, x, y: c.edges.remove(a, b),
    "invalidate": lambda c, g, a, b, x, y: c.edges.invalidate_edge(
        a, b, KNOWS, FUTURE_MS, FUTURE_MS
    ),
    "supersede-new": lambda c, g, a, b, x, y: c.edges.supersede_edge(
        a, b, x, y, KNOWS, FUTURE_MS, FUTURE_MS, {"relationship": KNOWS}
    ),
    "supersede-prior": lambda c, g, a, b, x, y: c.edges.supersede_edge(
        x, y, a, b, KNOWS, FUTURE_MS, FUTURE_MS, {"relationship": KNOWS}
    ),
    "batch-add": lambda c, g, a, b, x, y: _batch(
        c,
        {
            "op": "add_edge",
            "source": a,
            "target": b,
            "properties": {"relationship": KNOWS},
        },
    ),
    "batch-remove": lambda c, g, a, b, x, y: _batch(
        c, {"op": "remove_edge", "source": a, "target": b}
    ),
    "envelope-add": lambda c, g, a, b, x, y: _envelope(
        c,
        Target(g, a, ""),
        "AddEdge",
        {
            "source_id": a,
            "target_id": b,
            "properties_msgpack": msgpack.packb({"relationship": KNOWS}),
        },
    ),
    "envelope-remove": lambda c, g, a, b, x, y: _envelope(
        c,
        Target(g, a, ""),
        "RemoveEdge",
        {"source_id": a, "target_id": b, "relationship": None},
    ),
    "transaction-add": lambda c, g, a, b, x, y: _transaction(
        c,
        Target(g, a, ""),
        lambda txn, tid: txn.add_edge(tid, a, b, {"relationship": KNOWS}, graph=g),
    ),
    "transaction-remove": lambda c, g, a, b, x, y: _transaction(
        c, Target(g, a, ""), lambda txn, tid: txn.remove_edge(tid, a, b, graph=g)
    ),
    "graphql-add": lambda c, g, a, b, x, y: c.query.graphql(
        f'mutation {{ addEdge(from: "{a}", to: "{b}", type: "{KNOWS}") {{ from }} }}'
    ),
    "graphql-remove": lambda c, g, a, b, x, y: c.query.graphql(
        f'mutation {{ removeEdge(from: "{a}", to: "{b}") {{ from }} }}'
    ),
    "sparql-insert": lambda c, g, a, b, x, y: c.apply_mutation(
        UPDATE, f"INSERT DATA {{ {a} <{KNOWS}> {b} }}"
    ),
    "sparql-delete": lambda c, g, a, b, x, y: c.apply_mutation(
        UPDATE, f"DELETE DATA {{ {a} <{KNOWS}> {b} }}"
    ),
    "rdf-add": lambda c, g, a, b, x, y: c.rdf.add_triples(
        ntriples=f"{a} <{KNOWS}> {b} .\n"
    ),
    "rdf-remove": lambda c, g, a, b, x, y: c.rdf.remove_triples(
        ntriples=f"{a} <{KNOWS}> {b} .\n"
    ),
}

#: Edge writes that add an edge; every other one needs an edge between the ends.
EDGE_ADDS = frozenset(name for name in EDGES if name.endswith(("add", "insert", "new")))
