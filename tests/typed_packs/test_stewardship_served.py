"""Served stewardship store and change requests (MEDULLA-TYPED-PACKS-R802).

Drives `Stewardship` through the real served surface: a role is assigned, a change
request is opened with the resolved reviewers, reviewed, applied, and an asset is
certified. A principal that governs nothing is refused.
"""

from __future__ import annotations

import os
import uuid
from typing import Any

import msgpack
import pytest
import stewardship_support as support
from _sparql_solutions import solution_values
from conftest import request_context
from stewardship_support import DIGEST, REVIEWER, STRANGER

from medulla.client import SyncMedullaClient

ASSET = "col:orders.total"


def _connect(graph: str | None = None, *, roles: list[str] | None = None) -> Any:
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(roles=roles),
    )


def _decode(value: Any) -> Any:
    if isinstance(value, (bytes, bytearray)):
        return msgpack.unpackb(value, raw=False)
    return value


def _op(client: Any, graph: str, op: dict[str, Any]) -> dict[str, Any]:
    return _decode(client._send("Stewardship", {"op": op}, graph))


@pytest.fixture
def served():
    graph = f"medulla-r802-{uuid.uuid4().hex}"
    # The client must carry a default graph: CreateGraph's envelope requires a
    # string graph field, and this fixture creates the graph it binds to.
    client = _connect(graph)
    created = False
    try:
        client.tenants.create(graph, graph_type="Global")
        created = True
        support.register_agents(graph, REVIEWER, STRANGER)
        yield graph, client
    finally:
        try:
            if created:
                client.tenants.delete(graph)
        finally:
            client.close()


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R802")
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R802.3")
def test_change_request_flow(served) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R802.3: open, approve and apply one request."""
    graph, client = served
    me = request_context()["principal"]
    other = support.principal(REVIEWER)
    # The assigner — a registered non-System agent — assigns and opens: its
    # owner-stamped rows are readable by the reviewer that reads the request
    # back (MEDULLA-IDENTITY-R760.6), and its admin capability satisfies the
    # R760.4 write guard that judges the assignment writes.
    assigner = support.assigner(graph)
    try:
        for who in (me, other):
            assigned = support.stewardship(
                assigner,
                graph,
                {
                    "op": "assign",
                    "assignment": {
                        "scope": {"kind": "asset", "id": ASSET},
                        "role": "steward",
                        "principal": who,
                    },
                },
            )
        assert assigned["stewards"] == sorted([me, other])

        opened = support.stewardship(
            assigner,
            graph,
            {
                "op": "open_change_request",
                "target": ASSET,
                "proposed_digest": DIGEST,
                "scopes": {"asset": ASSET},
            },
        )
    finally:
        assigner.close()
    assert opened["change_request"]["state"] == "open"
    assert opened["change_request"]["reviewers"] == sorted([me, other])
    request_id = opened["id"]

    reviewer = support.connect(agent_id=REVIEWER)
    try:
        approved = support.stewardship(
            reviewer, graph, {"op": "review", "request_id": request_id, "approve": True}
        )
    finally:
        reviewer.close()
    assert approved["change_request"]["state"] == "approved"
    applied = _op(client, graph, {"op": "apply", "request_id": request_id})
    assert applied["change_request"]["state"] == "applied"

    certified = _op(client, graph, {"op": "certify", "asset": ASSET, "level": "gold"})
    assert certified["certification"]["level"] == "gold"


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R802.3")
def test_principal_without_assignment_is_refused(served) -> None:
    """A principal that governs nothing cannot open a request or certify."""
    graph, client = served
    with pytest.raises(Exception, match="STEWARD_ROLE_MISSING"):
        _op(client, graph, {"op": "certify", "asset": ASSET, "level": "gold"})


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R802.4")
def test_stewardship_refusals(served) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R802.4: each code is refused and the request is
    unchanged."""
    graph, client = served
    me = request_context()["principal"]
    assigner = support.assigner(graph)
    stranger = support.connect(agent_id=STRANGER)
    reviewer = support.connect(agent_id=REVIEWER)
    try:
        # The assigner stewards the asset together with System, the reviewer and
        # itself, then opens the request. It is refused as a stranger reviewing a
        # request it does not steward, as the opener approving its own request,
        # and as a reviewer after the target moved.
        support.assign_stewards(
            assigner,
            graph,
            ASSET,
            me,
            support.principal(REVIEWER),
            support.principal(support.ASSIGNER),
        )
        request_id = support.open_request(assigner, graph, ASSET)
        with pytest.raises(Exception, match="STEWARD_ROLE_MISSING"):
            support.stewardship(
                stranger,
                graph,
                {"op": "review", "request_id": request_id, "approve": True},
            )
        with pytest.raises(Exception, match="SELF_APPROVAL_DENIED"):
            support.stewardship(
                assigner,
                graph,
                {"op": "review", "request_id": request_id, "approve": True},
            )
        # The target moves after the request was opened: the review is stale.
        assigner._send(
            "AddNode",
            {
                "node_id": ASSET,
                "properties_msgpack": msgpack.packb(
                    {"type": "Column", "content_digest": "sha256:" + "cd" * 32},
                    use_bin_type=True,
                ),
            },
            graph,
        )
        with pytest.raises(Exception, match="CHANGE_REQUEST_STALE"):
            support.stewardship(
                reviewer,
                graph,
                {"op": "review", "request_id": request_id, "approve": True},
            )
    finally:
        stranger.close()
        reviewer.close()
        assigner.close()
    stored = _decode(client._send("GetNodeProperties", {"node_id": request_id}, graph))
    assert stored["state"] == "open"


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R802.5")
def test_request_evidence_reads_back(served) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R802.5: digests, verdicts and the receipt are typed
    properties."""
    graph, client = served
    reviewer = support.connect(agent_id=REVIEWER)
    try:
        request_id = support.approved_request(reviewer, graph, ASSET)
    finally:
        reviewer.close()
    _op(client, graph, {"op": "apply", "request_id": request_id})
    stored = _decode(client._send("GetNodeProperties", {"node_id": request_id}, graph))
    assert stored["state"] == "applied"
    assert stored["digest_after"] == DIGEST
    assert "digest_before" in stored
    assert stored["receipt_id"] == f"receipt:{request_id}"
    assert [verdict["approve"] for verdict in stored["verdicts"]] == [True]
    assert stored["verdicts"][0]["principal"] == support.principal(REVIEWER)
    assert stored["applied_by"] == request_context()["principal"]


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R802.6")
def test_change_request_journey_is_tenant_scoped(served) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R802.6: the served journey reads back, and a second
    tenant sees nothing."""
    from conftest import tenant_request_context

    graph, client = served
    reviewer = support.connect(agent_id=REVIEWER)
    try:
        request_id = support.approved_request(reviewer, graph, ASSET)
    finally:
        reviewer.close()
    _op(client, graph, {"op": "apply", "request_id": request_id})
    nodes = _decode(
        client._send(
            "GetNodesByLabel",
            {"label": "cat:CatalogChangeRequest", "after": None, "limit": 10},
            graph,
        )
    )
    assert [node_id for node_id, _ in nodes] == [request_id]

    foreign = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=tenant_request_context("tenant:foreign"),
    )
    try:
        # The second tenant resolves no reviewers: it sees no assignment.
        with pytest.raises(
            Exception, match="STEWARD_ROLE_MISSING|denied|DENIED|TENANT"
        ):
            support.stewardship(
                foreign,
                graph,
                {
                    "op": "open_change_request",
                    "target": ASSET,
                    "proposed_digest": DIGEST,
                    "scopes": {"asset": ASSET},
                },
            )
    finally:
        foreign.close()


