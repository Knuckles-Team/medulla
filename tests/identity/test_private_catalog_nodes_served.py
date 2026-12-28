"""The catalog node of a person's record is read by the readers of the record.

The catalog describes a record: its name, its language, whose it is and where it lies.
Who may not read the record reads none of that on its catalog node. A stored query is
the record of a person; its share is fixed when a version is published.
"""

from __future__ import annotations

import uuid
from collections.abc import Iterator

import pytest
from _sparql_solutions import solution_values

from medulla.client import EngineResponseError, SyncMedullaClient

from .test_named_share_served import People


@pytest.fixture
def people() -> Iterator[People]:
    present = People()
    try:
        yield present
    finally:
        present.close()


def put(
    client: SyncMedullaClient, share: str, name: str = "", version: int = 1
) -> tuple[str, str]:
    """Publish a stored query; its own node and its catalog node."""
    name = name or f"mine-{uuid.uuid4().hex}"
    query = {
        "name": name,
        "version": version,
        "language": "uql",
        "text": "MATCH () WHERE type = 'Sale'",
        "params": {},
        "materialize": False,
        "refresh": {"kind": "on_change"},
        "share": share,
    }
    client._send("StoredQueryPut", {"query": query})
    node = f"<urn:medulla:asset:stored-query:{name}%3A{version}>"
    return f"stored_query:{name}:{version}", node


def shown(client: SyncMedullaClient, node: str) -> bool:
    """Whether the reads of rows show ``node`` to ``client``; they all say the same."""
    said = {
        "by id": bool(client.nodes.properties(node)),
        "ids": node in client.nodes.ids(),
        "nodes": node in {row[0] for row in client.nodes.list()},
    }
    if node.startswith("<"):
        found = client.rdf.sparql(f"SELECT ?p WHERE {{ {node} ?p ?o }}")
        said["triples"] = bool(solution_values(found))
    assert len(set(said.values())) == 1, (node, said)
    named = any(node in edge[:2] for edge in client.edges.list())
    assert said["by id"] or not named, node
    return said["by id"]


@pytest.mark.spec("MEDULLA-IDENTITY-R962")
@pytest.mark.parametrize("share", ["private", "tenant"])
def test_who_reads_the_catalog_node_is_who_reads_the_query(
    people: People, share: str
) -> None:
    query, asset = put(people.clients["owner"], share)
    everybody = set(people.clients)
    readers = everybody if share == "tenant" else {"owner"}
    # A published version is immutable (MEDULLA-FEDERATED-QUERY-R708.4): a second put of
    # the same version refuses, and neither node changes a reader.
    for _ in range(2):
        for node in (query, asset):
            seen = {
                who for who, client in people.clients.items() if shown(client, node)
            }
            assert seen == readers, node
        with pytest.raises(EngineResponseError, match="STORED_QUERY_IMMUTABLE"):
            put(people.clients["owner"], share, query.split(":")[1])


@pytest.mark.spec("MEDULLA-IDENTITY-R962")
def test_each_version_has_the_share_it_was_published_with(people: People) -> None:
    owner, other = people.clients["owner"], people.clients["a"]
    name = f"mine-{uuid.uuid4().hex}"
    nodes = [
        put(owner, share, name, version)
        for version, share in enumerate(("private", "tenant", "private"), start=1)
    ]
    assert [shown(owner, asset) for _, asset in nodes] == [True, True, True]
    assert [shown(other, asset) for _, asset in nodes] == [False, True, False]
    assert [shown(other, query) for query, _ in nodes] == [False, True, False]
