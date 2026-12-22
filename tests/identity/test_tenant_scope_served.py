"""Served tenant scope of graph reads (MEDULLA-IDENTITY-R610).

R610.3: every served read entry point (`Uql`, `UnifiedQuery`, `Sql`) is narrowed to
the verified tenant's own graph, the shared graphs of its ancestors and the
commons, and nothing else.
R610.6: a three-level tenant chain is read by its leaf; the visibility order,
the one audit line per read and the refusal of an unscopable query hold on the
served path.

A deployed engine admits exactly one tenant: a request context naming any other
tenant is refused at the door with AUTH_TENANT_MISMATCH. So the connected reader
is always the deployment tenant, placed as the leaf of the chain, and the other
tenants are only owners of stored nodes. Reading the same store as each of
several tenants is proven at the read chokepoint, in
`crates/medulla-h-query-read-explain-handlers/src/query/planning.rs::tenant_scope_served_tests`.
"""

import os
import time
import uuid

import pytest

from medulla.client import EngineResponseError, SyncMedullaClient

from ._write_paths import CREATES, CREATES_ONLY, RefusedInAnswer, Target

try:
    from conftest import TEST_TENANT, register_commons_agents, request_context
except ModuleNotFoundError:  # package-root import
    from tests.conftest import TEST_TENANT, register_commons_agents, request_context

ROOT = "tenant-root"
MID = "tenant-mid"
LEAF = TEST_TENANT  # the one tenant the engine admits
OTHER = "tenant-other"

# The root shares its graph with descendants; the middle tenant keeps its graph private.
CHAIN_LINKS = {
    "link-mid": {
        "node_type": "TenantParent",
        "tenant": MID,
        "parent": ROOT,
        "shared": True,
    },
    "link-leaf": {"node_type": "TenantParent", "tenant": LEAF, "parent": MID},
}
# The placement key is the engine's one tenant property (`tenant`, the
# NODE_TENANT_PROPERTY every writer stamps and every reader filter compares);
# an unrecognised key like `_tenant` is not a placement and leaves the node
# unplaced, which the tenant leg of the read projection does not decide.
NOTES = {
    "note-root": {"node_type": "Note", "tenant": ROOT},
    "note-mid": {"node_type": "Note", "tenant": MID},
    "note-leaf": {"node_type": "Note", "tenant": LEAF},
    "note-other": {"node_type": "Note", "tenant": OTHER},
    "note-commons": {"node_type": "Note"},
}

# What the leaf reads: own graph, the sharing root's graph, the commons; the
# private middle graph and the foreign tenant's graph stay hidden.
VISIBLE_TO_LEAF = {"note-leaf", "note-root", "note-commons"}


def _connect(tenant: str) -> SyncMedullaClient:
    context = request_context(principal=f"usr:{tenant}")
    context["tenant"] = tenant
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=context,
    )


def _seed(clean_graph) -> None:
    for node_id, props in {**CHAIN_LINKS, **NOTES}.items():
        clean_graph.nodes.add(node_id, props)


def _uql_notes(client: SyncMedullaClient) -> set[str]:
    return {row["id"] for row in client.query.uql("MATCH (:Note)").get("rows", [])}


def _unified_notes(client: SyncMedullaClient) -> set[str]:
    rows = client.query.unified([{"Scan": {"label": "Note"}}])
    return {row["id"] for row in rows}


def _sql_notes(client: SyncMedullaClient) -> set[str]:
    rows = client.query.sql("SELECT id FROM nodes WHERE node_type = 'Note'")
    return {row["id"] for row in rows}


def _audit_lines(client: SyncMedullaClient) -> int:
    # A served read is audited on the tenant's read-audit chain, which
    # AuditVerify reports as `read_entries` (MEDULLA-IDENTITY-R023.5).
    return int(client.admin.audit_verify()["read_entries"])


def _audit_lines_after(client: SyncMedullaClient, expected: int) -> int:
    """The audit queue drains asynchronously; wait for the expected count."""
    deadline = time.monotonic() + 10
    count = _audit_lines(client)
    while count < expected and time.monotonic() < deadline:
        time.sleep(0.05)
        count = _audit_lines(client)
    return count


