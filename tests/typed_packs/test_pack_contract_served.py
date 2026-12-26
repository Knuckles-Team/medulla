"""Served release contract of a connector pack (MEDULLA-TYPED-PACKS-R107.3, R107.4).

Through the served ``ConnectorPack.Import``: the release a pack would activate is
diffed against the one the head activated before anything commits. An additive
release commits and becomes the active one. A release that removes a class is
held behind a change request and answers ``CONTRACT_BREAK_PENDING`` with its
breaks; one that removes a class stored data still names answers
``CLASS_IN_USE``. In both refusals the head, and so the active version, is
unchanged. Only the importing tenant's graphs count: another tenant's data in
the same store never holds back a withdrawal.
"""

from __future__ import annotations

import asyncio
import os
import uuid
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path
from typing import Any

import msgpack
import pytest
import stewardship_support as support
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    bootstrap_context,
    find_server_binary,
    request_context,
    spawn_server,
    stop_server,
    strict_server_env,
    tenant_request_context,
    wait_for_server,
)
from ontology_pack_support import (
    attach_pack,
    connect,
    import_entries,
    ontology_entry,
    violation_codes,
)

from medulla import ConnectorPackClient
from medulla.client import MedullaClient, SyncMedullaClient
from medulla.generated.connector_pack import PackHeadRef

CORE = "https://knuckles-team.github.io/ontology/core"
WORK_ITEM = f"{CORE}#WorkItem"
FOREIGN_TENANT = "tenant:foreign"
HEADER = (
    "@prefix owl: <http://www.w3.org/2002/07/owl#> .\n"
    "@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n"
)


def _ontology(base: str, classes: list[str]) -> str:
    """Each named class is a direct subclass of the core work item."""
    return HEADER + "".join(
        f"<{base}#{name}> a owl:Class ; rdfs:subClassOf <{WORK_ITEM}> .\n"
        for name in classes
    )


def _head(receipt: dict) -> PackHeadRef:
    return PackHeadRef(
        binding_revision=receipt["binding_revision"],
        pack_digest=receipt["pack_digest"],
    )


