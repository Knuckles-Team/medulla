"""A dashboard is read by its owner and by whom its grants name, on every way.

The dashboard, each revision and each lineage node are private rows of the owner. A
person a grant names reads them too, from the commit that gives the grant until the one
that takes it back. A group of the verified request is known to the dashboard operation
only, so its member opens the dashboard there and finds no row of it.
"""

from __future__ import annotations

import hashlib
import time
import uuid
from collections.abc import Iterator
from typing import Any

import pytest
from typed_packs.stewardship_support import decode

from identity.test_every_read_method_sight_served import CONTENT, OTHER
from identity.test_named_share_served import GRAPH, MEMBER, People
from medulla.client import EngineResponseError, SyncMedullaClient

try:
    from conftest import register_administrators, request_context
except ModuleNotFoundError:  # package-root import
    from tests.conftest import register_administrators, request_context

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R963")

SCOPES = [*MEMBER, "dashboard:*"]
GROUP = "group:sales"
REFUSED = "DASHBOARD_NOT_GRANTED"
LABELS = ("DashboardAsset", "DashboardRevision", "cat:LineageEdge")


class Board:
    """One dashboard over a private and an open source, and who asks for it.

    ``member`` belongs to the group by its verified request and ``former`` is the same
    person without the group.
    """

    def __init__(self, people: People) -> None:
        self.people = people
        self.id = f"board-{uuid.uuid4().hex}"
        self.secret = f"secret-{uuid.uuid4().hex}"
        self.source = people.row("owner", _visibility="private")
        self.open = people.row("owner")
        roles = {"member": [GROUP]}
        names = {
            **people.names,
            "member": people.names["c"],
            "former": people.names["c"],
        }
        self.clients = {
            who: people._connect(
                request_context(agent_id=name, scopes=SCOPES, roles=roles.get(who, []))
            )
            for who, name in names.items()
            if who != "c"
        }

    def ask(self, who: str, op: str, **fields: Any) -> dict[str, Any]:
        request = {"op": {"op": op, "id": self.id, **fields}}
        answer = self.clients[who]._send("DashboardAsset", request, GRAPH)
        return dict(decode(answer))

    def save(self, who: str, revision: int, *sources: str) -> dict[str, Any]:
        panels = [
            {"id": f"p{n}", "source": source, "query": f"SELECT '{self.secret}'"}
            for n, source in enumerate(sources or (self.source, self.open))
        ]
        body = {"panels": panels, "layout": {}, "parameters": {}}
        return self.ask(who, "save", body=body, revision=revision)

    def give(self, name: str, role: str = "view") -> None:
        self.ask("owner", "grant", grant={"principal_or_group": name, "role": role})

    def take(self, name: str) -> None:
        self.ask("owner", "revoke", principal_or_group=name)

    def rows(self, revisions: int = 1) -> list[str]:
        asset = f"dashboard:{self.id}"
        return [
            asset,
            *(f"dashboard_revision:{self.id}:{n + 1}" for n in range(revisions)),
            *(f"lineage_edge:{s}>{asset}" for s in (self.source, self.open)),
        ]

    def told(self, client: SyncMedullaClient, node: str, label: str) -> set[str]:
        """The read methods that tell ``client`` of ``node``."""
        found = set()
        for method, params in {**CONTENT, **OTHER}.items():
            asked = params(node, label)
            try:
                answer = str(client._send(method, asked, GRAPH))
            except EngineResponseError as refused:
                answer = str(refused).replace(node, "")
                assert "INTERNAL" not in answer, answer
            if self.secret in answer or (self.id in answer and not _echo(method)):
                found.add(method)
        listed = {
            "ids": client.nodes.ids(),
            "edges": [end for edge in client.edges.list() for end in edge[:2]],
        }
        return found | {way for way, ids in listed.items() if node in ids}

    def readers(self, revisions: int = 1) -> set[str]:
        """Who reads the rows; every row of the dashboard has the same readers."""
        by_row = [
            {who for who, c in self.clients.items() if c.nodes.properties(node)}
            for node in self.rows(revisions)
        ]
        assert all(readers == by_row[0] for readers in by_row), by_row
        return by_row[0]


