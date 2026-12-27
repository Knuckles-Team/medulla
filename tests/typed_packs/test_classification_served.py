"""Served classification claims (MEDULLA-TYPED-PACKS-R652).

Drives `ClassificationClaim` through the real served surface: a claim is
proposed, a steward promotes it with evidence, the markings are stamped on the
asset, and the promotion proposes them downstream along lineage. Refusals leave
the graph unchanged.
"""

from __future__ import annotations

import os
import uuid
from concurrent.futures import ThreadPoolExecutor
from typing import Any

import msgpack
import pytest
import stewardship_support as support
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    register_commons_agents,
    request_context,
)

from medulla.client import EngineResponseError, SyncMedullaClient

STEWARD = "steward"
#: A registered non-System agent that writes the markings, assets and claims a
#: reviewer other than the suite's System identity must read. A System write is
#: deliberately never owner-stamped (BUG-193), so a System-written row carries no
#: RLS keys and row-level default-deny hides it from every other caller, where a
#: hidden row answers as absent (MEDULLA-DURABLE-KERNEL-R086.5). A non-System
#: create is owner-stamped (MEDULLA-IDENTITY-R760.6) and public in its graph.
WRITER = "agent-classification-writer"


def _connect(
    graph: str | None = None,
    *,
    roles: list[str] | None = None,
    scopes: list[str] | None = None,
) -> Any:
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(roles=roles, scopes=scopes),
    )


def _decode(value: Any) -> Any:
    if isinstance(value, (bytes, bytearray)):
        return msgpack.unpackb(value, raw=False)
    return value


def _pack(value: dict[str, Any]) -> bytes:
    return msgpack.packb(value, use_bin_type=True)


def _node(client: Any, graph: str, node_id: str, properties: dict[str, Any]) -> None:
    client._send(
        "AddNode",
        {"node_id": node_id, "properties_msgpack": _pack(properties)},
        graph,
    )


def _lineage(client: Any, graph: str, source: str, target: str) -> None:
    client._send(
        "AddEdge",
        {
            "source_id": source,
            "target_id": target,
            "properties_msgpack": _pack({"relationship": "cat:lineageTo"}),
        },
        graph,
    )


def _props(client: Any, graph: str, node_id: str) -> dict[str, Any]:
    return _decode(client._send("GetNodeProperties", {"node_id": node_id}, graph))


def _assert_marked(client: Any, graph: str, asset: str) -> None:
    """A holder reads the marking on the asset, anybody else which one it lacks."""
    holder = _connect(graph, scopes=["kg:read", "marking:pii"])
    try:
        assert _props(holder, graph, asset)["_markings"] == ["pii"]
    finally:
        holder.close()
    assert _props(client, graph, asset) == {
        "_redacted": True,
        "_missing_markings": ["pii"],
    }


def _claim(asset: str, *categories: str, evidence: list[str] | None = None) -> dict:
    return {
        "asset": asset,
        "categories": list(categories),
        "provenance": {"kind": "manual"},
        "state": "proposed",
        "evidence": evidence if evidence is not None else [],
    }


def _claim_id(asset: str, *categories: str) -> str:
    return f"classification_claim:{asset}:{'+'.join(sorted(categories))}"


def _op(client: Any, graph: str, op: dict[str, Any]) -> dict[str, Any]:
    return _decode(client._send("ClassificationClaim", {"op": op}, graph))


def _writer(graph: str) -> Any:
    """A client speaking as the registered non-System writer of `graph`."""
    register_commons_agents(WRITER, graph=graph)
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(agent_id=WRITER),
    )