async def _status_head(admin: MedullaClient, connector: str) -> tuple[int, str]:
    status = await ConnectorPackClient(admin).status(
        tenant_id=TEST_TENANT, connector=connector
    )
    assert status.head is not None
    return status.head.binding_revision, str(status.head.pack_digest)


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R107.3")
def test_diff_runs_in_import_before_commit() -> None:
    async def exercise() -> None:
        connector = f"contract-diff-{uuid.uuid4().hex[:8]}"
        base = f"https://example.org/{connector}"
        entry = lambda classes: [  # noqa: E731
            ontology_entry(connector, "vocabulary", _ontology(base, classes))
        ]
        admin = await connect()
        try:
            first = await import_entries(
                admin, connector, entry(["Ticket", "Incident"])
            )
            assert first["result"] == "imported", first
            # An additive release applies at once and becomes the active one.
            second = await import_entries(
                admin,
                connector,
                entry(["Ticket", "Incident", "Epic"]),
                expected_head=_head(first["receipt"]),
            )
            assert second["result"] == "imported", second
            active = await _status_head(admin, connector)
            assert active[0] == second["receipt"]["binding_revision"]

            # A release that drops a class is diffed before the commit: it
            # never reaches the head, so the active release is still the second.
            breaking = await import_entries(
                admin,
                connector,
                entry(["Ticket", "Epic"]),
                expected_head=_head(second["receipt"]),
            )
            assert breaking["result"] == "rejected", breaking
            assert await _status_head(admin, connector) == active

            # The refusal held the release: the head accepts the next additive
            # release against the unchanged head.
            third = await import_entries(
                admin,
                connector,
                entry(["Ticket", "Incident", "Epic", "Story"]),
                expected_head=_head(second["receipt"]),
            )
            assert third["result"] == "imported", third
        finally:
            await admin.close()

    asyncio.run(exercise())


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R107.4")
def test_breaking_and_in_use_refuse() -> None:
    async def exercise() -> None:
        tag = uuid.uuid4().hex[:8]
        connector = f"contract-break-{tag}"
        base = f"https://example.org/{connector}"
        graph = f"contract-break-{tag}"
        entry = lambda classes: [  # noqa: E731
            ontology_entry(connector, "vocabulary", _ontology(base, classes))
        ]
        admin = await connect()
        try:
            first = await import_entries(
                admin, connector, entry(["Ticket", "Incident"])
            )
            assert first["result"] == "imported", first
            head = _head(first["receipt"])
            active = await _status_head(admin, connector)

            # No data names the removed class: the release is held, with its break.
            pending = await import_entries(
                admin, connector, entry(["Ticket"]), expected_head=head
            )
            assert violation_codes(pending) == {"CONTRACT_BREAK_PENDING"}, pending
            assert any(f"{base}#Incident" == v["uri"] for v in pending["violations"]), (
                pending
            )
            assert pending["budget_exhausted"] is False, pending
            assert await _status_head(admin, connector) == active

            # A graph composing the head holds a fact typed with the class.
            await admin.tenants.create(graph)
        finally:
            await admin.close()

        client = await MedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            verified_context=request_context(),
            graph_name=graph,
        )
        try:
            await attach_pack(client, connector)
            await client.rdf.add_triples(
                turtle=(
                    f"@prefix ex: <{base}#> .\n"
                    "@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .\n"
                    "<https://example.org/data/case-1> rdf:type ex:Incident .\n"
                )
            )
            admin = await connect()
            try:
                in_use = await import_entries(
                    admin, connector, entry(["Ticket"]), expected_head=head
                )
                assert violation_codes(in_use) == {"CLASS_IN_USE"}, in_use
                assert [v["uri"] for v in in_use["violations"]] == [f"{base}#Incident"]
                assert await _status_head(admin, connector) == active
            finally:
                await admin.close()
        finally:
            await client.tenants.delete(graph)
            await client.close()

    asyncio.run(exercise())


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R107.4")
def test_a_rejected_release_is_not_held_again() -> None:
    tag = uuid.uuid4().hex[:8]
    connector = f"contract-reject-{tag}"
    base = f"https://example.org/{connector}"

    async def offer(classes: list[str], prior: dict | None = None) -> dict:
        admin = await connect()
        try:
            return await import_entries(
                admin,
                connector,
                [ontology_entry(connector, "vocabulary", _ontology(base, classes))],
                expected_head=None if prior is None else _head(prior),
            )
        finally:
            await admin.close()

    async def held_releases() -> list[tuple[str, str | None]]:
        admin = await connect()
        try:
            status = await ConnectorPackClient(admin).status(
                tenant_id=TEST_TENANT, connector=connector, full=True
            )
            return [
                (getattr(held.status, "value", held.status), held.reason)
                for held in status.held_releases or []
            ]
        finally:
            await admin.close()

    first = asyncio.run(offer(["Ticket", "Incident", "Epic"]))["receipt"]
    breaking = asyncio.run(offer(["Ticket", "Epic"], first))
    assert violation_codes(breaking) == {"CONTRACT_BREAK_PENDING"}, breaking
    assert asyncio.run(held_releases()) == [("pending", None)]

    graph = f"pack-rejection-{tag}"
    client = support.connect(graph)
    try:
        client.tenants.create(graph, graph_type="Global")
        support.register_agents(graph, support.REVIEWER)
        _reviewed_request(
            graph,
            f"pack:{connector}",
            breaking["held"]["change_request"]["proposed_digest"],
            {"approve": False, "reason": "incidents are still in use"},
        )
    finally:
        try:
            client.tenants.delete(graph)
        finally:
            client.close()

    rejected = [("rejected", "incidents are still in use")]
    assert asyncio.run(held_releases()) == rejected
    again = asyncio.run(offer(["Ticket", "Epic"], first))
    assert violation_codes(again) == {"CONTRACT_BREAK_REJECTED"}, again
    assert "incidents are still in use" in str(again["violations"])
    assert asyncio.run(held_releases()) == rejected
    # Another release begins anew.
    other = asyncio.run(offer(["Ticket"], first))
    assert violation_codes(other) == {"CONTRACT_BREAK_PENDING"}, other
    assert asyncio.run(held_releases()) == [*rejected, ("pending", None)]


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R107.5")
def test_receipt_carries_digests_break_count_and_request() -> None:
    async def exercise() -> None:
        tag = uuid.uuid4().hex[:8]
        connector = f"contract-receipt-{tag}"
        base = f"https://example.org/{connector}"
        entry = lambda classes: [  # noqa: E731
            ontology_entry(connector, "vocabulary", _ontology(base, classes))
        ]
        admin = await connect()
        try:
            # A first release has no previous digest and no breaks.
            first = await import_entries(
                admin, connector, entry(["Ticket", "Incident"])
            )
            assert first["result"] == "imported", first
            first_release = first["receipt"]["release"]
            assert first_release["previous_contract_digest"] is None
            assert first_release["contract_digest"].startswith("sha256:")
            assert first_release["break_count"] == 0
            assert first_release.get("change_request") is None

            # An additive re-import names both contract digests and no breaks.
            second = await import_entries(
                admin,
                connector,
                entry(["Ticket", "Incident", "Epic"]),
                expected_head=_head(first["receipt"]),
            )
            assert second["result"] == "imported", second
            second_release = second["receipt"]["release"]
            assert (
                second_release["previous_contract_digest"]
                == first_release["contract_digest"]
            )
            assert second_release["contract_digest"] != first_release["contract_digest"]
            assert second_release["break_count"] == 0
            assert second_release.get("change_request") is None

            # A breaking re-import is held: its answer carries the diff and the request.
            breaking = await import_entries(
                admin,
                connector,
                entry(["Ticket", "Epic"]),
                expected_head=_head(second["receipt"]),
            )
            assert breaking["result"] == "rejected", breaking
            held = breaking["held"]
            assert held["break_count"] >= 1
            assert held["previous_contract_digest"] == second_release["contract_digest"]
            assert held["contract_digest"].startswith("sha256:")
            assert held["change_request"]["target"] == f"pack:{connector}"
            assert held["change_request"]["proposed_digest"].startswith("sha256:")
        finally:
            await admin.close()

    asyncio.run(exercise())