def _echo(method: str) -> bool:
    """Whether the answer repeats the id it was asked for, told or not."""
    return method in {
        "HasNode",
        "ExplainProvenanceByIds",
        "ExplainBelief",
        "ExplainEvidence",
        "EpistemicStatus",
        "GetNodePropertiesBatch",
        "GetContextView",
        "UnionGetNodeProperties",
    }


@pytest.fixture
def board() -> Iterator[Board]:
    people = People()
    made = Board(people)
    try:
        made.save("owner", 0)
        yield made
    finally:
        for node in made.rows(5):
            people.system.nodes.remove(node)
        for client in made.clients.values():
            client.close()
        people.close()


def test_no_way_of_reading_tells_a_stranger_of_a_dashboard(board: Board) -> None:
    board.give(GROUP)
    for node, label in zip(board.rows(), (*LABELS, LABELS[2]), strict=True):
        assert "GetNodeProperties" in board.told(board.clients["owner"], node, label)
        for who in ("a", "b", "member", "former"):
            assert board.told(board.clients[who], node, label) == set(), (who, node)
    for who in ("a", "former"):
        with pytest.raises(EngineResponseError, match=REFUSED):
            board.ask(who, "get")


def test_a_grant_to_a_person_counts_for_every_row_until_it_is_taken_back(
    board: Board,
) -> None:
    board.save("owner", 1)
    assert board.readers(2) == {"owner"}
    names = board.people.names
    board.give(names["a"])
    assert board.readers(2) == {"owner", "a"}
    assert board.ask("a", "get")["revision"] == 2
    with pytest.raises(EngineResponseError, match=REFUSED):
        board.save("a", 2)
    board.give(names["b"], "edit")
    assert board.readers(2) == {"owner", "a", "b"}
    board.take(names["a"])
    assert board.readers(2) == {"owner", "b"}
    with pytest.raises(EngineResponseError, match=REFUSED):
        board.ask("a", "get")
    # A deleted dashboard is read by its owner only, a restored one as before.
    board.ask("owner", "delete")
    assert board.readers(2) == {"owner"}
    board.ask("owner", "restore")
    assert board.readers(2) == {"owner", "b"}
    board.ask(
        "owner", "share", grants=[{"principal_or_group": names["a"], "role": "view"}]
    )
    assert board.readers(2) == {"owner", "a"}


def test_what_an_editor_saves_belongs_to_the_owner(board: Board) -> None:
    names = board.people.names
    board.give(names["b"], "edit")
    saved = board.save("b", 1, board.open)
    assert (saved["revision"], saved["owner"]) == (2, names["owner"])
    asset = f"dashboard:{board.id}"
    revision = board.clients["owner"].nodes.properties(
        f"dashboard_revision:{board.id}:2"
    )
    assert revision["saved_by"] == names["b"]
    assert revision["_owner_id"] == names["owner"]
    # The editor names one source no more: its link went with its lineage node.
    owner = board.clients["owner"]
    assert owner.nodes.properties(f"lineage_edge:{board.source}>{asset}") is None
    assert [edge[0] for edge in owner.edges.list() if edge[1] == asset] == [board.open]
    # The grant is taken back, and with it what the editor wrote itself.
    board.take(names["b"])
    for node in (asset, f"dashboard_revision:{board.id}:2"):
        assert board.clients["b"].nodes.properties(node) is None
    with pytest.raises(EngineResponseError, match=REFUSED):
        board.save("b", 2)


