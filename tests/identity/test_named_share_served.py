"""A row shared with named persons is read by them and its owner only.

MEDULLA-IDENTITY-R760.15 and R023.13: the two ways to name a reader are a share of the
node and an approved access request of a data product. Withdrawing the last name closes
the row; it never opens it to the tenant.
"""

from __future__ import annotations

import os
import uuid
from collections.abc import Callable, Iterator
from typing import Any

import pytest

from medulla.client import EngineResponseError, SyncMedullaClient

try:
    from conftest import (
        TEST_AGENT_ID,
        TEST_SIGNER_KEY,
        TEST_TENANT,
        register_commons_agents,
        request_context,
    )
except ModuleNotFoundError:  # package-root import
    from tests.conftest import (
        TEST_AGENT_ID,
        TEST_SIGNER_KEY,
        TEST_TENANT,
        register_commons_agents,
        request_context,
    )

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R760.15", "MEDULLA-IDENTITY-R023.13")

GRAPH = "__commons__"
TEXT = "named-share-secret"
#: What an ordinary member may do; nobody here administers the graph.
MEMBER = ["kg:read", "kg:write", "node:*", "catalog:*", "stewardship:*", "query:*"]


class People:
    """An owner, two persons who can be named and one who never is."""

    def __init__(self) -> None:
        self.word = uuid.uuid4().hex
        self.names = {who: f"usr:{who}-{self.word}" for who in ("owner", "a", "b", "c")}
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

    def row(self, writer: str = "owner", **access: object) -> str:
        node = f"named-{uuid.uuid4().hex}"
        client = self.system if writer == "system" else self.clients[writer]
        client.nodes.add(node, {"type": "Named", "text": TEXT, **access})
        self.nodes.append(node)
        return node

    def share(self, node: str, *who: str) -> str:
        names = [self.names[name] for name in who]
        return self.clients["owner"].rbac.share_grant(node, "tenant", names)

    def readers(self, node: str) -> set[str]:
        """Who reads the row, by its id and by its label alike."""
        by_id = {who for who, c in self.clients.items() if self._by_id(c, node)}
        by_label = {who for who, c in self.clients.items() if self._listed(c, node)}
        assert by_id == by_label
        return by_id

    @staticmethod
    def _by_id(client: SyncMedullaClient, node: str) -> bool:
        return TEXT in str(client.nodes.properties(node))

    @staticmethod
    def _listed(client: SyncMedullaClient, node: str) -> bool:
        return node in str(client.query.uql("MATCH (:Named)"))

    def changers(self, node: str) -> set[str]:
        """Whose write reaches the row."""
        done = set()
        for who, client in self.clients.items():
            try:
                client.nodes.compare_and_set(node, {}, {"changed_by": who})
            except EngineResponseError as refused:
                told = str(refused)
                assert "does not exist" in told or "for reading" in told, refused
            if self.system.nodes.properties(node).get("changed_by") == who:
                done.add(who)
        return done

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


def _approve(people: People, node: str, who: str) -> None:
    """Approve the access request of one person for a product of the owner."""
    product = f"product-{uuid.uuid4().hex}"
    owner, name = people.clients["owner"], people.names[who]
    request = {"product": product, "principal": name, "purpose": "a report"}
    calls: list[tuple[SyncMedullaClient, str, dict[str, Any]]] = [
        (
            owner,
            "DataProductRegister",
            {
                "product": {
                    "id": product,
                    "owner": people.names["owner"],
                    "version": "1.0.0",
                    "datasets": [node],
                    "terms": [],
                    "ports": [{"name": "sql", "kind": "query"}],
                },
                "contract": {
                    "product": product,
                    "schema_digest": f"sha256:{'a' * 64}",
                    "quality_rules": [],
                    "freshness_s": 3600,
                },
            },
        ),
        (
            people.clients[who],
            "AccessRequestOpen",
            {"request": {**request, "state": "pending", "grant_ref": None}},
        ),
        (
            owner,
            "AccessRequestDecide",
            {"product": product, "principal": name, "approve": True},
        ),
    ]
    for client, method, params in calls:
        client._send(method, {"tenant": TEST_TENANT, **params}, GRAPH)


