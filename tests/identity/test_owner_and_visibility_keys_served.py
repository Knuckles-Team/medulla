"""The keys that decide who reads a row are changed by its owner only.

MEDULLA-IDENTITY-R760.4 and R760.6: a person who may change a row neither opens it to
everybody nor makes it its own, and a new row names nobody else as its owner.
"""

from __future__ import annotations

import json
import os
import uuid
from collections.abc import Callable, Iterator, Mapping

import pytest

from medulla.client import EngineResponseError, SyncMedullaClient

try:
    from conftest import register_commons_agents, request_context
except ModuleNotFoundError:  # package-root import
    from tests.conftest import register_commons_agents, request_context

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R760.4", "MEDULLA-IDENTITY-R760.6")

GRAPH = "__commons__"
#: What an ordinary member may do; nobody here administers the graph.
MEMBER = ["kg:read", "kg:write", "node:*", "query:*", "compute:*", "job:*", "jobs:*"]


class People:
    """An owner, a person the owner names and one it does not."""

    def __init__(self) -> None:
        word = uuid.uuid4().hex
        self.names = {who: f"usr:{who}-{word}" for who in ("owner", "a", "b")}
        register_commons_agents(*self.names.values())
        self.system = self._connect(request_context())
        self.clients = {
            who: self._connect(request_context(agent_id=name, scopes=MEMBER))
            for who, name in self.names.items()
        }
        self.nodes: list[str] = []

    @staticmethod
    def _connect(context: dict[str, object]) -> SyncMedullaClient:
        return SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name=GRAPH,
            verified_context=context,
        )

    def id(self) -> str:
        node = f"access-{uuid.uuid4().hex}"
        self.nodes.append(node)
        return node

    def readers(self, node: str) -> set[str]:
        return {
            who
            for who, client in self.clients.items()
            if (client.nodes.properties(node) or {}).get("text")
        }

    def close(self) -> None:
        for node in self.nodes:
            self.system.nodes.remove(node)
        for client in (self.system, *self.clients.values()):
            client.close()


@pytest.fixture
def people() -> Iterator[People]:
    present = People()
    try:
        yield present
    finally:
        present.close()


def _fields(client: SyncMedullaClient, node: str, keys: Mapping[str, object]) -> object:
    return client.nodes.compare_and_set(node, {}, dict(keys))


def _batch(client: SyncMedullaClient, node: str, keys: Mapping[str, object]) -> object:
    return client.lifecycle.batch_update(
        [{"op": "upsert_node", "id": node, "properties": dict(keys)}]
    )


def _replace(
    client: SyncMedullaClient, node: str, keys: Mapping[str, object]
) -> object:
    stored = dict(client.nodes.properties(node) or {})
    stored.pop("tx_from", None)  # the engine assigns it
    return client.nodes.add(node, {**stored, **keys})


def _cypher(client: SyncMedullaClient, node: str, keys: Mapping[str, object]) -> object:
    sets = ", ".join(f"n.{key} = '{value}'" for key, value in keys.items())
    return client.query.cypher_write(
        f"MATCH (n:Access) WHERE n.name = '{node}' SET {sets}"
    )


WAYS: dict[str, Callable[[SyncMedullaClient, str, Mapping[str, object]], object]] = {
    "fields": _fields,
    "batch": _batch,
    "replace": _replace,
    "cypher": _cypher,
}

#: What the writer sends, by what it wants; `{me}` is its own name.
SENT: dict[str, dict[str, object]] = {
    "open to all": {"_visibility": "public"},
    "take it": {"_owner": "{me}"},
    "take and open it": {"_owner": "{me}", "_visibility": "public"},
}

#: Every key the row rule reads.
KEYS = ("_owner", "_owner_id", "_shared_scope", "_grants", "_visibility")


def _access(people: People, node: str) -> dict[str, object]:
    row = people.system.nodes.properties(node)
    return {key: row[key] for key in KEYS if key in row}