def test_a_group_counts_in_the_operation_and_only_while_the_person_is_in_it(
    board: Board,
) -> None:
    board.give(GROUP, "edit")
    assert board.ask("member", "get")["body"]["panels"][0]["source"] == board.source
    assert board.save("member", 1, board.open)["revision"] == 2
    # The operation wrote for the member; the member itself may write none of the rows.
    asset = f"dashboard:{board.id}"
    for write in (
        lambda c: c.nodes.compare_and_set(asset, {}, {"name": "other"}),
        lambda c: c.nodes.remove(asset),
    ):
        try:
            write(board.clients["member"])
        except EngineResponseError as refused:
            assert board.secret not in str(refused)
    stored = board.clients["owner"].nodes.properties(asset)
    assert stored["name"] == board.id
    for op in ("delete", "restore"):
        with pytest.raises(EngineResponseError, match=REFUSED):
            board.ask("member", op)
    with pytest.raises(EngineResponseError, match=REFUSED):
        board.ask("former", "get")
    board.take(GROUP)
    with pytest.raises(EngineResponseError, match=REFUSED):
        board.ask("member", "get")


def test_an_opened_dashboard_shows_what_its_reader_may_read(board: Board) -> None:
    """The operation answers the panels; their data is read with the reader's rights."""
    board.give(GROUP)
    board.give(board.people.names["a"])
    for who in ("member", "a"):
        client = board.clients[who]
        panels = board.ask(who, "get")["body"]["panels"]
        shown = [client.nodes.properties(panel["source"]) for panel in panels]
        assert shown[0] is None and shown[1], who
        found = str(client.query.uql("MATCH (:Named)"))
        assert board.source not in found and board.open in found
    # The lineage of a dashboard one reads names no source one does not read.
    edges = [edge[:2] for edge in board.clients["a"].edges.list()]
    asset = f"dashboard:{board.id}"
    assert (board.open, asset) in map(tuple, edges)
    assert (board.source, asset) not in map(tuple, edges)


def test_the_reading_for_a_group_is_recorded_with_the_person(board: Board) -> None:
    """Of a person only a group admits; whom a grant names reads the row itself."""
    board.give(GROUP)
    board.give(board.people.names["a"])
    digest = hashlib.sha256(f"dashboard:{board.id}".encode()).hexdigest()

    def recorded() -> list[str]:
        page = board.people.system.admin.audit_list(
            chain="read", op="dashboard.read_for_group", limit=500
        )
        lines = [record["event_line"] for record in page["records"]]
        return [line for line in lines if digest in line]

    board.ask("a", "get")
    with pytest.raises(EngineResponseError, match=REFUSED):
        board.ask("former", "get")
    board.ask("member", "get")
    deadline = time.monotonic() + 10
    while not (lines := recorded()) and time.monotonic() < deadline:
        time.sleep(0.1)
    member = hashlib.sha256(board.people.names["c"].encode()).hexdigest()
    assert lines and all(f"principal=principal:sha256:{member}|" in x for x in lines)


def test_a_row_put_under_the_id_of_a_dashboard_gets_nothing_of_it(board: Board) -> None:
    """Whoever writes the id of the next revision first does not become its reader."""
    planted = f"dashboard_revision:{board.id}:2"
    board.people.clients["b"].nodes.add(planted, {"type": "DashboardRevision"})
    with pytest.raises(EngineResponseError):
        board.save("owner", 1)
    assert board.secret not in str(board.clients["b"].nodes.properties(planted))


def test_an_administrator_is_told_nothing_of_the_rows_and_gets_no_grant_by_it(
    board: Board,
) -> None:
    """The row rule knows no administrator: a private row is read by its owner,
    by whom its grants name and by ``System`` alone (MEDULLA-IDENTITY-R963,
    MEDULLA-IDENTITY-R944). An administrator governs the methods of the
    tenant, not its rows, so the rows stay hidden from it as from a stranger,
    the owner reads them still, and the operation asks for a grant whatever
    the caller governs."""
    name = f"usr:admin-{uuid.uuid4().hex}"
    register_administrators(name)
    client = board.people._connect(request_context(agent_id=name))
    try:
        asset = f"dashboard:{board.id}"
        # A hidden row answers like an absent one; the row is there for its owner.
        assert client.nodes.properties(asset) is None
        assert board.clients["owner"].nodes.properties(asset)
        with pytest.raises(EngineResponseError, match=REFUSED):
            request = {"op": {"op": "get", "id": board.id}}
            client._send("DashboardAsset", request, GRAPH)
    finally:
        client.close()