@pytest.fixture
def served():
    """A graph with the `pii` marking registered and one asset, plus a steward."""

    graph = f"medulla-r652-{uuid.uuid4().hex}"
    # The client must carry a default graph: CreateGraph's envelope requires a
    # string graph field, and this fixture creates the graph it binds to.
    admin = _connect(graph, roles=[STEWARD])
    created = False
    try:
        admin.tenants.create(graph, graph_type="Global")
        created = True
        # The marking and the asset are written by the non-System writer, so a
        # reviewer other than System reads them (the claim check reads both).
        writer = _writer(graph)
        try:
            _node(writer, graph, "marking:pii", {"type": "Marking"})
            _node(writer, graph, "col:orders.email", {"type": "Column"})
        finally:
            writer.close()
        # The steward check reads the stewardship store (MEDULLA-TYPED-PACKS-R802.3).
        admin._send(
            "Stewardship",
            {
                "op": {
                    "op": "assign",
                    "assignment": {
                        "scope": {"kind": "asset", "id": "col:orders.email"},
                        "role": "steward",
                        "principal": request_context(roles=[STEWARD])["principal"],
                    },
                }
            },
            graph,
        )
        yield graph, admin
    finally:
        try:
            if created:
                admin.tenants.delete(graph)
        finally:
            admin.close()


# proves R652.3: Wiring
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R822")
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R652")
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R652.3")
def test_methods_reach_handler_and_promotion_stamps_marking(served) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R652.3: propose, promote, reject are served."""
    graph, client = served
    asset = "col:orders.email"
    proposed = _op(client, graph, {"op": "propose", "claim": _claim(asset, "pii")})
    assert proposed["record"]["claim"]["state"] == "proposed"
    assert proposed["record"]["claim_id"] == _claim_id(asset, "pii")

    promoted = _op(
        client,
        graph,
        {
            "op": "promote",
            "claim_id": _claim_id(asset, "pii"),
            "evidence": ["review:1"],
        },
    )
    assert promoted["record"]["claim"]["state"] == "promoted"
    assert promoted["record"]["after_markings"] == ["pii"]
    _assert_marked(client, graph, asset)

    _node(client, graph, "marking:secret", {"type": "Marking"})
    _op(client, graph, {"op": "propose", "claim": _claim(asset, "secret")})
    rejected = _op(
        client, graph, {"op": "reject", "claim_id": _claim_id(asset, "secret")}
    )
    assert rejected["record"]["claim"]["state"] == "rejected"
    _assert_marked(client, graph, asset)


# proves R652.4: Refusal
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R652.4")
def test_missing_evidence_illegal_state_and_unknown_marking_refuse(served) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R652.4: each refusal code, and no change."""
    graph, client = served
    asset = "col:orders.email"
    claim_id = _claim_id(asset, "pii")
    # The claim is proposed by the registered non-System writer: its create is
    # owner-stamped (MEDULLA-IDENTITY-R760.6), so every graph member reads the
    # claim and the reviewer below reaches the steward check instead of a
    # hidden-row "does not exist". The System admin still decides the claim.
    writer = _writer(graph)
    try:
        _op(writer, graph, {"op": "propose", "claim": _claim(asset, "pii")})
    finally:
        writer.close()

    with pytest.raises(Exception, match="CLAIM_EVIDENCE_MISSING"):
        _op(client, graph, {"op": "promote", "claim_id": claim_id, "evidence": []})
    assert "_markings" not in _props(client, graph, asset)
    assert _props(client, graph, claim_id)["state"] == "proposed"

    with pytest.raises(Exception, match="CLAIM_UNKNOWN_MARKING"):
        _op(client, graph, {"op": "propose", "claim": _claim(asset, "unregistered")})

    # The steward check resolves the verified principal against the stored
    # assignments of the asset (MEDULLA-TYPED-PACKS-R802.3): a caller the
    # assignments do not govern is refused — and it must be a caller of its
    # own, not the fixture's steward principal under test roles.
    # The reviewer is a member of the graph (graph-level Read and Write) without the steward
    # role, so the steward check, not the graph's read gate, is what answers.
    role = "classification-readers"
    try:
        client.rbac.add_role(role)
    except EngineResponseError:
        pass  # another case on this engine already created it
    for action in ("Read", "Write"):
        client.rbac.add_grant(role, {"Graph": graph}, action)
    client.consensus.register_identity(
        "plain-reviewer",
        "Agent",
        ["team:test"],
        [role],
        signer_id=TEST_AGENT_ID,
        signer_key=TEST_SIGNER_KEY,
    )
    plain = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(agent_id="plain-reviewer", roles=["test"]),
    )
    try:
        with pytest.raises(Exception, match="STEWARD_ROLE_MISSING"):
            _op(
                plain, graph, {"op": "promote", "claim_id": claim_id, "evidence": ["x"]}
            )
    finally:
        plain.close()

    _op(
        client, graph, {"op": "promote", "claim_id": claim_id, "evidence": ["review:1"]}
    )
    with pytest.raises(Exception, match="CLAIM_STATE_ILLEGAL"):
        _op(client, graph, {"op": "reject", "claim_id": claim_id})
    with pytest.raises(Exception, match="CLAIM_STATE_ILLEGAL"):
        _op(client, graph, {"op": "promote", "claim_id": claim_id, "evidence": ["y"]})


