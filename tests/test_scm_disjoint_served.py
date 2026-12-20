"""MEDULLA-SCM-R003.1: two disjoint changesets land in parallel.

The served accept calls the shared ``medulla_transaction::occ::disjoint`` over
the write footprints built from the two path sets. Two changesets that share
no path both land from the same base with no branch-wide lock, and the tree
at the tip holds both files beside the seed.
"""

from __future__ import annotations

import asyncio
import os
import uuid

import pytest
from conftest import TEST_AGENT_ID, TEST_TENANT, request_context

from medulla.client import MedullaClient

MODE = 0o100644


def _entry(path: str, op: str, blob: tuple[str, int] | None) -> dict:
    return {
        "path": path,
        "op": op,
        "blob": None if blob is None else {"digest": blob[0], "size": blob[1]},
        "mode": MODE,
        "renamed_from": None,
    }


def _request(graph: str, branch: str, base: str | None, paths: list[dict]) -> dict:
    return {
        "repo": graph,
        "branch": branch,
        "base_head": base,
        "message": "change files\n\nSpec: MEDULLA-SCM-R003.1",
        "paths": paths,
        "trailers": None,
        "run_trace_id": None,
    }


async def _submit(client: MedullaClient, request: dict, *, key: str) -> dict:
    return await client._send(
        "SubmitChangeset", {"request": request}, idempotency_key=key
    )


async def _store(client: MedullaClient, text: str) -> tuple[str, int]:
    data = text.encode()
    return await client.blob.store(data), len(data)


async def _scenario(graph: str) -> None:
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
        timeout=30,
    )
    try:
        await client.tenants.create(graph, "Global")
        stem = uuid.uuid4().hex[:8]
        branch = f"feature/disjoint-{stem}"
        await client._send(
            "CreateBranch", {"tenant": TEST_TENANT, "graph": graph, "name": branch}
        )
        # MEDULLA-SCM-R007: the source methods deny by default.
        await client._send(
            "SetPathGrant",
            {
                "request": {
                    "repo": graph,
                    "principal": TEST_AGENT_ID,
                    "prefix": "",
                    "read": True,
                    "write": True,
                }
            },
        )

        seed_blob = await _store(client, "seed\n")
        seed = await _submit(
            client,
            _request(graph, branch, None, [_entry("seed.rs", "add", seed_blob)]),
            key=f"s-{stem}",
        )
        base_head = seed["branch_head"]

        # Two disjoint changesets submitted in parallel from one base: both
        # land, one extending the base and the other the first.
        a_blob = await _store(client, "a\n")
        b_blob = await _store(client, "b\n")
        receipts = await asyncio.gather(
            _submit(
                client,
                _request(graph, branch, base_head, [_entry("a.rs", "add", a_blob)]),
                key=f"a-{stem}",
            ),
            _submit(
                client,
                _request(graph, branch, base_head, [_entry("b.rs", "add", b_blob)]),
                key=f"b-{stem}",
            ),
        )
        r1, r2 = receipts
        assert r1["replayed"] is False
        assert r2["replayed"] is False
        winner, loser = (
            (r1, r2) if r1["changeset"]["parents"] == [base_head] else (r2, r1)
        )
        assert loser["changeset"]["parents"] == [winner["branch_head"]]
        tip = loser["branch_head"]

        # The tree at the tip holds both files beside the seed.
        tree = await client._send(
            "ReadTree",
            {
                "request": {
                    "repo": graph,
                    "branch": branch,
                    "rev": tip,
                    "prefix": "",
                    "depth": 0,
                }
            },
        )
        entries = {e["path"]: e["blob_digest"] for e in tree["entries"]}
        assert entries == {
            "seed.rs": seed_blob[0],
            "a.rs": a_blob[0],
            "b.rs": b_blob[0],
        }
        await client.tenants.delete(graph)
    finally:
        await client.close()


# spec: MEDULLA-SCM-R003.1
@pytest.mark.spec("MEDULLA-SCM-R003.1")
def test_disjoint_changesets_land_in_parallel():
    asyncio.run(_scenario(f"scm-disjoint-{uuid.uuid4().hex[:8]}"))
