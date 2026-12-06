"""MEDULLA-SCM-R001: the content-addressed blob store behind SubmitChangeset.

Identical bytes store once: two uploads of the same bytes return one digest,
and two changesets land two versions of those bytes naming the one digest.
The digest readback equals the original bytes. Every blob refusal fires and
leaves the chain unchanged: a ref whose size is over the limit refuses
BLOB_TOO_LARGE before any read, an unknown digest refuses BLOB_NOT_FOUND,
and a declared size that differs from the stored length refuses
BLOB_DIGEST_MISMATCH.
"""

from __future__ import annotations

import asyncio
import os
import uuid

import pytest
from conftest import TEST_AGENT_ID, TEST_TENANT, request_context

from medulla.client import MedullaClient

MODE = 0o100644

#: The scheduler default of ``changeset_max_blob_bytes``; one byte over it is
#: the smallest oversized declaration a submitted ref can carry.
MAX_BLOB_BYTES = 134_217_728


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
        "message": "store blob\n\nSpec: MEDULLA-SCM-R001",
        "paths": paths,
        "trailers": None,
        "run_trace_id": None,
    }


async def _submit(client: MedullaClient, request: dict, *, key: str) -> dict:
    return await client._send(
        "SubmitChangeset", {"request": request}, idempotency_key=key
    )


async def _refusal(client: MedullaClient, request: dict, *, key: str) -> str:
    try:
        await _submit(client, request, key=key)
    except Exception as exc:
        return str(exc)
    raise AssertionError("SubmitChangeset unexpectedly succeeded")


async def _scenario(graph: str) -> None:
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
        timeout=30,
    )
    try:
        await client.tenants.create(graph, "Global")
        stem = uuid.uuid4().hex[:8]
        branch = f"feature/blob-{stem}"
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

        # Identical bytes store once: the two uploads return one digest.
        data = f"blob stored once {stem}\n".encode()
        digest = await client.blob.store(data)
        again = await client.blob.store(data)
        assert digest == again

        # Two versions of the identical bytes land through SubmitChangeset,
        # both records naming the one stored digest.
        one = await _submit(
            client,
            _request(
                graph, branch, None, [_entry("one.txt", "add", (digest, len(data)))]
            ),
            key=f"b1-{stem}",
        )
        assert one["replayed"] is False
        assert one["changeset"]["changed_paths"][0]["new_blob"] == digest
        head = one["branch_head"]
        two = await _submit(
            client,
            _request(
                graph, branch, head, [_entry("two.txt", "add", (again, len(data)))]
            ),
            key=f"b2-{stem}",
        )
        assert two["replayed"] is False
        assert two["changeset"]["changed_paths"][0]["new_blob"] == digest
        head = two["branch_head"]

        # The digest readback equals the original bytes.
        assert await client.blob.fetch(digest) == data

        # Every blob refusal fires, and the chain is unchanged behind them.
        assert "BLOB_TOO_LARGE" in await _refusal(
            client,
            _request(
                graph,
                branch,
                head,
                [_entry("big.txt", "add", (digest, MAX_BLOB_BYTES + 1))],
            ),
            key=f"r1-{stem}",
        )
        assert "BLOB_NOT_FOUND" in await _refusal(
            client,
            _request(
                graph,
                branch,
                head,
                [_entry("gone.txt", "add", ("f" * 64, len(data)))],
            ),
            key=f"r2-{stem}",
        )
        assert "BLOB_DIGEST_MISMATCH" in await _refusal(
            client,
            _request(
                graph,
                branch,
                head,
                [_entry("lied.txt", "add", (digest, len(data) + 1))],
            ),
            key=f"r3-{stem}",
        )
        # The refusals stored nothing and moved nothing: head is a valid base.
        landed = await _submit(
            client,
            _request(
                graph, branch, head, [_entry("three.txt", "add", (digest, len(data)))]
            ),
            key=f"b3-{stem}",
        )
        assert landed["changeset"]["parents"] == [head]
        await client.tenants.delete(graph)
    finally:
        await client.close()


# spec: MEDULLA-SCM-R001
@pytest.mark.spec("MEDULLA-SCM-R001")
def test_blob_stored_once_and_read_by_digest():
    asyncio.run(_scenario(f"scm-blob-{uuid.uuid4().hex[:8]}"))
