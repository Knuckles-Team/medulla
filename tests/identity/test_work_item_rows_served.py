"""Only the operations on work items write a work item (MEDULLA-IDENTITY-R760.24).

Submit and claim read every work item of a graph, so one false row would stop them all.
"""

from __future__ import annotations

import os
import time
import uuid

import msgpack
import pytest
from conftest import register_commons_agents, request_context
from durable.test_row_shape_served import NOT_A_MAP
from test_canonical_body_served import _claim_request, _submit_request

from medulla.client import EngineResponseError, SyncMedullaClient

from ._write_paths import (
    CHANGES,
    CREATES,
    CREATES_ONLY,
    MERGES,
    RefusedInAnswer,
    Target,
    envelope,
    labelled,
    send,
)
from .test_governance_record_paths_served import AGENT, Scene, _refusal, scene

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R760.24")

__all__ = ["scene"]
#: These say how much a row is used, on every row alike.
AGES = {"reinforce", "served-batch-reinforce"}
#: These name a property by its IRI, so they change no key a work item has.
IRIS = {"rdf-remove", "sparql-delete-where", "sparql-modify"}


def _items(client: SyncMedullaClient) -> object:
    """Each work item, as the engine knows one: by the label key `node_type`."""
    return client.query.cypher_read("MATCH (n:WorkItem) RETURN n.id, n.status, n.text")


def _submitted(client: SyncMedullaClient, graph: str, item: str) -> int:
    now = int(time.time() * 1000)
    request = _submit_request(item, now)
    request["context"]["graph"] = graph
    request["max_tenant_in_flight"] = 1_000
    assert client.work_items.submit(request)["work_item_id"] == item
    return now


def _still_works(scene: Scene) -> None:
    item = f"work-item:{uuid.uuid4().hex}"
    now = _submitted(scene.system, scene.graph, item)
    claim = scene.system.work_items.claim(
        {**_claim_request(item, now + 1), "max_tenant_in_flight": 1_000},
        idempotency_key=f"claim-{item}",
    )
    assert claim["claimed"] is True, claim


@pytest.mark.parametrize("who", ["agent", "system"])
@pytest.mark.parametrize("write", sorted(CREATES | CREATES_ONLY | MERGES))
def test_no_plain_write_makes_a_work_item(scene: Scene, who: str, write: str) -> None:
    run, client = (CREATES | CREATES_ONLY | MERGES)[write], getattr(scene, who)
    for prefix, label in (("urn:free:", "WorkItem"), ("work-item:", "Note")):
        if prefix == "work-item:" and write in ("cypher-create", *MERGES):
            continue  # The engine chooses the id of these rows.
        node = f"<{prefix}{uuid.uuid4().hex}>"
        target = Target(scene.graph, node, uuid.uuid4().hex, label)
        before = _items(scene.system), scene.rows()
        try:
            run(client, target)
        except (EngineResponseError, RefusedInAnswer) as refused:
            assert "ACCESS_DENIED" in str(refused), refused
            assert (_items(scene.system), scene.rows()) == before
        else:
            # An RDF statement has no word for the label key the engine reads.
            assert label == "WorkItem" and _items(scene.system) == before[0]
            scene.system.nodes.remove(target.node)


@pytest.mark.parametrize("write", sorted((CREATES | CHANGES).keys() - AGES - IRIS))
def test_no_plain_write_changes_a_work_item(scene: Scene, write: str) -> None:
    item = f"<urn:item:{uuid.uuid4().hex}>"
    _submitted(scene.system, scene.graph, item)
    before = scene.system.nodes.properties(item)
    target = Target(scene.graph, item, item, "WorkItem", "id")
    run = {
        **CREATES,
        **CHANGES,
        # A work item has no `text` this statement could remove.
        "cypher-remove": lambda c, _: c.query.cypher_write(
            f"MATCH (n:WorkItem) WHERE n.id = '{item}' REMOVE n.kind"
        ),
    }[write]
    told = _refusal(lambda: run(scene.system, target))
    assert "ACCESS_DENIED" in told, told
    assert scene.system.nodes.properties(item) == before