async def _foreign_view(connector: str) -> object:
    """What a verified principal of a second tenant, on the same served engine, sees of
    `connector`: the refusal its tenant gets, or its own (absent) head. It is never the
    first tenant's head."""
    foreign = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=tenant_request_context(FOREIGN_TENANT),
    )
    try:
        views: list[object] = []
        for tenant in (TEST_TENANT, FOREIGN_TENANT):
            try:
                status = await ConnectorPackClient(foreign).status(
                    tenant_id=tenant, connector=connector
                )
                views.append(
                    None
                    if status.head is None
                    else (status.head.binding_revision, str(status.head.pack_digest))
                )
            except Exception as refusal:
                views.append(f"refused:{type(refusal).__name__}")
        assert all(
            view is None or str(view).startswith("refused:") for view in views
        ), views
        return views
    finally:
        await foreign.close()


def _typed_ontology(base: str, range_type: str) -> str:
    """One class and one datatype property whose declared range is `range_type`."""
    return (
        HEADER
        + "@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .\n"
        + f"<{base}#Ticket> a owl:Class ; rdfs:subClassOf <{WORK_ITEM}> .\n"
        + f"<{base}#priority> a owl:DatatypeProperty ; rdfs:domain <{base}#Ticket> ;"
        + f" rdfs:range xsd:{range_type} .\n"
    )