@pytest.mark.parametrize("way", list(WAYS))
@pytest.mark.parametrize("sent", list(SENT))
def test_a_named_person_changes_a_row_and_not_who_reads_it(
    people: People, way: str, sent: str
) -> None:
    owner, a = people.clients["owner"], people.clients["a"]
    node, me = people.id(), people.names["a"]
    row = {"type": "Access", "name": node, "text": "words", "_grants": [me]}
    owner.nodes.add(node, {**row, "_visibility": "private"})
    assert people.readers(node) == {"owner", "a"}
    before = _access(people, node)
    keys = {key: str(value).format(me=me) for key, value in SENT[sent].items()}
    # A statement leaves the keys as they are, and a row somebody else replaces
    # or merges into stays its owner's. Every other change of a key is refused.
    kept = way == "cypher" or (way != "fields" and sent == "take it")
    try:
        WAYS[way](a, node, keys)
        assert kept
    except EngineResponseError as refused:
        assert not kept and "ACCESS_DENIED" in str(refused), refused
    assert _access(people, node) == before
    assert people.readers(node) == {"owner", "a"}
    # The right to change the row stays, and its owner still decides who reads it.
    _fields(a, node, {"text": "new words"})
    _fields(owner, node, {"_visibility": "public"})
    assert people.readers(node) == {"owner", "a", "b"}


@pytest.mark.parametrize("way", ["fields", "batch", "replace"])
def test_the_visibility_of_a_public_row_is_its_owners(people: People, way: str) -> None:
    node = people.id()
    row = {"type": "Access", "name": node, "text": "words", "_visibility": "public"}
    people.clients["owner"].nodes.add(node, row)
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        WAYS[way](people.clients["b"], node, {"_visibility": "private"})
    assert people.readers(node) == {"owner", "a", "b"}


@pytest.mark.parametrize("way", ["add", "batch"])
@pytest.mark.parametrize("key", ["_owner", "_owner_id"])
def test_a_new_row_names_nobody_else_as_its_owner(
    people: People, way: str, key: str
) -> None:
    owner = people.clients["owner"]

    def create(node: str, name: object) -> object:
        row = {"type": "Access", "name": node, "text": "words", key: name}
        return owner.nodes.add(node, row) if way == "add" else _batch(owner, node, row)

    foreign = people.id()
    for name in (people.names["b"], [people.names["b"]]):
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            create(foreign, name)
    assert people.system.nodes.properties(foreign) is None
    own = people.id()
    create(own, people.names["owner"])
    assert people.readers(own) == {"owner"}


def _write(
    client: SyncMedullaClient, way: str, node: str, row: Mapping[str, object]
) -> object:
    if way == "add":
        return client.nodes.add(node, dict(row))
    return client.lifecycle.batch_update(
        [{"op": way, "id": node, "properties": dict(row)}]
    )


@pytest.mark.parametrize("way", ["add", "add_node", "upsert_node"])
def test_a_row_stays_with_the_person_who_made_it(people: People, way: str) -> None:
    node, owner, b = people.id(), people.names["owner"], people.names["b"]
    row: dict[str, object] = {"type": "Access", "name": node, "text": "words"}
    people.clients["owner"].nodes.add(node, {**row, "_owner": owner})
    before = _access(people, node)
    _write(people.clients["b"], way, node, {**row, "text": "new", "_owner": b})
    assert _access(people, node) == before
    assert people.clients["owner"].nodes.properties(node)["text"] == "new"
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        _write(people.clients["b"], way, node, {**row, "_owner": people.names["a"]})
    assert _access(people, node) == before


@pytest.mark.parametrize("way", ["add", "add_node", "upsert_node"])
def test_a_row_without_an_owner_does_not_become_its_writers(
    people: People, way: str
) -> None:
    node = people.id()
    row: dict[str, object] = {"type": "Access", "name": node, "text": "words"}
    row["_shared_scope"] = "org"
    people.system.nodes.add(node, row)
    before = _access(people, node)
    assert people.readers(node) == {"owner", "a", "b"}
    _write(people.clients["b"], way, node, {**row, "_owner": people.names["b"]})
    assert _access(people, node) == before
    assert people.readers(node) == {"owner", "a", "b"}