def test_an_administrator_removes_a_work_item(scene: Scene) -> None:
    item = f"work-item:{uuid.uuid4().hex}"
    _submitted(scene.system, scene.graph, item)
    scene.system.nodes.remove(item)
    assert not scene.system.nodes.has(item)
    _still_works(scene)


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R798.4")
@pytest.mark.parametrize("shape", sorted(NOT_A_MAP))
@pytest.mark.parametrize("who", ["agent", "system"])
def test_a_signed_in_writer_stores_no_row_that_is_no_property_map(
    scene: Scene, who: str, shape: str
) -> None:
    client, row = getattr(scene, who), NOT_A_MAP[shape]
    node, kept = f"work-item:{uuid.uuid4().hex}", f"urn:kept:{uuid.uuid4().hex}"
    new = {"node_id": node, "properties_msgpack": row}
    change = {"node_id": kept, "conditions_msgpack": msgpack.packb({})}
    change["updates_msgpack"] = row
    client.nodes.add(kept, {**labelled("Note"), "text": "original"})
    branch = {"tenant": request_context()["tenant"], "graph": scene.graph}
    branch["branch"] = f"feature/{uuid.uuid4().hex[:8]}"
    named = {"tenant": branch["tenant"], "graph": scene.graph, "name": branch["branch"]}
    send(scene.system, "CreateBranch", named)

    def staged(method: str, params: dict) -> None:
        txn = send(client, "BeginTxn", {"graph": None, "isolation": None})
        txn = txn["txn_id"] if isinstance(txn, dict) else txn
        send(client, method, {"txn_id": txn, "graph": None, **params})
        send(client, "Commit", {"txn_id": txn, "idempotency_key": None})

    def by_branch(method: str, params: dict) -> None:
        mutation = {"method": method, "params": params}
        send(client, "BranchWrite", {**branch, "mutation": mutation})

    doors = {
        "plain": lambda method, params: send(client, method, params),
        "batch": lambda method, params: send(
            client, "Batch", {"operations": [{"op": method, **params}]}
        ),
        "envelope": lambda method, params: client.changes.apply(
            envelope(scene.graph, (method, params))
        ),
    }
    if who == "system":  # Only its maker writes a branch.
        doors["branch"] = by_branch
    before = scene.system.lifecycle.to_msgpack()
    for door, write in doors.items():
        for method, params in (
            ("AddNode", new),
            ("CreateNodeIfAbsent", new),
            ("CompareAndSetNodeFields", change),
        ):
            if door == "batch" and method == "AddNode":
                continue  # A batch has no such operation.
            told = _refusal(lambda w=write, m=method, p=params: w(m, p))
            assert "INVALID_ARGUMENT" in told, (door, method, told)
    for method, params in (("TxnAddNode", new), ("TxnCas", change)):
        told = _refusal(lambda m=method, p=params: staged(m, p))
        assert "INVALID_ARGUMENT" in told, (method, told)
    assert scene.system.lifecycle.to_msgpack() == before
    _still_works(scene)


#: A row that says more than its writer may, in the form the engine keeps it.
MADE_UP = {
    "a claimed work item": {**labelled("WorkItem"), "status": "leased"},
    "an approved proposal": {
        **labelled("Proposal"),
        "project": "p",
        "evidence": "[]",
        "status": "approved",
    },
    "an evolving project": {**labelled("ProjectMode"), "mode": "evolving"},
}


@pytest.mark.parametrize("made_up", sorted(MADE_UP))
@pytest.mark.parametrize("way", ["FromMsgpack", "Reconcile", "ApplyLedger"])
def test_who_may_only_write_a_graph_brings_no_state_in_an_image(
    scene: Scene, way: str, made_up: str
) -> None:
    """Only System and an administrator of the instance bring an image back as it is."""
    graph = f"image-{uuid.uuid4().hex}"
    scene.system.tenants.create(graph, graph_type="Global")
    register_commons_agents(AGENT, graph=graph)
    node, row = f"urn:image:{uuid.uuid4().hex}", msgpack.packb(MADE_UP[made_up])
    with SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(agent_id=AGENT),
    ) as writer:
        writer.nodes.add("urn:own", labelled("Note"))
        image = msgpack.unpackb(bytes(writer.lifecycle.to_msgpack()), raw=False)

        def bring(content: bytes) -> object:
            image["nodes"] = [[node, list(content)]]
            packed = msgpack.packb({**image, "edges": []})
            params = {
                "FromMsgpack": {"msgpack": packed},
                "Reconcile": {"graph_name": graph, "msgpack": packed},
                "ApplyLedger": {"transactions": [f"ADD_NODE|{node}|{content.hex()}"]},
            }
            return send(writer, way, params[way])

        assert "ACCESS_DENIED" in _refusal(lambda: bring(row))
        assert not writer.nodes.has(node)
        # The same call brings in a plain row, so the refusal is one of the row.
        bring(msgpack.packb(labelled("Note")))
        assert writer.nodes.has(node)
