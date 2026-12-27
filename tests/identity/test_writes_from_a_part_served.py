"""A write that names a part of a stored row leaves the rest of the row as it is.

MEDULLA-FEDERATED-QUERY-R752.6: the test walks every served way to write a part, also the
triples a transaction stages, so a new way is covered as soon as it has an entry.
MEDULLA-ENGINE-PARITY-R009.5: ``ON CONFLICT`` holds for a node that is stored.
"""

from __future__ import annotations

import os
import uuid
from collections.abc import Iterator
from typing import Any

import msgpack
import pytest

from medulla.client import EngineResponseError, SyncMedullaClient

from ._write_paths import (
    ADDS_TO_A_ROW,
    CHANGES,
    CREATES,
    CREATES_ONLY,
    KNOWS,
    MERGES,
    REFUSES_A_TAKEN_ID,
    TEXT,
    Target,
    labelled,
    send,
)

try:
    from conftest import request_context
except ModuleNotFoundError:  # package-root import
    from tests.conftest import request_context

#: Every way that names a part of the row, the staged ones included.
PARTS = {name: CREATES[name] for name in sorted(ADDS_TO_A_ROW)}
PARTS |= CREATES_ONLY | CHANGES | MERGES
#: What no write of the table names.
KEPT = {"title": "kept", "numbers": [1, 2.5], "nested": {"deep": {"er": None}}}


@pytest.fixture
def stored() -> Iterator[tuple[SyncMedullaClient, Target, str]]:
    """A row with properties no write names, and a relation to a second row."""
    graph = f"medulla-part-{uuid.uuid4().hex}"
    node, other = (f"<urn:{name}:{uuid.uuid4().hex}>" for name in ("part", "other"))
    client = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(),
    )
    try:
        client.tenants.create(graph, graph_type="Global")
        target = Target(graph, node, uuid.uuid4().hex)
        row = {**labelled(target.label), "key": target.key, "text": "original"}
        client.nodes.add(node, {**row, TEXT: "original", **KEPT})
        client.nodes.add(other, labelled("Note"))
        client.edges.add(node, other, {"relationship": KNOWS})
        yield client, target, other
    finally:
        client.close()


def _kept(client: SyncMedullaClient, node: str) -> dict[str, Any]:
    row = client.nodes.properties(node)
    return {key: row.get(key) for key in KEPT}