@pytest.mark.parametrize("way", ["add", "add_node"])
@pytest.mark.parametrize(
    ("keys", "accepted"),
    [
        ({"_owner": "{owner}", "_visibility": "public"}, True),
        ({"_visibility": "public"}, False),
        ({"_grants": ["{b}"]}, False),
    ],
    ids=["named owner", "stamped owner", "shared by name"],
)
def test_a_replacement_drops_no_access_key(
    people: People, way: str, keys: dict[str, object], accepted: bool
) -> None:
    def named(value: object) -> object:
        if isinstance(value, list):
            return [named(item) for item in value]
        return str(value).format(**people.names)

    node = people.id()
    row: dict[str, object] = {"type": "Access", "name": node, "text": "words"}
    stored = {key: named(value) for key, value in keys.items()}
    people.clients["owner"].nodes.add(node, {**row, **stored})
    before, readers = _access(people, node), people.readers(node)
    try:
        _write(people.clients["b"], way, node, {**row, "text": "new"})
        assert accepted
    except EngineResponseError as refused:
        assert not accepted and "ACCESS_DENIED" in str(refused), refused
    assert _access(people, node) == before
    assert people.readers(node) == readers


def test_a_person_keeps_control_of_the_schedule_it_made(people: People) -> None:
    jobs = people.clients["owner"].jobs
    name = f"mine-{uuid.uuid4().hex}"
    every = {"interval": {"every_ms": 3_600_000, "start_ms": 0}}
    jobs.schedule_create(GRAPH, name, every, "association.refresh")
    try:
        jobs.schedule_pause(GRAPH, name)
        jobs.schedule_resume(GRAPH, name)
        jobs.schedule_update(GRAPH, name, every, "association.refresh", max_tokens=5)
        with pytest.raises(EngineResponseError, match="SCHEDULE_NOT_OWNER"):
            people.clients["b"].jobs.schedule_pause(GRAPH, name)
        (node,) = [
            node
            for node, row in people.system.nodes.list_by_label("Schedule")
            if row.get("name") == name
        ]
        stored = people.system.nodes.properties(node)
        # The record of the owner, under the name of the person who writes it.
        body = stored["schedule_body"].replace(people.names["owner"], people.names["b"])
        assert body != stored["schedule_body"]
        for keys in ({"schedule_body": body}, {"note": "x"}):
            for way in ("fields", "batch", "replace"):
                with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
                    WAYS[way](people.clients["b"], node, keys)
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            people.clients["b"].nodes.remove(node)
        assert people.system.nodes.properties(node) == stored
    finally:
        jobs.schedule_delete(GRAPH, name)


def test_nobody_stores_a_schedule_in_the_name_of_another_person(people: People) -> None:
    owner, writer = people.names["owner"], people.names["b"]
    # The second one names the writer as its agent, and somebody else as its owner.
    for named in (
        {"originator": owner},
        {"originator": writer, "owner": owner},
        {"originator": "", "owner": owner},
    ):
        body = {"name": "x", "tenant": "tenant:test", **named}
        row = {"type": "Schedule", "name": "x", "schedule_body": json.dumps(body)}
        for way in ("add", "add_node", "upsert_node"):
            node = people.id()
            with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
                _write(people.clients["b"], way, node, row)
            assert people.system.nodes.properties(node) is None


def test_every_person_records_its_own_failed_run(people: People) -> None:
    """The failures of several people count on one defect, which the first one owns."""
    repo = f"repo-{uuid.uuid4().hex}"
    for who in ("a", "a", "b"):
        node = people.id()
        trace = {
            "node_type": "RunTrace",
            "run_trace_id": node,
            "terminationReason": "step_budget",
            "runTaskClass": "probe",
            "repo": repo,
            "text": "words",
        }
        people.clients[who].nodes.add(node, trace)
        assert _access(people, node) == {"_owner_id": people.names[who]}
