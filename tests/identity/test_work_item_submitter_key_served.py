"""No generic way to write a row plants the submitter of a WorkItem.

The engine decides by the submitter a row records who reads and cancels a WorkItem, so
only the engine writes that key (MEDULLA-IDENTITY-R763.2).
"""

from __future__ import annotations

import hashlib
import io
import json
import os
import tarfile
import uuid
from collections.abc import Callable, Iterator
from contextlib import suppress

import msgpack
import pytest

from medulla.client import EngineResponseError, SyncMedullaClient

from ._write_paths import (
    CREATES,
    CREATES_ONLY,
    MERGES,
    RefusedInAnswer,
    Target,
    send,
)

try:
    from conftest import TEST_TENANT, request_context
except ModuleNotFoundError:  # package-root import
    from tests.conftest import TEST_TENANT, request_context

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R763.2")

CAS = "cas:sha256:"
KEY = "work_item_submitter"
#: A plain key of the same length, so an exported image stays well formed.
PLAIN_KEY = "work_item_submitxxx"
FORGED = {"principal": "principal:somebody", "tenant": TEST_TENANT}


@pytest.fixture(scope="module")
def client() -> Iterator[SyncMedullaClient]:
    """A caller with every scope, so the row rule alone stands before the key."""
    graph = f"medulla-submitter-{uuid.uuid4().hex}"
    system = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(),
    )
    system.tenants.create(graph, graph_type="Global")
    try:
        yield system
    finally:
        system.tenants.delete(graph)
        system.close()


def _graph(client: SyncMedullaClient) -> str:
    return client._client._graph_name


def _name() -> str:
    return f"item:{uuid.uuid4().hex}"


def _holds_the_key(client: SyncMedullaClient) -> bool:
    return KEY.encode() in bytes(send(client, "ToMsgpack", {}))


@pytest.mark.parametrize("write", sorted(CREATES | CREATES_ONLY | MERGES))
def test_no_way_to_create_a_row_plants_the_key(
    client: SyncMedullaClient, write: str
) -> None:
    run = (CREATES | CREATES_ONLY | MERGES)[write]
    target = Target(_graph(client), _name(), "forged", "WorkItem", KEY)
    with suppress(EngineResponseError, RefusedInAnswer):
        run(client, target)
    assert not _holds_the_key(client)


def _pack(value: object) -> bytes:
    return msgpack.packb(value)


#: Changes that name the key on a stored row.
SETS: dict[str, Callable[[SyncMedullaClient, str], object]] = {
    "node-cas": lambda c, n: c.nodes.compare_and_set(n, {}, {KEY: FORGED}),
    "batch-upsert": lambda c, n: send(
        c,
        "BatchUpdate",
        {
            "operations_msgpack": _pack(
                [{"op": "upsert_node", "id": n, "properties": {KEY: FORGED}}]
            )
        },
    ),
    "cypher-set": lambda c, n: c.query.cypher_write(
        f"MATCH (n:Note {{key: '{n}'}}) SET n.{KEY} = 'forged'"
    ),
    "cypher-set-map": lambda c, n: c.query.cypher_write(
        f"MATCH (n:Note {{key: '{n}'}}) SET n += {{{KEY}: 'forged'}}"
    ),
    "graphql-update": lambda c, n: c.query.graphql(
        f'mutation {{ updateNode(id: "{n}", props: {{{KEY}: "forged"}}) {{ id }} }}'
    ),
    "sql-update": lambda c, n: c.query.sql(
        f"UPDATE nodes SET {KEY} = 'forged' WHERE id = '{n}'"
    ),
}


@pytest.mark.parametrize("write", sorted(SETS))
def test_no_change_of_a_row_plants_the_key(
    client: SyncMedullaClient, write: str
) -> None:
    node = _name()
    client.nodes.add(node, {"type": "Note", "node_type": "Note", "key": node})
    before = client.nodes.properties(node)
    with pytest.raises(EngineResponseError):
        SETS[write](client, node)
    assert client.nodes.properties(node) == before
    assert not _holds_the_key(client)