def _edges(client: SyncMedullaClient, node: str, other: str) -> list[str]:
    return [edge["relationship"] for edge in client.edges.properties(node, other)]


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752.6")
@pytest.mark.parametrize("way", PARTS)
def test_a_write_of_a_part_keeps_the_rest_of_the_row(stored, way: str) -> None:
    client, target, other = stored
    for _ in range(2):
        if way in REFUSES_A_TAKEN_ID:
            with pytest.raises(EngineResponseError, match="NODE_ID_EXISTS"):
                PARTS[way](client, target)
        else:
            PARTS[way](client, target)
        assert _kept(client, target.node) == KEPT
        assert _edges(client, target.node, other) == [KNOWS]
    if way in ADDS_TO_A_ROW - {"batch-upsert"}:
        # The second value joins the first, and the same triples again add nothing.
        ask = f"SELECT ?o WHERE {{ {target.node} <{TEXT}> ?o }}"
        rows = client.rdf.sparql(ask).rows
        assert sorted(str(row) for row in rows) == sorted({str(row) for row in rows})
        assert len(rows) == 2


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752.6")
def test_staged_triples_join_what_the_same_transaction_wrote(stored) -> None:
    """The commit applies the plan in one order: the other writes, then the triples."""
    client, target, _ = stored
    fresh = f"<urn:fresh:{uuid.uuid4().hex}>"
    txn = client.txn.begin(graph=target.graph)
    client.txn.axiom(txn, f'{fresh} <{TEXT}> "one" .', graph=target.graph)
    client.txn.add_node(txn, fresh, {"title": "whole"}, graph=target.graph)
    client.txn.cas(txn, target.node, {}, {"title": "set"}, graph=target.graph)
    client.txn.axiom(txn, f'{target.node} <{TEXT}> "two" .', graph=target.graph)
    assert client.txn.commit(txn) is True
    row = client.nodes.properties(fresh)
    assert (row["title"], row[TEXT]["value"]) == ("whole", "one")
    assert _kept(client, target.node) == {**KEPT, "title": "set"}


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752.6")
def test_a_change_beside_a_staged_triple_is_not_lost(stored) -> None:
    client, target, _ = stored
    txn = client.txn.begin(graph=target.graph)
    client.txn.axiom(txn, f'{target.node} <{TEXT}> "two" .', graph=target.graph)
    client.nodes.compare_and_set(target.node, {}, {"title": "newer"})
    client.txn.commit(txn)
    assert _kept(client, target.node) == {**KEPT, "title": "newer"}


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752.6")
@pytest.mark.parametrize("over", ["main", "a second branch"])
@pytest.mark.parametrize("way", ["upsert", "create-if-absent"])
def test_a_merge_lays_the_part_a_branch_wrote_over_the_row(
    stored, way: str, over: str
) -> None:
    """A branch starts empty, so it holds only the part. An import needs no such test: it
    makes a new graph and never writes into a stored one."""
    client, target, other = stored
    scope = {"tenant": request_context()["tenant"], "graph": target.graph}
    first, second = (f"feature/{name}-{uuid.uuid4().hex[:8]}" for name in "ab")
    row = {"text": "changed"}

    def write(branch: str, method: str, **params: Any) -> None:
        mutation = {"method": method, "params": params}
        send(client, "BranchWrite", {**scope, "branch": branch, "mutation": mutation})

    for name in (first, second):
        send(client, "CreateBranch", {**scope, "name": name})
    if way == "upsert":
        operation = {"op": "upsert_node", "id": target.node, "properties": row}
        write(first, "BatchUpdate", operations_msgpack=msgpack.packb([operation]))
    else:
        packed = msgpack.packb(row)
        write(
            first,
            "CreateNodeIfAbsent",
            node_id=target.node,
            properties_msgpack=packed,
        )
    source = first
    if over != "main":
        # Both branches moved, so the first merge publishes the rows it settled on.
        note = msgpack.packb(labelled("Note"))
        write(second, "AddNode", node_id="urn:beside", properties_msgpack=note)
        send(client, "BranchMerge", {**scope, "source": first, "target": second})
        source = second
    send(client, "BranchMerge", {**scope, "source": source, "target": "main"})
    assert _kept(client, target.node) == KEPT
    text = "changed" if way == "upsert" else "original"
    assert client.nodes.properties(target.node)["text"] == text
    assert _edges(client, target.node, other) == [KNOWS]


@pytest.mark.spec("MEDULLA-ENGINE-PARITY-R009.5")
@pytest.mark.parametrize(
    "source",
    ["VALUES ('{id}', 'new')", "SELECT id, 'new' FROM nodes WHERE id = '{id}'"],
)
def test_on_conflict_holds_for_a_stored_node(stored, source: str) -> None:
    client, target, _ = stored
    rows = source.format(id=target.node)
    insert = f"INSERT INTO nodes (id, title) {rows} ON CONFLICT (id) DO"
    client.query.sql(f"{insert} NOTHING")
    assert _kept(client, target.node) == KEPT
    client.query.sql(f"{insert} UPDATE SET title = 'updated'")
    assert _kept(client, target.node) == {**KEPT, "title": "updated"}
    # A node that is not stored is inserted under either clause.
    fresh = f"fresh-{uuid.uuid4().hex}"
    client.query.sql(
        f"INSERT INTO nodes (id, title) VALUES ('{fresh}', 'new') "
        "ON CONFLICT (id) DO NOTHING"
    )
    assert client.nodes.properties(fresh)["title"] == "new"