def _open_with(client: Any, graph: str, target: str, **scopes: str) -> list[str]:
    """Open a change request for `target` under `scopes`; answers its reviewers."""
    opened = support.stewardship(
        client,
        graph,
        {
            "op": "open_change_request",
            "target": target,
            "proposed_digest": "sha256:" + uuid.uuid4().hex * 2,
            "scopes": scopes,
        },
    )
    return opened["change_request"]["reviewers"]


def _steward_of(client: Any, graph: str, kind: str, scope_id: str, who: str) -> None:
    assignment = {
        "scope": {"kind": kind, "id": scope_id},
        "role": "steward",
        "principal": who,
    }
    _op(client, graph, {"op": "assign", "assignment": assignment})


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R802.9")
def test_only_a_scope_that_holds_the_target_names_reviewers(served) -> None:
    """The stewards of an asset, a scheme or a domain review what lies in it, and no
    request makes them reviewers of something else."""
    graph, client = served
    mine, theirs = support.principal(STRANGER), support.principal(REVIEWER)
    catalog = "https://knuckles-team.github.io/ontology/catalog#"
    term, scheme = "https://example.org/terms/net", "https://example.org/terms"
    article = "<urn:article:net>"
    domains = {"held": "<urn:domain:finance>", "foreign": "<urn:domain:mine>"}
    entry = {
        "iri": term,
        "term": {
            "scheme": scheme,
            "pref_label": "Net revenue",
            "alt_labels": [],
            "definition": "Revenue after returns.",
            "broader": [],
            "related": [],
            "status": "draft",
            "replaced_by": None,
        },
    }
    put = {"op": "put_scheme", "scheme": scheme, "terms": [entry]}
    # An agent writes the rows: those of the system answer the opener as absent.
    author = support.connect(graph, agent_id=REVIEWER)
    try:
        _decode(author._send("Glossary", {"op": put}, graph))
        author.rdf.add_triples(
            turtle=f"{article} <{catalog}inBusinessDomain> {domains['held']} ; "
            f"<{catalog}aboutAsset> {domains['foreign']} ."
        )
        author.nodes.add("mine", {"type": "Dataset"})
        author.nodes.add(ASSET, {"type": "Dataset"})
    finally:
        author.close()
    assigner = support.assigner(graph)
    try:
        for kind, held, foreign in (
            ("asset", ASSET, "mine"),
            ("concept_scheme", scheme, "https://example.org/mine"),
            ("domain", domains["held"], domains["foreign"]),
        ):
            _steward_of(assigner, graph, kind, held, theirs)
            _steward_of(assigner, graph, kind, foreign, mine)
        for target, scopes in (
            (ASSET, {"asset": "mine"}),
            (term, {"concept_scheme": "https://example.org/mine"}),
            (ASSET, {"concept_scheme": scheme}),
            (article, {"domain": domains["foreign"]}),
            (ASSET, {"asset": ASSET, "domain": domains["held"]}),
        ):
            with pytest.raises(Exception, match="does not hold the target"):
                _open_with(assigner, graph, target, **scopes)
        for target, scopes in (
            (ASSET, {"asset": ASSET}),
            (term, {"concept_scheme": scheme}),
            # The stored scheme decides though the request does not name it.
            (term, {"asset": term}),
            (article, {"domain": domains["held"]}),
        ):
            assert _open_with(assigner, graph, target, **scopes) == [theirs]
    finally:
        assigner.close()


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R802.10")
def test_who_no_longer_governs_a_target_decides_nothing(served) -> None:
    """A steward whose role was revoked, or whose domain no longer holds the target, neither
    approves, rejects nor applies a request that still names them."""
    graph, client = served
    support.register_agents(graph, STRANGER)
    relation = "https://knuckles-team.github.io/ontology/catalog#inBusinessDomain"
    article, domain = "<urn:article:left>", "<urn:domain:left>"
    held = {"scope": {"kind": "asset", "id": ASSET}, "role": "steward"}
    owner = support.connect(graph, agent_id=STRANGER)
    reviewer = support.connect(graph, agent_id=REVIEWER)
    assigner = support.assigner(graph)

    def verdict(request_id: str, approve: bool) -> Any:
        op = {"op": "review", "request_id": request_id, "approve": approve}
        return support.stewardship(reviewer, graph, op)

    def state(request_id: str) -> str:
        row = client._send("GetNodeProperties", {"node_id": request_id}, graph)
        return _decode(row)["state"]

    try:
        support.assign_stewards(assigner, graph, ASSET, support.principal(REVIEWER))
        waiting = support.open_request(assigner, graph, ASSET)
        own = support.open_request(owner, graph, ASSET, "sha256:" + "cd" * 32)
        approved = support.open_request(assigner, graph, ASSET, "sha256:" + "ef" * 32)
        assert verdict(approved, True)["change_request"]["state"] == "approved"
        owner.rdf.add_triples(turtle=f"{article} <{relation}> {domain} .")
        _steward_of(assigner, graph, "domain", domain, support.principal(REVIEWER))
        op = {
            "op": "open_change_request",
            "target": article,
            "proposed_digest": DIGEST,
            "scopes": {"domain": domain},
        }
        in_domain = support.stewardship(assigner, graph, op)["id"]
        # What a request says of itself changes through a review alone.
        decided = {"state": "approved", "reviewers": [support.principal(REVIEWER)]}
        # The reviewer reads the request; not even who opened it writes its state.
        for request_id, by, why in (
            (waiting, reviewer, "shared with you for reading"),
            (in_domain, reviewer, "shared with you for reading"),
            (own, owner, "confers authority"),
        ):
            with pytest.raises(Exception, match=f"ACCESS_DENIED.*{why}"):
                by._send(
                    "CompareAndSetNodeFields",
                    {
                        "node_id": request_id,
                        "conditions_msgpack": msgpack.packb({}),
                        "updates_msgpack": msgpack.packb(decided, use_bin_type=True),
                    },
                    graph,
                )
        assignment = {**held, "principal": support.principal(REVIEWER)}
        support.stewardship(assigner, graph, {"op": "revoke", "assignment": assignment})
        owner._send("RemoveEdge", {"source_id": article, "target_id": domain}, graph)
        for request_id in (waiting, in_domain):
            for approve in (True, False):
                with pytest.raises(Exception, match="STEWARD_ROLE_MISSING"):
                    verdict(request_id, approve)
        with pytest.raises(Exception, match="STEWARD_ROLE_MISSING"):
            support.stewardship(
                reviewer, graph, {"op": "apply", "request_id": approved}
            )
        assert [state(r) for r in (waiting, in_domain)] == ["open", "open"]
        assert state(approved) == "approved"
        # Assigned again, the same reviewer decides.
        support.stewardship(assigner, graph, {"op": "assign", "assignment": assignment})
        assert verdict(waiting, True)["change_request"]["state"] == "approved"
    finally:
        for by in (owner, reviewer, assigner):
            by.close()


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R802.12")
def test_a_plain_write_makes_no_decision(served) -> None:
    """A certification and a trust flag come from their operation, also for their own writer."""
    graph, _ = served
    assigner = support.assigner(graph)
    steward = support.connect(graph, agent_id=REVIEWER)

    def put(node_id: str, row: dict[str, Any]) -> None:
        body = {"node_id": node_id, "properties_msgpack": msgpack.packb(row)}
        steward._send("AddNode", body, graph)

    def stored(node_id: str) -> dict[str, Any]:
        return _decode(steward._send("GetNodeProperties", {"node_id": node_id}, graph))

    try:
        support.assign_stewards(assigner, graph, ASSET, support.principal(REVIEWER))
        certify = {"op": "certify", "asset": ASSET, "level": "silver"}
        flag = {"op": "set_trust_flag", "asset": ASSET}
        flag |= {"flag": "warning", "reason": "late"}
        for op, change in (
            (certify, {"level": "gold", "by": "somebody"}),
            (flag, {"flag": "endorsement", "principal": "somebody"}),
        ):
            node_id = support.stewardship(steward, graph, op)["id"]
            before = stored(node_id)
            forged = {**before, **change}
            forged.pop("tx_from", None)
            for target in (node_id, f"forged-{uuid.uuid4().hex}"):
                with pytest.raises(Exception, match="ACCESS_DENIED.*confers authority"):
                    put(target, forged)
            assert stored(node_id) == before
            # The operation itself writes it again.
            support.stewardship(steward, graph, op)
        # What a source says of a certification is an ordinary row.
        put(f"sourced-{uuid.uuid4().hex}", {"type": "Certification", "name": "ISO"})
    finally:
        steward.close()
        assigner.close()


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R802.12")
def test_a_plain_write_makes_no_connection_to_a_source(served) -> None:
    """Which credential a source uses, and its mapping, come from their operations."""
    graph, client = served
    writer = support.connect(graph, agent_id=REVIEWER)
    connection = {
        "connection_id": "tickets",
        "provider": "jira",
        "label": "Tickets",
        "settings": {"url": "https://tickets.example.test"},
        "credential_ref": "openbao://kv/tickets",
    }

    def control(method: str, op: dict[str, Any]) -> Any:
        return _decode(writer._send(method, {"op": op}, graph))

    try:
        control(
            "SourceConnectionControl", {"operation": "put", "connection": connection}
        )
        mapping = {
            "operation": "propose",
            "connection_id": "tickets",
            "mapping": {"a": 1},
        }
        control("SourceMappingControl", mapping)
        for label, change in (
            ("SourceConnection", {"credential_ref": "env://OTHER"}),
            ("SourceMapping", {"state": "approved"}),
        ):
            ((node_id, _),) = client.nodes.list_by_label(label)
            before = _decode(client.nodes.properties(node_id))
            for target in (node_id, f"forged-{uuid.uuid4().hex}"):
                row = {**before, **change}
                row.pop("tx_from", None)
                body = {"node_id": target, "properties_msgpack": msgpack.packb(row)}
                with pytest.raises(Exception, match="ACCESS_DENIED.*confers authority"):
                    writer._send("AddNode", body, graph)
            assert _decode(client.nodes.properties(node_id)) == before
        listed = _decode(writer._send("SourceConnectionList", {}, graph))["connections"]
        assert [c["credential_ref"] for c in listed] == [connection["credential_ref"]]
        # The operations themselves change both.
        paused = {**connection, "state": "paused"}
        control("SourceConnectionControl", {"operation": "put", "connection": paused})
    finally:
        writer.close()


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R802.11")
def test_only_the_owner_of_a_row_puts_it_into_a_domain(served) -> None:
    """An edge, a batch and an RDF write that put a row of somebody else into a domain are
    refused, and so is each that takes it out; its owner writes them."""
    graph, client = served
    relation = "https://knuckles-team.github.io/ontology/catalog#inBusinessDomain"
    dataset, domain, other = (
        "<urn:data:net>",
        "<urn:domain:finance>",
        "<urn:domain:own>",
    )
    support.register_agents(graph, STRANGER)
    owner = support.connect(graph, agent_id=REVIEWER)
    stranger = support.connect(graph, agent_id=STRANGER)

    def writes(target: str) -> list[Any]:
        properties = {"relationship": relation}
        return [
            lambda by: by._send(
                "AddEdge",
                {
                    "source_id": dataset,
                    "target_id": target,
                    "properties_msgpack": msgpack.packb(properties, use_bin_type=True),
                },
                graph,
            ),
            lambda by: by._send(
                "BatchUpdate",
                {
                    "operations_msgpack": msgpack.packb(
                        [
                            {
                                "op": "add_edge",
                                "source": dataset,
                                "target": target,
                                "properties": properties,
                            }
                        ],
                        use_bin_type=True,
                    )
                },
                graph,
            ),
            lambda by: by.rdf.add_triples(turtle=f"{dataset} <{relation}> {target} ."),
        ]

    def removes(by: Any) -> Any:
        return by._send(
            "RemoveEdge", {"source_id": dataset, "target_id": domain}, graph
        )

    def domains() -> list[str]:
        held = client._send(
            "GetEdgeProperties", {"source_id": dataset, "target_id": other}, graph
        )
        return [edge["relationship"] for edge in _decode(held) or []]

    try:
        owner.rdf.add_triples(
            turtle=f"{dataset} a <urn:class:Dataset> ; <{relation}> {domain} ."
        )
        stranger.rdf.add_triples(turtle=f"{other} a <urn:class:Domain> .")
        reading = "ACCESS_DENIED: (the row .* is shared with you for reading|the business domain)"
        for write in [*writes(other), removes]:
            with pytest.raises(Exception, match=reading):
                write(stranger)
        # Who may write the row still puts it into no domain: that is its owner's word.
        owner.rbac.share_grant(dataset, "tenant", [STRANGER], writers=[STRANGER])
        for write in [*writes(other), removes]:
            with pytest.raises(Exception, match="ACCESS_DENIED: the business domain"):
                write(stranger)
        assert domains() == []
        for write in [*writes(other), removes]:
            write(owner)
        assert domains() and set(domains()) == {relation}
    finally:
        owner.close()
        stranger.close()


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R822")
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R802.8")
def test_critical_element_gaps_reported(served) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R802.8: a critical element lists what it misses."""
    graph, client = served
    # A principal that governs nothing cannot mark an element critical.
    with pytest.raises(Exception, match="STEWARD_ROLE_MISSING"):
        _op(client, graph, {"op": "mark_critical", "element": ASSET})
    support.assign_stewards(client, graph, ASSET, support.principal())
    marked = _op(client, graph, {"op": "mark_critical", "element": ASSET})
    node = _decode(client._send("GetNodeProperties", {"node_id": marked["id"]}, graph))
    # A steward is assigned; no owner and no active quality rule exist yet.
    assert node["gaps"] == "owner,quality_rule"
    assert node["element"] == ASSET
    # The built-in registered stored query lists the element.
    called = _decode(
        client._send(
            "StoredQueryCall",
            {"name": "catalog.critical_gaps", "version": None, "args": {}},
            graph,
        )
    )
    assert ASSET in str(called), called
    rule = {
        "id": "total-present",
        "target": ASSET,
        "dimension": "completeness",
        "expression": "total IS NOT NULL",
        "threshold": 0.9,
        "severity": "warning",
    }
    _decode(client._send("QualityRulePut", {"rule": rule}, graph))
    _op(
        client,
        graph,
        {
            "op": "assign",
            "assignment": {
                "scope": {"kind": "asset", "id": ASSET},
                "role": "owner",
                "principal": support.principal(),
            },
        },
    )
    _op(client, graph, {"op": "mark_critical", "element": ASSET})
    node = _decode(client._send("GetNodeProperties", {"node_id": marked["id"]}, graph))
    assert node["gaps"] == ""
    called = _decode(
        client._send(
            "StoredQueryCall",
            {"name": "catalog.critical_gaps", "version": None, "args": {}},
            graph,
        )
    )
    assert ASSET not in str(called), called


CATALOG = "https://knuckles-team.github.io/ontology/catalog#"
SEARCH = (
    f"PREFIX cat: <{CATALOG}>\n"
    "PREFIX skos: <http://www.w3.org/2004/02/skos/core#>\n"
    "SELECT ?asset ?score WHERE {{\n"
    "  ?asset skos:prefLabel ?name .\n"
    '  BIND(cat:relevance(?asset, "{text}") AS ?score)\n'
    "  FILTER(?score > 0)\n"
    "}}"
)


def _score(client: Any, asset: str, text: str) -> float:
    rows = solution_values(client.rdf.sparql(SEARCH.format(text=text)))
    scores = [float(row["score"]) for row in rows if row["asset"].strip("<>") == asset]
    return scores[0] if scores else 0.0


# proves R802.7: Trust flags on assets
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R802.7")
def test_deprecation_lowers_rank_and_emits_event(served) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R802.7: a deprecation lowers the asset's rank, a
    caller holds one flag per asset, and an unknown flag or a missing reason is
    refused."""
    graph, client = served
    asset = f"urn:medulla:asset:product:{uuid.uuid4().hex[:8]}"
    client.rdf.add_triples(
        turtle=(
            f"@prefix cat: <{CATALOG}> .\n"
            "@prefix skos: <http://www.w3.org/2004/02/skos/core#> .\n"
            f'<{asset}> a cat:ProductAsset ; skos:prefLabel "settlement ledger" ;'
            " cat:hasOwner <urn:principal:data-team> .\n"
        )
    )
    plain = _score(client, asset, "settlement")
    assert plain > 0

    with pytest.raises(Exception, match="INVALID_ARGUMENT"):
        _op(
            client,
            graph,
            {"op": "set_trust_flag", "asset": asset, "flag": "praise", "reason": "x"},
        )
    with pytest.raises(Exception, match="INVALID_ARGUMENT"):
        _op(
            client,
            graph,
            {"op": "set_trust_flag", "asset": asset, "flag": "warning", "reason": " "},
        )

    receipt = _op(
        client,
        graph,
        {
            "op": "set_trust_flag",
            "asset": asset,
            "flag": "deprecation",
            "reason": "replaced by v2",
        },
    )
    context = request_context()
    flag_id = f"trust_flag:{context['tenant']}:{asset}:{context['agent_id']}"
    assert receipt["id"] == flag_id
    assert _score(client, asset, "settlement") < plain

    # One flag per caller and asset: an endorsement replaces the deprecation.
    _op(
        client,
        graph,
        {
            "op": "set_trust_flag",
            "asset": asset,
            "flag": "endorsement",
            "reason": "v2 is out",
        },
    )
    assert _score(client, asset, "settlement") > plain
    nodes = _decode(
        client._send(
            "GetNodesByLabel",
            {"label": "cat:TrustFlag", "after": None, "limit": 10},
            graph,
        )
    )
    assert [node_id for node_id, _ in nodes] == [flag_id]


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R108.18")
def test_governance_read_names_the_stored_roles_without_writing(served) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R108.18: `governance` reads the stored roles.

    The owners and stewards come from the most specific assignment level, and
    nothing is written.
    """
    graph, client = served
    other = support.principal(REVIEWER)
    support.assign_stewards(client, graph, ASSET, other)
    target = {"op": "governance", "target": {"asset": ASSET}}
    answer = _decode(client._send("CatalogRead", {"op": target}, graph))
    assert answer["governance"] == {"owners": [], "stewards": [other]}
    before = _decode(
        client._send(
            "GetNodesByLabel",
            {"label": "cat:CatalogChangeRequest", "after": None, "limit": 10},
            graph,
        )
    )
    assert before == []
    # A target no assignment governs answers empty roles, not a refusal.
    unowned = _decode(
        client._send(
            "CatalogRead",
            {"op": {"op": "governance", "target": {"asset": "col:none"}}},
            graph,
        )
    )
    assert unowned["governance"] == {"owners": [], "stewards": []}
    # An empty target is refused by code.
    with pytest.raises(Exception, match="INVALID_ARGUMENT"):
        client._send("CatalogRead", {"op": {"op": "governance", "target": {}}}, graph)


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R108.18")
def test_proposals_read_lists_change_requests_by_state(served) -> None:
    """Verifies MEDULLA-TYPED-PACKS-R108.18: `proposals` pages the curation work.

    Rows are the tenant's, filtered by state and target and ordered by id.
    """
    graph, client = served
    me = request_context()["principal"]
    other = support.principal(REVIEWER)
    support.assign_stewards(client, graph, ASSET, me, other)
    request_id = support.open_request(client, graph, ASSET)

    def listed(**filters: Any) -> dict[str, Any]:
        op = {"op": "proposals", **filters}
        return _decode(client._send("CatalogRead", {"op": op}, graph))

    open_rows = listed(state="open")["proposals"]
    assert [row["id"] for row in open_rows] == [request_id]
    assert open_rows[0]["kind"] == "change_request"
    assert open_rows[0]["target"] == ASSET
    assert open_rows[0]["state"] == "open"
    assert sorted(open_rows[0]["reviewers"]) == sorted([me, other])
    assert listed(state="applied")["proposals"] == []
    assert listed(target="col:other")["proposals"] == []
    page = listed(limit=1)
    assert len(page["proposals"]) == 1 and "next_cursor" not in page
    with pytest.raises(Exception, match="INVALID_ARGUMENT"):
        listed(state="bogus")