def _reviewed_request(graph: str, target: str, digest: str, verdict: dict) -> str:
    """Open the change request of a held release and have the reviewer judge it."""
    reviewer = support.connect(agent_id=support.REVIEWER)
    try:
        # The assign and the request are opened by the registered non-System
        # assigner (the approved_request pattern): a non-System create is
        # owner-stamped (MEDULLA-IDENTITY-R760.6), so the reviewer can read
        # the rows it reviews — a System write carries no owner and a hidden
        # row answers as absent. System keeps the apply.
        opener = support.assigner(graph)
        try:
            support.assign_stewards(
                opener,
                graph,
                target,
                support.principal(),
                support.principal(support.REVIEWER),
            )
            request_id = support.open_request(opener, graph, target, digest)
            support.stewardship(
                reviewer, graph, {"op": "review", "request_id": request_id, **verdict}
            )
            return request_id
        finally:
            opener.close()
    finally:
        reviewer.close()


async def _offer(
    connector: str, base: str, classes: list[str], prior: dict | None = None
) -> dict:
    admin = await connect()
    try:
        return await import_entries(
            admin,
            connector,
            [ontology_entry(connector, "vocabulary", _ontology(base, classes))],
            expected_head=None if prior is None else _head(prior),
        )
    finally:
        await admin.close()


async def _held_statuses(connector: str) -> list[str]:
    admin = await connect()
    try:
        status = await ConnectorPackClient(admin).status(
            tenant_id=TEST_TENANT, connector=connector, full=True
        )
        return [
            getattr(held.status, "value", held.status)
            for held in status.held_releases or []
        ]
    finally:
        await admin.close()


@contextmanager
def _held_release(label: str) -> Iterator[tuple[str, str, str]]:
    """A breaking release that is held, and a graph in which a stranger may write."""
    tag = uuid.uuid4().hex[:8]
    connector = f"{label}-{tag}"
    base = f"https://example.org/{connector}"
    first = asyncio.run(_offer(connector, base, ["Ticket", "Epic"]))["receipt"]
    held = asyncio.run(_offer(connector, base, ["Ticket"], first))
    assert violation_codes(held) == {"CONTRACT_BREAK_PENDING"}, held
    graph = f"{label}-graph-{tag}"
    client = support.connect(graph)
    try:
        client.tenants.create(graph, graph_type="Global")
        support.register_agents(graph, support.REVIEWER, support.STRANGER)
        yield connector, held["held"]["change_request"]["proposed_digest"], graph
    finally:
        try:
            client.tenants.delete(graph)
        finally:
            client.close()


def _refusal_of(call) -> str:
    """The refusal of `call`, or an empty text when it was served."""
    try:
        call()
    except Exception as refused:
        return str(refused)
    return ""


def _planted_request(
    connector: str, digest: str, state: str
) -> tuple[str, dict[str, object]]:
    """The row of a change request that no stewardship operation wrote."""
    target = f"pack:{connector}"
    request_id = f"change_request:{TEST_TENANT}:{target}:{digest}"
    stranger = support.principal(support.STRANGER)
    return request_id, {
        "type": "cat:CatalogChangeRequest",
        "request_id": request_id,
        "target": target,
        "state": state,
        "proposed_digest": digest,
        "opened_by": "somebody-else",
        "reviewers": [stranger],
        "verdicts": [{"principal": stranger, "approve": state == "approved"}],
        "digest_before": "",
        "tenant_id": TEST_TENANT,
    }


