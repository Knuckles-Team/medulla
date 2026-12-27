"""The keys that decide who reads a row are changed by its owner only.

MEDULLA-IDENTITY-R760.4 and R760.6: a person who may change a row neither opens it to
everybody nor makes it its own, and a new row names nobody else as its owner.
"""

from __future__ import annotations

import contextlib
import json
import os
import time
import uuid
from collections.abc import Callable, Iterator, Mapping

import msgpack
import pytest

from medulla.client import EngineResponseError, SyncMedullaClient

from ._write_paths import RDF_TYPE, envelope, labelled

try:
    from conftest import TEST_AGENT_ID, register_commons_agents, request_context
except ModuleNotFoundError:  # package-root import
    from tests.conftest import TEST_AGENT_ID, register_commons_agents, request_context

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R760.4", "MEDULLA-IDENTITY-R760.6")

GRAPH = "__commons__"
#: What an ordinary member may do; nobody here administers the graph.
MEMBER = ["kg:read", "kg:write", "node:*", "query:*", "compute:*", "job:*", "jobs:*"]
MEMBER.append("txn:control")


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
KEYS = (
    "_owner",
    "_owner_id",
    "_shared_scope",
    "_grants",
    "_grant_rights",
    "_visibility",
)
#: The owner lets everybody who reads the row change it (MEDULLA-IDENTITY-R760.35).
FOR_ALL = {"_grant_rights": {"*": "write"}}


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
    row["_grant_rights"] = {me: "write"}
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


@pytest.mark.parametrize("way", [way for way in WAYS if way != "cypher"])
@pytest.mark.parametrize("shared", ["by name", "for all"])
def test_a_row_that_is_shared_for_reading_is_changed_by_nobody_else(
    people: People, way: str, shared: str
) -> None:
    node = people.id()
    row: dict[str, object] = {"type": "Access", "name": node, "text": "words"}
    if shared == "by name":
        row |= {"_visibility": "private", "_grants": [people.names["b"]]}
    else:
        row["_visibility"] = "public"
    people.clients["owner"].nodes.add(node, row)
    assert "b" in people.readers(node)
    with pytest.raises(EngineResponseError, match="shared with you for reading"):
        WAYS[way](people.clients["b"], node, {"text": "new words"})
    assert people.system.nodes.properties(node)["text"] == "words"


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
        # Without a visibility every reader of the graph reads the row.
        row["_visibility"] = "private"
        return owner.nodes.add(node, row) if way == "add" else _batch(owner, node, row)

    foreign = people.id()
    for name in (people.names["b"], [people.names["b"]]):
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            create(foreign, name)
    assert people.system.nodes.properties(foreign) is None
    own = people.id()
    create(own, people.names["owner"])
    assert people.readers(own) == {"owner"}


def _transaction(
    client: SyncMedullaClient, node: str, keys: Mapping[str, object]
) -> object:
    txn = client.txn.begin(graph=GRAPH)
    client.txn.add_node(txn, node, {"type": "Access", "name": node, **keys})
    return client.txn.commit(txn)


@pytest.mark.parametrize("way", ["fields", "batch", "replace", "transaction"])
@pytest.mark.parametrize("key", ["_owner", "_owner_id"])
def test_an_owner_does_not_give_its_row_away(
    people: People, way: str, key: str
) -> None:
    node, owner = people.id(), people.clients["owner"]
    row = {"type": "Access", "name": node, "text": "words"}
    owner.nodes.add(node, {**row, "_visibility": "private"})
    before = _access(people, node)
    write = {**WAYS, "transaction": _transaction}[way]
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        write(owner, node, {key: people.names["b"]})
    assert _access(people, node) == before
    # Its own name in the row is no change of the owner, and the row can still go.
    own = {key: people.names["owner"], "text": "new words"}
    write(owner, node, {**own, "_visibility": "private"})
    assert people.readers(node) == {"owner"}
    owner.nodes.remove(node)
    assert people.system.nodes.properties(node) is None


def _envelope(
    client: SyncMedullaClient, node: str, keys: Mapping[str, object]
) -> object:
    fields = {
        "node_id": node,
        "conditions_msgpack": msgpack.packb({}),
        "updates_msgpack": msgpack.packb(dict(keys)),
    }
    write = envelope(GRAPH, ("CompareAndSetNodeFields", fields))
    return client.changes.apply(write)