WAYS: dict[str, Callable[[People, str, str], object]] = {
    "share": lambda people, node, who: people.share(node, who),
    "approved access request": _approve,
}


@pytest.mark.parametrize("way", list(WAYS))
def test_only_the_named_person_and_the_owner_reach_the_row(
    people: People, way: str
) -> None:
    node = people.row(_shared_scope="private")
    assert people.readers(node) == {"owner"}
    WAYS[way](people, node, "a")
    assert people.readers(node) == {"owner", "a"}
    # A name is for reading; only the owner changes the row (MEDULLA-IDENTITY-R760.35).
    assert people.changers(node) == {"owner"}


def test_withdrawing_the_last_name_closes_the_row(people: People) -> None:
    node = people.row(_shared_scope="private")
    assert "only the owner and the named" in people.share(node, "a", "b")
    assert people.readers(node) == {"owner", "a", "b"}
    people.share(node, "b")
    assert people.readers(node) == {"owner", "b"}
    # The last withdrawal, and the same request again.
    for _ in range(2):
        assert "only the owner reads" in people.share(node)
        assert people.readers(node) == {"owner"}
        assert people.changers(node) == {"owner"}


def test_a_row_is_opened_to_all_only_when_it_names_nobody(people: People) -> None:
    node = people.row(_shared_scope="private")
    people.share(node)
    assert people.readers(node) == {"owner", "a", "b", "c"}
    people.share(node, "a")
    assert people.readers(node) == {"owner", "a"}
    # A revoked share starts again.
    people.clients["owner"].rbac.share_revoke(node)
    assert people.readers(node) == {"owner"}
    people.share(node)
    assert people.readers(node) == {"owner", "a", "b", "c"}


@pytest.mark.parametrize("scope", [None, "org", "commons", "private"])
@pytest.mark.parametrize("form", ["list", "text"])
def test_names_narrow_every_scope_in_both_stored_forms(
    people: People, form: str, scope: str | None
) -> None:
    name = people.names["a"]
    access = {} if scope is None else {"_shared_scope": scope}
    node = people.row(_grants=[name] if form == "list" else f"{name}, x", **access)
    assert people.readers(node) == {"owner", "a"}


@pytest.mark.parametrize("access", [{}, {"_shared_scope": "org"}])
def test_a_row_without_an_owner_admits_its_names(
    people: People, access: dict[str, str]
) -> None:
    node = people.row("system", _grants=[people.names["a"]], **access)
    assert people.system.nodes.properties(node).get("_owner_id") is None
    assert people.readers(node) == {"a"}


def test_a_stated_visibility_opens_a_row_with_names(people: People) -> None:
    node = people.row(_visibility="public", _grants=[people.names["a"]])
    assert people.readers(node) == {"owner", "a", "b", "c"}
    # A share decides anew who reads it.
    people.share(node, "a")
    assert people.readers(node) == {"owner", "a"}


@pytest.mark.parametrize("stored", [[], "", [1], {"a": 1}, 7])
def test_a_list_without_a_readable_name_admits_nobody(
    people: People, stored: object
) -> None:
    node = people.row(_shared_scope="org", _grants=stored)
    assert people.readers(node) == {"owner"}


def test_a_name_is_compared_exactly(people: People) -> None:
    node = people.row(_shared_scope="private")
    name = people.names["a"]
    near = [name[:-1], f"{name}0", name.upper(), name.removeprefix("usr:")]
    people.clients["owner"].rbac.share_grant(node, "tenant", near)
    assert people.readers(node) == {"owner"}


def test_a_share_with_a_team_follows_the_registered_team(people: People) -> None:
    team = f"team-{people.word}"
    node = people.row(_shared_scope="private")
    people.clients["owner"].rbac.share_grant(node, "tenant", [f"team:{team}"])
    assert people.readers(node) == {"owner"}
    people.system.consensus.register_identity(
        people.names["b"],
        "Agent",
        [team],
        ["commons-access"],
        signer_id=TEST_AGENT_ID,
        signer_key=TEST_SIGNER_KEY,
    )
    assert people.readers(node) == {"owner", "b"}