def _plant(
    stranger: Any, graph: str, request_id: str, row: dict[str, object]
) -> None:
    """Store `row` as an administrator, after its beneficiary was refused."""
    refused = _refusal_of(lambda: stranger.nodes.add(request_id, row))
    assert "ACCESS_DENIED" in refused and "confers authority" in refused
    administrator = support.assigner(graph)
    try:
        administrator._send(
            "AddNode",
            {
                "node_id": request_id,
                "properties_msgpack": msgpack.packb(row, use_bin_type=True),
            },
            graph,
        )
        stored = administrator._send("GetNodeProperties", {"node_id": request_id}, graph)
    finally:
        administrator.close()
    assert support.decode(stored)["state"] == row["state"]


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R107.7")
def test_a_planted_request_does_not_activate_a_held_release() -> None:
    """An approved request that no review made decides nothing, though it is stored."""
    with _held_release("contract-plant") as (connector, digest, graph):
        before = asyncio.run(_active_head(connector))
        request_id, row = _planted_request(connector, digest, "approved")
        stranger = support.connect(graph, agent_id=support.STRANGER)
        try:
            _plant(stranger, graph, request_id, row)
            apply = {"op": "apply", "request_id": request_id}
            applied = _refusal_of(lambda: support.stewardship(stranger, graph, apply))
        finally:
            stranger.close()
        assert asyncio.run(_active_head(connector)) == before
        assert asyncio.run(_held_statuses(connector)) == ["pending"]
        assert applied


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R107.7")
def test_a_refused_review_does_not_end_a_hold() -> None:
    """The review of a request that is already rejected is refused, and ends no hold for
    somebody the hold does not name."""
    with _held_release("contract-refuse") as (connector, digest, graph):
        request_id, row = _planted_request(connector, digest, "rejected")
        stranger = support.connect(graph, agent_id=support.STRANGER)
        try:
            _plant(stranger, graph, request_id, row)
            verdict = {"op": "review", "request_id": request_id, "approve": False}
            assert _refusal_of(lambda: support.stewardship(stranger, graph, verdict))
        finally:
            stranger.close()
        assert asyncio.run(_held_statuses(connector)) == ["pending"]


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R107.7")
def test_a_request_of_another_graph_does_not_decide_a_held_release() -> None:
    """A stranger who governs a graph of its own opens, reviews and applies nothing
    there that reaches the held release."""
    with _held_release("contract-bind") as (connector, digest, graph):
        target = f"pack:{connector}"
        before = asyncio.run(_active_head(connector))
        stranger = support.connect(graph, agent_id=support.STRANGER)
        reviewer = support.connect(graph, agent_id=support.REVIEWER)
        try:
            # The stranger owns a row under the name of the pack. It governs that
            # row, not the pack.
            stranger.nodes.add(target, {"type": "Dataset", "name": "mine"})
            assigned = _refusal_of(
                lambda: support.assign_stewards(
                    stranger, graph, target, support.principal(support.REVIEWER)
                )
            )
            opened = _refusal_of(
                lambda: support.open_request(stranger, graph, target, digest)
            )
            request_id = f"change_request:{TEST_TENANT}:{target}:{digest}"
            for op in (
                {"op": "review", "request_id": request_id, "approve": True},
                {"op": "apply", "request_id": request_id},
            ):
                _refusal_of(lambda op=op: support.stewardship(reviewer, graph, op))
        finally:
            stranger.close()
            reviewer.close()
        assert asyncio.run(_active_head(connector)) == before
        assert asyncio.run(_held_statuses(connector)) == ["pending"]
        assert "ACCESS_DENIED" in assigned, assigned
        assert "ACCESS_DENIED" in opened or "STEWARD_ROLE_MISSING" in opened, opened


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R107.7")
def test_a_held_release_waits_for_one_request() -> None:
    """The first request opened for a held release is the one that decides it, until
    the graph that holds it is gone."""
    with _held_release("contract-one") as (connector, digest, graph):
        target = f"pack:{connector}"
        before = asyncio.run(_active_head(connector))
        first_graph = f"{graph}-first"
        client = support.connect(first_graph)
        reviewer = support.connect(graph, agent_id=support.REVIEWER)

        def open_in(where: str) -> str:
            opener = support.assigner(where)
            try:
                support.assign_stewards(
                    opener,
                    where,
                    target,
                    support.principal(),
                    support.principal(support.REVIEWER),
                )
                return support.open_request(opener, where, target, digest)
            finally:
                opener.close()

        try:
            client.tenants.create(first_graph, graph_type="Global")
            support.register_agents(first_graph, support.REVIEWER)
            first = open_in(first_graph)
            assert open_in(first_graph) == first
            support.register_agents(graph, support.REVIEWER)
            refused = _refusal_of(lambda: open_in(graph))
            assert "CONFLICT" in refused and first_graph in refused, refused
            client.tenants.delete(first_graph)
            second = open_in(graph)
            for op in (
                {"op": "review", "request_id": second, "approve": True},
                {"op": "apply", "request_id": second},
            ):
                assert asyncio.run(_active_head(connector)) == before
                support.stewardship(reviewer, graph, op)
            assert asyncio.run(_active_head(connector)) != before
        finally:
            client.close()
            reviewer.close()


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R107.7")
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R802.9")
def test_only_the_stewards_of_a_pack_review_its_release() -> None:
    """The steward of another asset, scheme or domain is no reviewer of a pack, and the
    steward whose role was revoked decides nothing."""
    with _held_release("contract-scope") as (connector, digest, graph):
        target = f"pack:{connector}"
        before = asyncio.run(_active_head(connector))
        steward = support.principal(support.REVIEWER)
        opener = support.assigner(graph)
        reviewer = support.connect(graph, agent_id=support.REVIEWER)
        try:
            reviewer.nodes.add("mine", {"type": "Dataset"})
            for kind in ("asset", "concept_scheme", "domain"):
                assignment = {
                    "scope": {"kind": kind, "id": "mine"},
                    "role": "steward",
                    "principal": steward,
                }
                support.stewardship(
                    opener, graph, {"op": "assign", "assignment": assignment}
                )
                request = {
                    "op": "open_change_request",
                    "target": target,
                    "proposed_digest": digest,
                    "scopes": {kind: "mine"},
                }
                refused = _refusal_of(
                    lambda op=request: support.stewardship(opener, graph, op)
                )
                assert "does not hold the target" in refused, refused
            support.assign_stewards(opener, graph, target, steward, "somebody-else")
            request_id = support.open_request(opener, graph, target, digest)
            role = {
                "scope": {"kind": "asset", "id": target},
                "role": "steward",
                "principal": steward,
            }
            support.stewardship(opener, graph, {"op": "revoke", "assignment": role})
            verdict = {"op": "review", "request_id": request_id, "approve": True}
            refused = _refusal_of(lambda: support.stewardship(reviewer, graph, verdict))
            assert "STEWARD_ROLE_MISSING" in refused, refused
        finally:
            opener.close()
            reviewer.close()
        assert asyncio.run(_active_head(connector)) == before
        assert asyncio.run(_held_statuses(connector)) == ["pending"]


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R107.7")
def test_a_row_named_like_the_pack_does_not_block_its_release() -> None:
    """Whoever may write in the graph of the request can make a row of the pack's name.
    Its digest says nothing about the release."""
    with _held_release("contract-row") as (connector, digest, graph):
        target = f"pack:{connector}"
        before = asyncio.run(_active_head(connector))
        opener = support.assigner(graph)
        reviewer = support.connect(graph, agent_id=support.REVIEWER)
        stranger = support.connect(graph, agent_id=support.STRANGER)
        try:
            support.assign_stewards(
                opener, graph, target, support.principal(support.REVIEWER)
            )
            request_id = support.open_request(opener, graph, target, digest)
            for op, content in (
                ({"op": "review", "request_id": request_id, "approve": True}, "one"),
                ({"op": "apply", "request_id": request_id}, "two"),
            ):
                stranger.nodes.add(
                    target, {"type": "Dataset", "content_digest": content}
                )
                support.stewardship(reviewer, graph, op)
        finally:
            for client in (opener, reviewer, stranger):
                client.close()
        assert asyncio.run(_active_head(connector)) != before