def _import(client: SyncMedullaClient, node: str, keys: Mapping[str, object]) -> object:
    triples = "".join(
        f"{node} <{RDF_TYPE}> <http://example.org/{value}> .\n"
        if key == "type"
        else f'{node} <http://example.org/{key}> "{value}" .\n'
        for key, value in keys.items()
    )
    return client.rdf.add_triples(ntriples=triples)


def _transaction_cas(
    client: SyncMedullaClient, node: str, keys: Mapping[str, object]
) -> object:
    txn = client.txn.begin(graph=GRAPH)
    client.txn.cas(txn, node, {}, dict(keys), graph=GRAPH)
    return client.txn.commit(txn)


#: Every form in which a person writes to a stored row.
FORMS = {
    **WAYS,
    "transaction": _transaction_cas,
    "envelope": _envelope,
    "import": _import,
}


@pytest.mark.parametrize("form", list(FORMS))
def test_nobody_makes_the_row_of_another_a_run_of_that_person(
    people: People, form: str
) -> None:
    owner, colleague = people.clients["owner"], people.clients["b"]
    node = f"<http://example.org/{people.id()}>"
    people.nodes.append(node)
    row = {**labelled("Access"), "name": node, "text": "words"}
    owner.nodes.add(node, {**row, **FOR_ALL, "_visibility": "public"})
    stored = people.system.nodes.properties(node)
    # A type that an import states for a row with a label leaves the label as it is.
    refused = (
        contextlib.nullcontext()
        if form == "import"
        else pytest.raises(EngineResponseError, match="ACCESS_DENIED")
    )
    with refused:
        FORMS[form](colleague, node, {"type": "RunEvent"})
    assert people.system.nodes.properties(node) == stored
    # A colleague still changes what is no such label.
    FORMS[form](colleague, node, {"remark": "seen"})
    after = people.system.nodes.properties(node)
    assert "seen" in str(after)
    assert _access(people, node) == {
        key: value for key, value in stored.items() if key in KEYS
    }


@pytest.mark.parametrize("statement", ["REMOVE n._owner_id", "SET n._owner_id = null"])
def test_a_statement_leaves_no_row_without_its_owner(
    people: People, statement: str
) -> None:
    node, owner = people.id(), people.clients["owner"]
    row = {**labelled("Access"), "name": node, "text": "words"}
    owner.nodes.add(node, {**row, "_visibility": "private"})
    before = _access(people, node)
    # A statement is refused or leaves the key as it is.
    with contextlib.suppress(EngineResponseError):
        owner.query.cypher_write(
            f"MATCH (n:Access) WHERE n.name = '{node}' {statement}"
        )
    assert _access(people, node) == before
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        _fields(owner, node, {"_owner_id": None})
    assert _access(people, node) == before
    # An administrator changes the owner.
    _fields(people.system, node, {"_owner_id": people.names["b"]})
    assert people.readers(node) == {"b"}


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
    people.clients["owner"].nodes.add(node, {**row, **FOR_ALL, "_owner": owner})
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
    "keys",
    [
        {"_owner": "{owner}", "_visibility": "public", "_grant_rights": "*"},
        {"_visibility": "public", "_grant_rights": "*"},
        {"_grants": ["{b}"], "_grant_rights": "{b}"},
    ],
    ids=["named owner", "stamped owner", "shared by name"],
)
def test_a_replacement_drops_no_access_key(
    people: People, way: str, keys: dict[str, object]
) -> None:
    def named(value: object) -> object:
        if isinstance(value, list):
            return [named(item) for item in value]
        return str(value).format(**people.names)

    node = people.id()
    row: dict[str, object] = {"type": "Access", "name": node, "text": "words"}
    stored = {key: named(value) for key, value in keys.items()}
    stored["_grant_rights"] = {str(stored["_grant_rights"]): "write"}
    people.clients["owner"].nodes.add(node, {**row, **stored})
    before, readers = _access(people, node), people.readers(node)
    _write(people.clients["b"], way, node, {**row, "text": "new"})
    assert _access(people, node) == before
    assert people.readers(node) == readers
    # The reader that wrote the row gained nothing: it can not open it to more readers.
    for opened in ({"_shared_scope": "commons"}, {"_grants": [people.names["a"]]}):
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
            _write(people.clients["b"], way, node, {**row, **opened})
    assert _access(people, node) == before