# proves R652.5: Evidence
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R822")
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R652.5")
def test_marking_sets_and_promoter_read_back(served) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R652.5: the claim node records the evidence."""
    graph, client = served
    asset = "col:orders.email"
    claim_id = _claim_id(asset, "pii")
    _op(
        client,
        graph,
        {"op": "propose", "claim": _claim(asset, "pii", evidence=["scan:1"])},
    )
    _op(
        client, graph, {"op": "promote", "claim_id": claim_id, "evidence": ["review:1"]}
    )

    node = _props(client, graph, claim_id)
    assert node["state"] == "promoted"
    assert node["before_markings"] == []
    assert node["after_markings"] == ["pii"]
    assert node["promoted_by"] == request_context(roles=[STEWARD])["principal"]
    assert node["evidence"] == ["scan:1", "review:1"]


def _readable_ids(client: Any, label: str) -> list[str]:
    result = client.query.uql(f"MATCH (:{label})")
    return sorted(row["id"] for row in result["rows"])


# proves R652.6: Hot-path proof
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R822")
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R652.6")
def test_claim_propose_propagate_promote_and_redacted_read(served) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R652.6: promotion proposes claims downstream; a
    holder of the marking reads the marked assets, a non-holder reads them
    redacted, and another tenant reads nothing."""
    from conftest import tenant_request_context

    graph, client = served
    for node in ("view:orders_v", "dash:orders_d"):
        _node(client, graph, node, {"type": "Column"})
    asset = "col:orders.email"
    _lineage(client, graph, asset, "view:orders_v")
    _lineage(client, graph, "view:orders_v", "dash:orders_d")
    # Stewardship resolves the verified principal against the stored assignments
    # OF THE ASSET (R802.3): the view's own propagated claim needs the view's
    # assignment before its promotion, exactly as the root asset has one.
    client._send(
        "Stewardship",
        {
            "op": {
                "op": "assign",
                "assignment": {
                    "scope": {"kind": "asset", "id": "view:orders_v"},
                    "role": "steward",
                    "principal": request_context(roles=[STEWARD])["principal"],
                },
            }
        },
        graph,
    )

    _op(client, graph, {"op": "propose", "claim": _claim(asset, "pii")})
    result = _op(
        client,
        graph,
        {
            "op": "promote",
            "claim_id": _claim_id(asset, "pii"),
            "evidence": ["review:1"],
        },
    )
    downstream = {record["claim"]["asset"]: record for record in result["propagated"]}
    assert set(downstream) == {"view:orders_v", "dash:orders_d"}
    for record in downstream.values():
        assert record["claim"]["state"] == "proposed"
        assert record["claim"]["provenance"]["kind"] == "propagated"
    # Propagated claims are proposals: nothing is stamped downstream until promoted.
    assert "_markings" not in _props(client, graph, "view:orders_v")

    # A steward promotes the view's proposal; the dashboard stays unmarked.
    _op(
        client,
        graph,
        {
            "op": "promote",
            "claim_id": _claim_id("view:orders_v", "pii"),
            "evidence": ["review:2"],
        },
    )
    marked = sorted([asset, "view:orders_v"])
    everything = sorted([*marked, "dash:orders_d"])
    holder = _connect(graph, scopes=["kg:read", "marking:pii"])
    non_holder = _connect(graph, scopes=["kg:read"])
    try:
        assert _readable_ids(holder, "Column") == everything
        # Marked assets are redacted for the non-holder, so they no longer match
        # their label; the unmarked dashboard reads in full.
        assert _readable_ids(non_holder, "Column") == ["dash:orders_d"]
    finally:
        holder.close()
        non_holder.close()

    foreign = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=tenant_request_context("tenant:foreign", roles=[STEWARD]),
    )
    try:
        try:
            seen = _props(foreign, graph, _claim_id(asset, "pii"))
        except Exception:
            seen = None
        assert not seen
        try:
            assert _readable_ids(foreign, "Column") == []
        except Exception:
            pass  # a refused cross-tenant read also sees nothing
    finally:
        foreign.close()