async def _active_head(connector: str) -> tuple[int, str]:
    admin = await connect()
    try:
        return await _status_head(admin, connector)
    finally:
        await admin.close()


# proves R107.6: Hot-path proof
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R107.6")
def test_breaking_release_waits_for_approval_then_serves() -> None:
    """Verifies MEDULLA-TYPED-PACKS-R107.6: release 3 retypes a property and waits; the
    stewardship approval installs the held pack, so release 3 serves."""
    tag = uuid.uuid4().hex[:8]
    connector = f"contract-approve-{tag}"
    base = f"https://example.org/{connector}"
    entry = lambda range_type: [  # noqa: E731
        ontology_entry(connector, "vocabulary", _typed_ontology(base, range_type))
    ]
    target = f"pack:{connector}"

    async def hold() -> tuple[dict, tuple[int, str], object]:
        admin = await connect()
        try:
            before_foreign = await _foreign_view(connector)
            first = await import_entries(admin, connector, entry("string"))
            assert first["result"] == "imported", first
            second = await import_entries(
                admin,
                connector,
                entry("string") + [ontology_entry(connector, "extra", HEADER)],
                expected_head=_head(first["receipt"]),
            )
            assert second["result"] == "imported", second
            active = await _status_head(admin, connector)
            third = await import_entries(
                admin,
                connector,
                entry("integer") + [ontology_entry(connector, "extra", HEADER)],
                expected_head=_head(second["receipt"]),
            )
            assert violation_codes(third) == {"CONTRACT_BREAK_PENDING"}, third
            # Queries still resolve through release 2.
            assert await _status_head(admin, connector) == active
            # A second tenant on the same engine sees nothing of the held release.
            assert await _foreign_view(connector) == before_foreign
            return third, active, before_foreign
        finally:
            await admin.close()

    held, active, foreign_before = asyncio.run(hold())
    graph = f"pack-approval-{tag}"
    # The client must carry a default graph: CreateGraph's envelope requires a
    # string graph field, and this test creates the graph it binds to (the
    # None-bound client sends a nil graph the engine's Request.graph: String
    # contract refuses).
    client = support.connect(graph)
    try:
        client.tenants.create(graph, graph_type="Global")
        support.register_agents(graph, support.REVIEWER)
        request_id = _reviewed_request(
            graph,
            target,
            held["held"]["change_request"]["proposed_digest"],
            {"approve": True},
        )
        applied = support.stewardship(
            client, graph, {"op": "apply", "request_id": request_id}
        )
        assert applied["change_request"]["state"] == "applied"
    finally:
        try:
            client.tenants.delete(graph)
        finally:
            client.close()

    async def serves() -> None:
        admin = await connect()
        try:
            revision, digest = await _status_head(admin, connector)
            assert revision > active[0]
            assert digest == str(held["pack_digest"])
            # The approval changed nothing for a second tenant.
            assert await _foreign_view(connector) == foreign_before
        finally:
            await admin.close()

    asyncio.run(serves())