def _audit_lines_settled(client: SyncMedullaClient) -> int:
    """The count once earlier reads' queued audit entries have all landed."""
    deadline = time.monotonic() + 10
    count = _audit_lines(client)
    while time.monotonic() < deadline:
        time.sleep(0.3)
        again = _audit_lines(client)
        if again == count:
            break
        count = again
    return count


@pytest.mark.spec("MEDULLA-IDENTITY-R610.3")
# spec: MEDULLA-IDENTITY-R610.3
def test_scope_predicate_injected_on_served_read(clean_graph):
    """Each entry point returns only own, shared-ancestor and commons notes.

    A context naming a foreign tenant is refused at the door.
    """
    _seed(clean_graph)
    client = _connect(LEAF)
    try:
        assert _uql_notes(client) == VISIBLE_TO_LEAF
        assert _unified_notes(client) == VISIBLE_TO_LEAF
        assert _sql_notes(client) == VISIBLE_TO_LEAF
    finally:
        client.close()
    foreign = _connect(OTHER)
    try:
        with pytest.raises(EngineResponseError, match="AUTH_TENANT_MISMATCH"):
            _uql_notes(foreign)
    finally:
        foreign.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R610.6")
# spec: MEDULLA-IDENTITY-R610.6
def test_chain_visibility_and_unscopable_refusal(clean_graph):
    """A three-level chain reads in order, audits each read, refuses unscopable."""
    _seed(clean_graph)
    leaf = _connect(LEAF)
    try:
        # Visibility order: own graph, the sharing ancestor, then the commons;
        # the private middle graph and the foreign tenant never appear.
        assert _uql_notes(leaf) == VISIBLE_TO_LEAF

        # One audit line per read, written in two phases (R023.5): the
        # reservation at admission and the outcome after the read, two entries.
        before = _audit_lines_settled(leaf)
        _uql_notes(leaf)
        assert _audit_lines_after(leaf, before + 2) == before + 2
        _uql_notes(leaf)
        assert _audit_lines_after(leaf, before + 4) == before + 4

        # A plan binding no node variable is refused, runs nothing, is not audited.
        settled = _audit_lines_settled(leaf)
        with pytest.raises((EngineResponseError, RuntimeError)) as refused:
            leaf.query.unified([])
        assert "QUERY_UNSCOPABLE" in str(refused.value)
        time.sleep(0.3)
        assert _audit_lines(leaf) == settled
        # The graph is unchanged: the same read returns the same visible set.
        assert _uql_notes(leaf) == VISIBLE_TO_LEAF
    finally:
        leaf.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R760.4")
@pytest.mark.parametrize("way", sorted({**CREATES, **CREATES_ONLY}))
def test_a_member_links_no_tenants(way: str) -> None:
    """A link shares the rows of another tenant, so a member can not write one."""
    word = f"w{uuid.uuid4().hex}"
    member, note, link = f"usr:m-{word}", f"note-{word}", f"link-{word}"
    foreign = f"tenant-{word}"
    register_commons_agents(member)
    system = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    client = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(agent_id=member),
    )
    try:
        system.nodes.add(
            note,
            {
                "type": "Note",
                "word": word,
                "tenant": foreign,
                "_owner_id": "usr:elsewhere",
                "_shared_scope": "org",
            },
        )
        tree = (("tenant", LEAF), ("parent", foreign), ("shared", True))
        target = Target("__commons__", link, word, "TenantParent", more=tree)
        try:
            {**CREATES, **CREATES_ONLY}[way](client, target)
        except (EngineResponseError, RefusedInAnswer):
            pass  # The rows below decide, not the text of an answer.
        assert word not in str(client.nodes.properties(note))
        assert not client.query.cypher_read(
            f"MATCH (n) WHERE n.id = '{note}' RETURN n.id AS id"
        )
    finally:
        for node in (note, link):
            system.nodes.remove(node)
        client.close()
        system.close()