@pytest.mark.parametrize("way", ["sql", "graphql"])
def test_an_owner_that_inserts_its_private_row_anew_is_refused(
    people: People, way: str
) -> None:
    node, owner = people.id(), people.clients["owner"]
    row = {"type": "Access", "name": node, "text": "words", "_shared_scope": "private"}
    owner.nodes.add(node, row)
    before = _access(people, node)
    assert people.readers(node) == {"owner"}
    with pytest.raises(EngineResponseError, match="NODE_ID_EXISTS"):
        if way == "sql":
            owner.query.sql(
                "INSERT INTO nodes (id, type, node_type, name, text) VALUES "
                f"('{node}', 'Access', 'Access', '{node}', 'new')"
            )
        else:
            owner.query.graphql(
                f'mutation {{ createNode(label: "Access", id: "{node}", '
                f'props: {{name: "{node}", text: "new"}}) {{ id }} }}'
            )
    assert people.system.nodes.properties(node)["text"] == "words"
    assert _access(people, node) == before
    assert people.readers(node) == {"owner"}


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


@pytest.fixture
def make_older(people: People) -> Iterator[Callable[[str], tuple[str, str]]]:
    """Store a schedule as release 3.3.5 did, naming no agent; answers name and node."""
    nodes: list[str] = []

    def make(task_kind: str) -> tuple[str, str]:
        name = f"older-{uuid.uuid4().hex}"
        every = {"interval": {"every_ms": 1_000, "start_ms": 0}}
        people.clients["owner"].jobs.schedule_create(GRAPH, name, every, task_kind)
        (node,) = [
            node
            for node, row in people.system.nodes.list_by_label("Schedule")
            if row.get("name") == name
        ]
        nodes.append(node)
        body = json.loads(people.system.nodes.properties(node)["schedule_body"])
        assert body.pop("originator") == people.names["owner"]
        _fields(people.system, node, {"schedule_body": json.dumps(body)})
        return name, node

    try:
        yield make
    finally:
        for node in nodes:
            people.system.nodes.remove(node)


@pytest.fixture
def older_schedule(make_older: Callable[[str], tuple[str, str]]) -> tuple[str, str]:
    return make_older("association.refresh")


def _outcomes(people: People, name: str) -> set[tuple[str, str]]:
    ticks = people.system.jobs.schedule_ticks(GRAPH, name, limit=200)["ticks"]
    return {(tick["outcome"], tick["reason"]) for tick in ticks}


def _until(met: Callable[[], bool]) -> None:
    deadline = time.monotonic() + 30
    while not met():
        assert time.monotonic() < deadline
        time.sleep(0.2)


@pytest.mark.spec("MEDULLA-IDENTITY-R761.1.3")
def test_a_schedule_of_an_earlier_release_waits_until_its_owner_resumes_it(
    people: People, older_schedule: tuple[str, str]
) -> None:
    name, node = older_schedule
    owner, other = people.clients["owner"].jobs, people.clients["b"].jobs
    waiting = owner.schedule_get(GRAPH, name)
    assert waiting["state"] == "awaiting_owner"
    listed = owner.schedule_list(GRAPH)["schedules"]
    assert [row["state"] for row in listed if row["name"] == name] == ["awaiting_owner"]
    # Its windows are recorded with the reason, and none fires.
    refused = ("refused", "SCHEDULE_NO_ORIGINATOR")
    _until(lambda: refused in _outcomes(people, name))
    assert "fired" not in {outcome for outcome, _ in _outcomes(people, name)}

    with pytest.raises(EngineResponseError, match="SCHEDULE_NOT_OWNER"):
        other.schedule_resume(GRAPH, name)
    resumed = owner.schedule_resume(GRAPH, name)
    changed = {key for key in waiting if waiting[key] != resumed[key]}
    assert changed == {"state", "resumed_ms"}
    assert resumed["state"] == "enabled"
    body = json.loads(people.system.nodes.properties(node)["schedule_body"])
    assert body["originator"] == people.names["owner"]
    _until(lambda: ("fired", "") in _outcomes(people, name))
    # A second resume changes nothing.
    assert owner.schedule_resume(GRAPH, name) == resumed


