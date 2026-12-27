"""A share made on purpose is for reading, unless the owner lets a grantee write.

The right stands in the row beside the names and is read by the one write judgement,
for every write alike.
"""

from __future__ import annotations

import uuid
from collections.abc import Callable, Iterator

import pytest

from medulla.client import EngineResponseError, SyncMedullaClient

from .test_named_share_served import TEST_AGENT_ID, TEST_SIGNER_KEY, TEXT, People

RIGHTS = "MEDULLA-IDENTITY-R760.35"
OPEN = "MEDULLA-IDENTITY-R760.45"
EVERYBODY = {"_grant_rights": {"*": "write"}}
#: The new text still holds the old one, by which the readers of the row are found.
OTHER = f"{TEXT} other"
READING = "is shared with you for reading"
VECTOR = [1.0, 0.0, 0.0, 0.0]

Write = Callable[[SyncMedullaClient, str, str], object]
WRITES: dict[str, Write] = {
    "add": lambda c, node, _: c.nodes.add(node, {"type": "Named", "text": OTHER}),
    "compare_and_set": lambda c, node, _: c.nodes.compare_and_set(
        node, {}, {"text": OTHER}
    ),
    "remove": lambda c, node, _: c.nodes.remove(node),
    "embedding": lambda c, node, _: c.graph.add_embedding(node, VECTOR),
    "edge from it": lambda c, node, own: c.edges.add(node, own, {"rel": "x"}),
    "batch": lambda c, node, own: c.lifecycle.batch_update(
        [
            {"op": "upsert_node", "id": own, "properties": {"type": "Named"}},
            {"op": "upsert_node", "id": node, "properties": {"text": OTHER}},
        ]
    ),
}


@pytest.fixture
def people() -> Iterator[People]:
    present = People()
    try:
        yield present
    finally:
        present.close()


def let_write(people: People, node: str, readers: str, writers: str) -> str:
    names = people.names
    return people.clients["owner"].rbac.share_grant(
        node,
        "tenant",
        [names[w] for w in readers],
        writers=[names.get(w, w) for w in writers],
    )


@pytest.mark.spec(RIGHTS)
@pytest.mark.parametrize("name", WRITES)
def test_a_reader_of_a_share_changes_nothing_and_is_told_why(
    people: People, name: str
) -> None:
    node, own = people.row(), people.row("a", _visibility="private")
    people.share(node, "a")
    before = people.system.nodes.properties(node)
    with pytest.raises(EngineResponseError, match=READING):
        WRITES[name](people.clients["a"], node, own)
    assert people.system.nodes.properties(node) == before
    assert people.system.nodes.neighbors(node) == []
    assert people.readers(node) == {"owner", "a"}


@pytest.mark.spec(OPEN)
@pytest.mark.parametrize("name", WRITES)
def test_an_open_row_is_changed_by_others_only_when_its_owner_says_so(
    people: People, name: str
) -> None:
    closed, opened = people.row(), people.row(**EVERYBODY)
    later, own = people.row(), people.row("a", _visibility="private")
    before = people.system.nodes.properties(closed)
    a = people.clients["a"]
    for node in (closed, later):
        assert people.readers(node) == set(people.names)
        with pytest.raises(EngineResponseError, match=READING):
            WRITES[name](a, node, own)
    assert people.system.nodes.properties(closed) == before
    assert people.system.nodes.neighbors(closed) == []
    let_write(people, later, "", "*")
    for node in (opened, later):
        if name == "remove":
            with pytest.raises(EngineResponseError, match=READING):
                WRITES[name](a, node, own)
        else:
            WRITES[name](a, node, own)
        assert people.readers(node) == set(people.names)


@pytest.mark.spec(OPEN)
def test_the_right_of_everybody_is_given_by_the_owner_alone(people: People) -> None:
    node = people.row(_shared_scope="org")
    a, owner = people.clients["a"], people.clients["owner"]
    with pytest.raises(EngineResponseError):
        a.nodes.compare_and_set(node, {}, EVERYBODY)
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        a.rbac.share_grant(node, "tenant", writers=["*"])
    assert people.changers(node) == {"owner"}
    owner.rbac.share_grant(node, "tenant", writers=["*"])
    assert people.changers(node) == set(people.names)
    owner.rbac.share_grant(node, "tenant")
    assert people.changers(node) == {"owner"}
    owner.rbac.share_grant(node, "tenant", writers=["*"])
    people.share(node, "a")
    assert people.changers(node) == {"owner"}


@pytest.mark.spec(OPEN)
def test_the_process_of_the_installation_keeps_every_row(people: People) -> None:
    for access in ({"_shared_scope": "private"}, {}):
        node = people.row(**access)
        people.system.nodes.compare_and_set(node, {}, {"last_run": 7})
        assert people.system.nodes.properties(node)["last_run"] == 7
        assert people.changers(node) == {"owner"}


