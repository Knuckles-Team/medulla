"""A memory can be kept for one agent of its owner.

The person always reads it, that agent reads it, and every other reader, one that
nobody names included, gets the answer of an absent memory.
"""

from __future__ import annotations

import uuid
from concurrent.futures import ThreadPoolExecutor

import pytest

from medulla.client import EngineResponseError, SyncMedullaClient

from .test_memory_links_served import UNKNOWN, Desk, engine, node_of, recalled, remember

__all__ = ["engine"]
pytestmark = pytest.mark.no_engine  # The file has an engine of its own.

KEPT = "MEDULLA-DECISION-ENGINE-R651.15"
KEY = "_kept_for"


def keep(
    client: SyncMedullaClient,
    text: str,
    agent: str | None,
    links: list[tuple[str, str]] | None = None,
) -> str:
    return remember(client, text, links or [], for_agent=agent)


class Office(Desk):
    """The desk of ada with two agents."""

    def __init__(self, socket_path: str) -> None:
        super().__init__(socket_path)
        first = self.agent
        self.mine, _ = self.run_of_agent()
        self.agent = f"agent-b-{self.word}"
        self.theirs, _ = self.run_of_agent()
        self.first, self.second = first, self.agent


@pytest.fixture
def office(engine: str) -> Office:
    return Office(engine)


def sees(client: SyncMedullaClient, name: str) -> bool:
    """Every kind of read gives one answer about the memory."""
    ids = [node for node in client.nodes.ids() if node.endswith(f":{name}")]
    listed = f":{name}" in str(client.query.uql("MATCH (:Memory)"))
    found = name in recalled(client)
    assert bool(ids) == listed == found, (ids, listed, found)
    return found


@pytest.mark.spec(KEPT)
@pytest.mark.parametrize("order", ["mine first", "theirs first", "person first"])
def test_the_agent_and_the_person_read_it_in_any_order(
    office: Office, order: str
) -> None:
    name = keep(office.mine, "only mine", office.first)
    readers = [(office.mine, True), (office.theirs, False), (office.person, True)]
    turn = {"mine first": 0, "theirs first": 1, "person first": 2}[order]
    # The graph does not change in between, so a kept answer is of the same version.
    for client, expected in (readers[turn:] + readers[:turn]) * 2:
        assert sees(client, name) is expected
    assert not sees(office.other, name)


@pytest.mark.spec(KEPT)
def test_two_agents_that_read_at_the_same_time_get_their_own_answer(
    office: Office,
) -> None:
    mine = keep(office.person, "for the first", office.first)
    theirs = keep(office.person, "for the second", office.second)
    turns = [(office.mine, mine, theirs), (office.theirs, theirs, mine)]
    with ThreadPoolExecutor(2) as pool:
        for _ in range(20):
            for own, foreign in pool.map(
                lambda turn: (sees(turn[0], turn[1]), sees(turn[0], turn[2])), turns
            ):
                assert (own, foreign) == (True, False)


@pytest.mark.spec(KEPT)
def test_a_run_keeps_a_memory_for_its_own_agent_only(office: Office) -> None:
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        keep(office.mine, "a trap", office.second)
    assert sees(office.theirs, keep(office.person, "a hint", office.second))


@pytest.mark.spec(KEPT)
def test_a_hidden_memory_answers_like_an_absent_one(office: Office) -> None:
    hidden = node_of(office.person, keep(office.mine, "only mine", office.first))
    absent = f"{hidden}-absent"
    said = set()
    for node in (hidden, absent):
        assert office.theirs.nodes.properties(node) is None
        with pytest.raises(EngineResponseError, match=UNKNOWN) as refused:
            keep(office.theirs, "about it", None, [("about", node)])
        said.add(str(refused.value).replace(absent, "<n>").replace(hidden, "<n>"))
    assert len(said) == 1, said
    # A write by id refuses the hidden row with the text of a missing one.
    with pytest.raises(EngineResponseError, match="does not exist"):
        office.theirs.nodes.compare_and_set(hidden, {}, {"text": "other"})
    assert not office.theirs.nodes.compare_and_set(absent, {}, {"text": "other"})