def test_no_import_of_a_graph_plants_the_key(client: SyncMedullaClient) -> None:
    client.nodes.add(_name(), {"type": "Note", PLAIN_KEY: "forged"})
    image = bytes(send(client, "ToMsgpack", {}))
    assert PLAIN_KEY.encode() in image
    forged = image.replace(PLAIN_KEY.encode(), KEY.encode())
    with pytest.raises(EngineResponseError):
        send(client, "FromMsgpack", {"msgpack": forged})
    assert not _holds_the_key(client)


def _digest(part: bytes) -> str:
    return f"sha256:{hashlib.sha256(part).hexdigest()}"


def _forged_bundle(archive: bytes) -> bytes:
    """The bundle with the plain key renamed and every digest computed again."""
    with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
        parts = [(m.name, tar.extractfile(m).read()) for m in tar]  # type: ignore[union-attr]
    assert parts[0][0] == "manifest.json"
    manifest = json.loads(parts[0][1])
    entries = {
        name: part.replace(PLAIN_KEY.encode(), KEY.encode()) for name, part in parts[1:]
    }
    for graph in manifest["parts"]:
        for reference in (graph["triples"], graph["provenance"]):
            reference["sha256"] = _digest(entries[reference["entry"]])
    sealed = json.dumps({**manifest, "digest": ""}, separators=(",", ":"))
    manifest["digest"] = _digest(sealed.encode())
    head = json.dumps(manifest, separators=(",", ":")).encode()
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w", format=tarfile.USTAR_FORMAT) as tar:
        for name, part in [("manifest.json", head), *entries.items()]:
            entry = tarfile.TarInfo(name)
            entry.size = len(part)
            tar.addfile(entry, io.BytesIO(part))
    return out.getvalue()


def test_no_import_of_a_bundle_plants_the_key(client: SyncMedullaClient) -> None:
    client.nodes.add(_name(), {"type": "Note", PLAIN_KEY: "forged"})
    receipt = send(
        client,
        "BundleExport",
        {
            "graphs": [_graph(client)],
            "include_embeddings": False,
            "include_documents": False,
        },
    )
    archive = bytes(client.blob.fetch(receipt["bundle_ref"].removeprefix(CAS)))
    assert PLAIN_KEY.encode() in archive

    def import_as(prefix: str, bundle: bytes) -> object:
        return send(
            client,
            "BundleImport",
            {
                "bundle_ref": CAS + client.blob.store(bundle),
                "target_graph_prefix": prefix,
                "on_conflict": "refuse",
            },
        )

    # The untouched bundle imports, so the renamed key alone is what the engine refuses.
    stem = uuid.uuid4().hex[:8]
    import_as(f"plain-{stem}-", archive)
    client.tenants.delete(f"plain-{stem}-{_graph(client)}")
    with pytest.raises(EngineResponseError, match="native WorkItem authority"):
        import_as(f"forged-{stem}-", _forged_bundle(archive))
    names = [row["name"] for row in client.tenants.list()]
    assert f"forged-{stem}-{_graph(client)}" not in names


def test_no_branch_and_no_merge_plants_the_key(client: SyncMedullaClient) -> None:
    scope = {"tenant": TEST_TENANT, "graph": _graph(client)}
    stem = uuid.uuid4().hex[:8]
    source, target = f"feature/source-{stem}", f"feature/target-{stem}"
    for name in (source, target):
        send(client, "CreateBranch", {**scope, "name": name})
    with suppress(EngineResponseError):
        send(
            client,
            "BranchWrite",
            {
                **scope,
                "branch": source,
                "mutation": {
                    "method": "AddNode",
                    "params": {
                        "node_id": _name(),
                        "properties_msgpack": _pack(
                            {"type": "WorkItem", "node_type": "WorkItem", KEY: FORGED}
                        ),
                    },
                },
            },
        )
    with suppress(EngineResponseError):
        send(client, "BranchMerge", {**scope, "source": source, "target": target})
    assert not _holds_the_key(client)