OTHER_TENANT = "tenant:other"


def _tenant_context(tenant: str, base: dict[str, object]) -> dict[str, object]:
    return {**base, "tenant": tenant}


@contextmanager
def _engine(
    runtime: Path, persist: Path, tenant: str, *, bootstrap: bool
) -> Iterator[str]:
    """One served engine for `tenant` over the shared store in `persist`.

    The door admits one tenant per process (``MEDULLA_TENANT``), so the two
    tenants of one store are served one after the other by engines that open
    the same durable directory.
    """

    binary = find_server_binary()
    if binary is None:
        pytest.fail("no full-featured medulla-server binary is built")
    socket_path = str(runtime / f"{tenant.replace(':', '-')}.sock")
    log_path = runtime / f"{tenant.replace(':', '-')}.log"
    env = {
        **os.environ,
        **strict_server_env(
            str(runtime / "security"),
            auth_secret=os.environ["GRAPH_SERVICE_AUTH_SECRET"],
            persist_dir=str(persist),
        ),
        "MEDULLA_TENANT": tenant,
    }
    process = spawn_server(
        [binary, "--socket-path", socket_path], env=env, log_path=log_path
    )
    try:
        wait_for_server(
            process, socket_path, name=f"{tenant} engine", log_path=log_path
        )
        if bootstrap:
            system = SyncMedullaClient.connect(
                socket_path=socket_path,
                verified_context=_tenant_context(tenant, bootstrap_context()),
            )
            try:
                system.consensus.bootstrap_system_identity(
                    agent_id=TEST_AGENT_ID,
                    signer_id=TEST_AGENT_ID,
                    signer_key=TEST_SIGNER_KEY,
                )
            finally:
                system.close()
        yield socket_path
    finally:
        stop_server(process, name=f"{tenant} engine", log_path=log_path)