@pytest.mark.spec(KEPT)
def test_no_other_write_sets_changes_or_removes_the_key(office: Office) -> None:
    node = node_of(office.person, keep(office.mine, "only mine", office.first))
    before = office.system.nodes.properties(node)
    for client in (office.person, office.mine, office.system):
        for value in (None, f"agent:{office.second}", "person"):
            with pytest.raises(EngineResponseError):
                client.nodes.compare_and_set(node, {}, {KEY: value})
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            client.nodes.add(f"thing-{uuid.uuid4().hex}", {KEY: "person"})
    assert office.system.nodes.properties(node) == before


@pytest.mark.spec(KEPT)
def test_what_is_made_of_it_is_kept_alike(office: Office) -> None:
    mine = node_of(office.person, keep(office.person, "one", office.first))
    theirs = node_of(office.person, keep(office.person, "two", office.second))

    def made(children: list[str]) -> object:
        name = keep(
            office.person, "made", None, [("derived_from", child) for child in children]
        )
        return office.person.nodes.properties(node_of(office.person, name))[KEY]

    assert made([mine]) == f"agent:{office.first}"
    assert made([mine, theirs]) == "person"


@pytest.mark.spec(KEPT)
def test_a_narrower_memory_narrows_what_was_made_of_the_one_before(
    office: Office,
) -> None:
    def kept(name: str) -> object:
        return office.person.nodes.properties(node_of(office.person, name)).get(KEY)

    source = keep(office.person, "where the key lies", None)
    other = keep(office.person, "what else is there", None)
    made_of = [("derived_from", node_of(office.person, source))]
    note = keep(office.person, "the key, in short", None, made_of)
    again = [("derived_from", node_of(office.person, note))]
    short = keep(office.person, "shorter still", None, again)
    assert all(sees(office.theirs, name) for name in (source, note, short, other))

    ends = [("replaces", node_of(office.person, source))]
    now = keep(office.person, "where the key lies now", office.first, ends)
    for name in (now, note, short):
        assert kept(name) == f"agent:{office.first}"
        assert not sees(office.theirs, name)
        assert sees(office.mine, name) and sees(office.person, name)
    assert not sees(office.theirs, source)
    assert sees(office.theirs, other)

    # Kept for another agent now: what was made of both is for the person alone.
    ends = [("replaces", node_of(office.person, now))]
    keep(office.person, "the last word", office.second, ends)
    assert kept(now) == "person"
    assert not sees(office.mine, now) and not sees(office.theirs, now)


@pytest.mark.spec(KEPT)
def test_a_withdrawn_share_leaves_nothing_that_was_made_of_the_memory(
    office: Office,
) -> None:
    source = node_of(office.person, keep(office.person, "for bea to read", None))
    made_of = [("derived_from", source)]
    note = node_of(office.person, keep(office.person, "in short", None, made_of))
    office.person.rbac.share_grant(source, "tenant", [office.bea])
    # What is made of a shared memory is shared by an act of its own only.
    ids = office.other.nodes.ids()
    assert source in ids and note not in ids
    office.person.rbac.share_revoke(source)
    ids = office.other.nodes.ids()
    assert source not in ids and note not in ids


@pytest.mark.spec(KEPT)
def test_only_the_person_shares_it(office: Office) -> None:
    name = keep(office.mine, "only mine", office.first)
    node = node_of(office.person, name)
    with pytest.raises(EngineResponseError):
        office.mine.rbac.share_grant(node, "tenant", [office.bea])
    office.person.rbac.share_grant(node, "tenant", [office.bea])
    assert office.other.nodes.properties(node)
    assert not sees(office.theirs, name)


@pytest.mark.spec(KEPT)
def test_a_host_that_names_no_agent_reads_none_of_them(office: Office) -> None:
    name = keep(office.person, "for the first", office.first)
    open_ = keep(office.person, "for everybody", None)
    unnamed, _ = office.run_of_agent(named=False)
    assert sees(unnamed, open_)
    assert not sees(unnamed, name)