@pytest.mark.spec(OPEN)
def test_everybody_is_no_name_among_names(people: People) -> None:
    node, owner = people.row(), people.clients["owner"]
    name = people.names["a"]
    for grantees, writers in (([name], ["*"]), (["*"], []), ([], [name])):
        # The codec of the client refuses it before the engine is asked.
        with pytest.raises((EngineResponseError, ValueError)):
            owner.rbac.share_grant(node, "tenant", grantees, writers=writers)
    people.share(node, "a")
    with pytest.raises(EngineResponseError, match="INVALID_ARGUMENT"):
        owner.rbac.share_grant(node, "tenant", writers=["*"])
    for rights in ({"*": "write_and_remove"}, {name: "write"}):
        with pytest.raises(EngineResponseError):
            owner.nodes.add(
                f"named-{uuid.uuid4().hex}", {"type": "Named", "_grant_rights": rights}
            )


@pytest.mark.spec(RIGHTS)
def test_a_hidden_row_is_never_called_shared(people: People) -> None:
    node, own = people.row(), people.row("c", _visibility="private")
    people.share(node, "a")
    for write in WRITES.values():
        try:
            write(people.clients["c"], node, own)
        except EngineResponseError as refused:
            assert READING not in str(refused)
    assert people.system.nodes.properties(node)["text"] == TEXT


@pytest.mark.spec(RIGHTS)
def test_a_writer_changes_the_row_and_neither_removes_nor_shares_it(
    people: People,
) -> None:
    node = people.row()
    let_write(people, node, "ab", "a")
    assert people.readers(node) == {"owner", "a", "b"}
    assert people.changers(node) == {"owner", "a"}
    a = people.clients["a"]
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        a.nodes.remove(node)
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        a.rbac.share_grant(node, "tenant", [people.names["c"]])
    assert people.readers(node) == {"owner", "a", "b"}


@pytest.mark.spec(RIGHTS)
def test_a_row_of_a_team_shared_with_one_more_person_stays_with_the_team(
    people: People,
) -> None:
    team = f"team:write-{people.word}"
    for who in ("owner", "a"):
        people.system.consensus.register_identity(
            people.names[who],
            "Agent",
            [team.removeprefix("team:")],
            ["commons-access"],
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
    node = people.row(_shared_scope="private")
    owner = people.clients["owner"]
    owner.rbac.share_grant(node, "tenant", [team], writers=[team])
    assert people.readers(node) == {"owner", "a"}
    assert people.changers(node) == {"owner", "a"}
    owner.rbac.share_grant(node, "tenant", [team, people.names["b"]], writers=[team])
    assert people.readers(node) == {"owner", "a", "b"}
    assert people.changers(node) == {"owner", "a"}


@pytest.mark.spec(RIGHTS)
def test_the_right_goes_with_the_name(people: People) -> None:
    node = people.row()
    let_write(people, node, "a", "a")
    people.clients["owner"].rbac.share_revoke(node)
    people.share(node, "a")
    assert people.changers(node) == {"owner"}


@pytest.mark.spec(RIGHTS)
def test_only_a_grantee_can_be_a_writer(people: People) -> None:
    node = people.row()
    with pytest.raises((EngineResponseError, ValueError)):
        let_write(people, node, "a", "b")
    # The refused share changed nothing: the row is still for everybody to read.
    assert people.readers(node) == {"owner", "a", "b", "c"}
    assert people.changers(node) == {"owner"}


@pytest.mark.spec(RIGHTS)
@pytest.mark.parametrize("right", ["admin", "", 7, None, ["write"]])
def test_a_right_nobody_knows_is_refused(people: People, right: object) -> None:
    node, name = f"named-{uuid.uuid4().hex}", people.names["a"]
    access = {
        "_owner_id": people.names["owner"],
        "_visibility": "shared",
        "_grants": [name],
        "_grant_rights": {name: right},
    }
    for writer in ("owner", "system"):
        client = people.system if writer == "system" else people.clients[writer]
        with pytest.raises(EngineResponseError):
            client.nodes.add(node, {"type": "Named", **access})
    assert not people.system.nodes.properties(node)


@pytest.mark.spec(RIGHTS)
def test_the_owner_of_a_target_sees_no_link_from_a_hidden_row(people: People) -> None:
    target = people.row(_shared_scope="org")
    hidden = people.row("a", _visibility="private")
    people.clients["a"].edges.add(hidden, target, {"rel": "about"})
    owner = people.clients["owner"]
    assert hidden not in owner.nodes.predecessors(target)
    asked = f"MATCH (a)-[r]->(m) WHERE m.id = '{target}' RETURN a.id AS id"
    assert hidden not in str(owner.query.cypher_read(asked))
    assert hidden in str(people.clients["a"].query.cypher_read(asked))
    assert hidden in people.system.nodes.predecessors(target)


@pytest.mark.spec(RIGHTS)
def test_the_owner_of_a_target_can_not_cut_a_link_they_see(people: People) -> None:
    target = people.row(_visibility="private")
    people.share(target, "a")
    source = people.row("a", _visibility="private")
    people.clients["a"].rbac.share_grant(source, "tenant", [people.names["owner"]])
    people.clients["a"].edges.add(source, target, {"rel": "about"})
    owner = people.clients["owner"]
    assert source in owner.nodes.predecessors(target)
    with pytest.raises(EngineResponseError, match=READING):
        owner.edges.remove(source, target)
    assert target in people.system.nodes.neighbors(source)