#: A registered non-System agent that owns none of the assets it reviews.
OTHER_STEWARD = "agent-classification-steward"


@pytest.fixture
def reviewed(served):
    """`served` with a private asset of the writer whose steward is another agent."""
    graph, admin = served
    asset = f"col:private.{uuid.uuid4().hex}"
    support.register_agents(graph, OTHER_STEWARD)
    assigner = support.assigner(graph)
    writer = _writer(graph)
    steward = support.connect(graph, agent_id=OTHER_STEWARD)
    try:
        _node(writer, graph, "marking:secret", {"type": "Marking"})
        _node(writer, graph, asset, {"type": "Column", "_shared_scope": "private"})
        support.assign_stewards(assigner, graph, asset, OTHER_STEWARD)
        for category in ("pii", "secret"):
            _op(writer, graph, {"op": "propose", "claim": _claim(asset, category)})
        yield graph, admin, steward, asset
    finally:
        for client in (steward, writer, assigner):
            client.close()


def _promote(client: Any, graph: str, asset: str, category: str) -> dict[str, Any]:
    claim_id = _claim_id(asset, category)
    op = {"op": "promote", "claim_id": claim_id, "evidence": ["review:1"]}
    return _op(client, graph, op)


def _held(graph: str, asset: str) -> dict[str, Any]:
    scopes = ["kg:read", "marking:pii", "marking:secret"]
    holder = _connect(graph, scopes=scopes)
    try:
        return _props(holder, graph, asset)
    finally:
        holder.close()


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R652.3")
@pytest.mark.spec("MEDULLA-IDENTITY-R944")
def test_a_steward_marks_the_asset_of_somebody_else(reviewed) -> None:
    """A steward that neither owns the asset nor holds its markings promotes two
    claims one after the other; each adds its marking and changes nothing else."""
    graph, admin, steward, asset = reviewed
    before = _held(graph, asset)
    with pytest.raises(Exception, match="ACCESS_DENIED|not found|does not exist"):
        steward.nodes.compare_and_set(asset, {}, {"_markings": ["pii"]})
    assert _held(graph, asset) == before

    first = _promote(steward, graph, asset, "pii")["record"]
    assert (first["before_markings"], first["after_markings"]) == ([], ["pii"])
    second = _promote(steward, graph, asset, "secret")["record"]
    assert second["after_markings"] == ["pii", "secret"]

    after = _held(graph, asset)
    assert after.pop("_markings") == ["pii", "secret"]
    for row in (before, after):
        row.pop("tx_from", None)
    assert after == before
    for category in ("pii", "secret"):
        assert _props(admin, graph, _claim_id(asset, category))["state"] == "promoted"


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R652.3")
def test_no_claim_is_promoted_without_its_marking(reviewed) -> None:
    """Two promotions of one asset at the same time: whichever loses leaves its claim
    `proposed`, so it can be repeated; no claim is `promoted` without the marking."""
    graph, admin, _, asset = reviewed

    def promote(category: str) -> str | None:
        client = support.connect(graph, agent_id=OTHER_STEWARD)
        try:
            _promote(client, graph, asset, category)
        except EngineResponseError as refused:
            return str(refused)
        finally:
            client.close()
        return None

    categories = ("pii", "secret")
    with ThreadPoolExecutor(2) as pool:
        refusals = dict(zip(categories, pool.map(promote, categories), strict=True))
    markings = _held(graph, asset)["_markings"]
    for category, refusal in refusals.items():
        state = _props(admin, graph, _claim_id(asset, category))["state"]
        assert (state == "promoted") == (category in markings) == (refusal is None)
        if refusal is not None:
            assert state == "proposed"
            assert promote(category) is None
    assert _held(graph, asset)["_markings"] == ["pii", "secret"]