@pytest.mark.spec("MEDULLA-IDENTITY-R761.1.3")
def test_an_administrator_confirms_a_waiting_schedule_as_its_own(
    people: People, older_schedule: tuple[str, str]
) -> None:
    name, node = older_schedule
    before = people.system.jobs.schedule_get(GRAPH, name)
    confirmed = people.system.jobs.schedule_resume(GRAPH, name, seen=before)
    assert confirmed["state"] == "enabled"
    assert confirmed["owner"] != before["owner"]
    body = json.loads(people.system.nodes.properties(node)["schedule_body"])
    assert body["originator"] == TEST_AGENT_ID
    # It is no longer the former owner's.
    with pytest.raises(EngineResponseError, match="SCHEDULE_NOT_OWNER"):
        people.clients["owner"].jobs.schedule_pause(GRAPH, name)


@pytest.mark.spec("MEDULLA-IDENTITY-R761.1.3")
def test_an_administrator_takes_over_only_the_schedule_it_has_seen(
    people: People, older_schedule: tuple[str, str]
) -> None:
    name, node = older_schedule
    admin = people.system.jobs
    seen = admin.schedule_get(GRAPH, name)
    body = json.loads(people.system.nodes.properties(node)["schedule_body"])
    body["min_spacing_s"] = 7
    _fields(people.system, node, {"schedule_body": json.dumps(body)})
    stored = people.system.nodes.properties(node)
    # Neither what it saw before the change nor nothing at all is enough.
    for named in (seen, None):
        with pytest.raises(EngineResponseError, match="CONFLICT") as refused:
            admin.schedule_resume(GRAPH, name, seen=named)
        assert '"min_spacing_s":7' in str(refused.value)
    assert people.system.nodes.properties(node) == stored
    # The owner may name what it has seen too, and is held to it.
    with pytest.raises(EngineResponseError, match="CONFLICT"):
        people.clients["owner"].jobs.schedule_resume(GRAPH, name, seen=seen)
    present = admin.schedule_get(GRAPH, name)
    taken = admin.schedule_resume(GRAPH, name, seen=present)
    assert taken["min_spacing_s"] == 7
    assert taken["owner"] != present["owner"]


@pytest.mark.spec("MEDULLA-IDENTITY-R761.1.3")
def test_an_administrator_takes_over_no_agent_run(
    people: People, make_older: Callable[[str], tuple[str, str]]
) -> None:
    name, node = make_older("agent_run")
    before = people.system.nodes.properties(node)
    seen = people.system.jobs.schedule_get(GRAPH, name)
    with pytest.raises(EngineResponseError, match="SCHEDULE_NOT_OWNER"):
        people.system.jobs.schedule_resume(GRAPH, name, seen=seen)
    assert people.system.nodes.properties(node) == before
    resumed = people.clients["owner"].jobs.schedule_resume(GRAPH, name)
    assert resumed["state"] == "enabled"


@pytest.mark.spec("MEDULLA-IDENTITY-R761.1.3")
def test_an_admin_scope_without_the_right_takes_no_schedule(
    people: People, older_schedule: tuple[str, str]
) -> None:
    """The scope of a token is not enough: the identity must hold the right."""
    name, node = older_schedule
    before = people.system.nodes.properties(node)
    seen = people.system.jobs.schedule_get(GRAPH, name)
    claims = request_context(agent_id=people.names["b"], scopes=[*MEMBER, "kg:admin"])
    claimant = people._connect(claims)
    try:
        with pytest.raises(EngineResponseError, match="SCHEDULE_NOT_OWNER"):
            claimant.jobs.schedule_resume(GRAPH, name, seen=seen)
    finally:
        claimant.close()
    assert people.system.nodes.properties(node) == before


@pytest.mark.spec("MEDULLA-IDENTITY-R761.1.3")
def test_an_administrator_takes_no_schedule_that_runs(people: People) -> None:
    jobs = people.clients["owner"].jobs
    name = f"runs-{uuid.uuid4().hex}"
    every = {"interval": {"every_ms": 3_600_000, "start_ms": 0}}
    jobs.schedule_create(GRAPH, name, every, "association.refresh")
    try:
        with pytest.raises(EngineResponseError, match="SCHEDULE_NOT_OWNER"):
            people.system.jobs.schedule_resume(GRAPH, name)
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
