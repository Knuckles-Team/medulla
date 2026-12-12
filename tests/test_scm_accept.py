"""MEDULLA-SCM-R003: path-set acceptance and rebase on the served accept path.

Two concurrent writers start from the same base on disjoint paths: both land,
the loser of the race extending the winner with no branch-wide lock. Two
writers on one path: the first lands, the second — still on the old base —
refuses SOURCE_CONFLICT naming the path, and the chain does not move.
"""

from __future__ import annotations

import asyncio
import os
import uuid

import pytest
from conftest import TEST_AGENT_ID, TEST_TENANT, request_context

from medulla.client import MedullaClient

MODE = 0o100644
BASE = "one\ntwo\nthree\nfour\nfive\n"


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
        "message": "change files\n\nSpec: MEDULLA-SCM-R003",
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
        branch = f"feature/accept-{stem}"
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

        # The shared base of every writer below: one added file.
        seed = await _submit(
            client,
            _request(
                graph,
                branch,
                None,
                [_entry("m.rs", "add", await _store(client, BASE))],
            ),
            key=f"base-{stem}",
        )
        base_head = seed["branch_head"]

        # Two concurrent writers on disjoint paths, both from the same base:
        # both land, the loser extending the winner as is.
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
        assert len({r1["branch_head"], r2["branch_head"]}) == 2
        winner, loser = (
            (r1, r2) if r1["changeset"]["parents"] == [base_head] else (r2, r1)
        )
        assert winner["replayed"] is False
        assert loser["replayed"] is False
        assert loser["changeset"]["parents"] == [winner["branch_head"]]
        assert sorted(r["changeset"]["changed_paths"][0]["path"] for r in receipts) == [
            "a.rs",
            "b.rs",
        ]

        # Two writers on one path from the same base: the first lands, the
        # second refuses the unclean overlap and the chain does not move.
        c_blob = await _store(client, BASE.replace("one", "ONE"))
        landed = await _submit(
            client,
            _request(graph, branch, base_head, [_entry("m.rs", "modify", c_blob)]),
            key=f"c-{stem}",
        )
        merged_head = landed["branch_head"]

        d_blob = await _store(client, BASE.replace("one", "UNO"))
        try:
            await _submit(
                client,
                _request(graph, branch, base_head, [_entry("m.rs", "modify", d_blob)]),
                key=f"d-{stem}",
            )
        except Exception as exc:
            text = str(exc)
            assert "SOURCE_CONFLICT" in text
            assert "m.rs" in text
        else:
            raise AssertionError("an overlapping edit unexpectedly merged")

        # The chain is unchanged behind the refusal: the landed head is a
        # valid base and a submission on it lands.
        probe = await _submit(
            client,
            _request(
                graph,
                branch,
                merged_head,
                [_entry("probe.rs", "add", await _store(client, "probe\n"))],
            ),
            key=f"p-{stem}",
        )
        assert probe["changeset"]["parents"] == [merged_head]
        await client.tenants.delete(graph)
    finally:
        await client.close()


# spec: MEDULLA-SCM-R003
@pytest.mark.spec("MEDULLA-SCM-R003")
def test_disjoint_writers_land_and_overlap_rebases_or_conflicts():
    asyncio.run(_scenario(f"scm-accept-{uuid.uuid4().hex[:8]}"))