async def _store_typed_fact(
    socket_path: str, tenant: str, connector: str, graph: str, iri: str, cls: str
) -> None:
    """Create `graph`, compose the tenant's pack into it and type `iri` as `cls`."""

    context = _tenant_context(tenant, request_context())
    admin = await MedullaClient.connect(
        socket_path=socket_path, verified_context=context
    )
    try:
        await admin.tenants.create(graph)
    finally:
        await admin.close()
    client = await MedullaClient.connect(
        socket_path=socket_path, verified_context=context, graph_name=graph
    )
    try:
        await attach_pack(client, connector)
        await client.rdf.add_triples(
            turtle=(
                "@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .\n"
                f"<{iri}> rdf:type <{cls}> .\n"
            )
        )
    finally:
        await client.close()


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R107.4")
def test_other_tenant_data_never_blocks_a_withdrawal(tmp_path: Path) -> None:
    """Two tenants import the same connector into one store. Tenant B's fact
    typed with a class tenant A withdraws leaves A's release held as a break,
    not refused as in use; A's own fact typed with it refuses the release."""

    tag = uuid.uuid4().hex[:8]
    connector = f"contract-tenants-{tag}"
    base = f"https://example.org/{connector}"
    incident = f"{base}#Incident"
    entry = lambda classes: [  # noqa: E731
        ontology_entry(connector, "vocabulary", _ontology(base, classes))
    ]
    persist = tmp_path / "persist"
    persist.mkdir()

    async def other_tenant(socket_path: str) -> None:
        context = _tenant_context(OTHER_TENANT, request_context())
        admin = await MedullaClient.connect(
            socket_path=socket_path, verified_context=context
        )
        try:
            first = await import_entries(
                admin, connector, entry(["Ticket", "Incident"])
            )
            assert first["result"] == "imported", first
        finally:
            await admin.close()
        await _store_typed_fact(
            socket_path,
            OTHER_TENANT,
            connector,
            f"contract-other-{tag}",
            "https://example.org/data/other-case",
            incident,
        )

    async def importing_tenant(socket_path: str) -> None:
        context = _tenant_context(TEST_TENANT, request_context())
        admin = await MedullaClient.connect(
            socket_path=socket_path, verified_context=context
        )
        try:
            first = await import_entries(
                admin, connector, entry(["Ticket", "Incident"])
            )
            assert first["result"] == "imported", first
            head = _head(first["receipt"])
            status = await ConnectorPackClient(admin).status(
                tenant_id=TEST_TENANT, connector=connector
            )
            assert status.head is not None
            active = (status.head.binding_revision, str(status.head.pack_digest))

            # The other tenant's stored fact names the class; the withdrawal
            # is still only a held break.
            pending = await import_entries(
                admin, connector, entry(["Ticket"]), expected_head=head
            )
            assert violation_codes(pending) == {"CONTRACT_BREAK_PENDING"}, pending
            assert any(incident == v["uri"] for v in pending["violations"]), pending
        finally:
            await admin.close()

        await _store_typed_fact(
            socket_path,
            TEST_TENANT,
            connector,
            f"contract-own-{tag}",
            "https://example.org/data/own-case",
            incident,
        )
        admin = await MedullaClient.connect(
            socket_path=socket_path, verified_context=context
        )
        try:
            # The importing tenant's own fact refuses the same release.
            in_use = await import_entries(
                admin, connector, entry(["Ticket"]), expected_head=head
            )
            assert violation_codes(in_use) == {"CLASS_IN_USE"}, in_use
            assert [v["uri"] for v in in_use["violations"]] == [incident], in_use
            status = await ConnectorPackClient(admin).status(
                tenant_id=TEST_TENANT, connector=connector
            )
            assert status.head is not None
            assert (
                status.head.binding_revision,
                str(status.head.pack_digest),
            ) == active
        finally:
            await admin.close()

    with _engine(tmp_path, persist, OTHER_TENANT, bootstrap=True) as socket_path:
        asyncio.run(other_tenant(socket_path))
    with _engine(tmp_path, persist, TEST_TENANT, bootstrap=False) as socket_path:
        asyncio.run(importing_tenant(socket_path))
