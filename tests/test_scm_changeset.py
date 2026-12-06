"""MEDULLA-SCM-R002: the served ``SubmitChangeset`` method.

A three-file repository lands as one changeset; changing two files lands one
more changeset with exactly two path entries whose ``old_blob`` values come
from the first parent. The chain grows by one commit per accepted changeset, a
replay under the same idempotency key returns the original record, and every
refusal leaves the chain unchanged.
"""

from __future__ import annotations

import asyncio
import os
import shutil
import subprocess
import uuid
from pathlib import Path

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
        "message": "change files\n\nSpec: MEDULLA-SCM-R002",
        "paths": paths,
        "trailers": None,
        "run_trace_id": None,
    }


async def _submit(client: MedullaClient, request: dict, *, key: str):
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
        branch = f"feature/scm-{stem}"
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

        files = {
            name: f"{name} v1 {stem}".encode() for name in ("a.rs", "b.rs", "c.rs")
        }
        digests = {n: (await client.blob.store(b), len(b)) for n, b in files.items()}
        first = await _submit(
            client,
            _request(
                graph,
                branch,
                None,
                [_entry(n, "add", digests[n]) for n in files],
            ),
            key=f"s1-{stem}",
        )
        assert first["replayed"] is False
        assert len(first["changeset"]["changed_paths"]) == 3
        assert first["changeset"]["trailers"]["spec_ids"] == ["MEDULLA-SCM-R002"]
        head = first["branch_head"]

        # Change two of the three files: one changeset, two path entries.
        new_a = f"a.rs v2 {stem}".encode()
        a2 = (await client.blob.store(new_a), len(new_a))
        second = await _submit(
            client,
            _request(
                graph,
                branch,
                head,
                [_entry("a.rs", "modify", a2), _entry("c.rs", "delete", None)],
            ),
            key=f"s2-{stem}",
        )
        record = second["changeset"]
        assert [p["path"] for p in record["changed_paths"]] == ["a.rs", "c.rs"]
        assert record["changed_paths"][0]["old_blob"] == digests["a.rs"][0]
        assert record["changed_paths"][0]["new_blob"] == a2[0]
        assert record["changed_paths"][1]["old_blob"] == digests["c.rs"][0]
        assert record["changed_paths"][1]["new_blob"] is None
        assert record["parents"] == [head]
        assert record["author_principal"]
        assert second["branch_head"] != head

        # A replay under the same key returns the original record.
        again = await _submit(
            client,
            _request(
                graph,
                branch,
                head,
                [_entry("a.rs", "modify", a2), _entry("c.rs", "delete", None)],
            ),
            key=f"s2-{stem}",
        )
        assert again["replayed"] is True
        assert again["changeset"] == record
        assert again["branch_head"] == second["branch_head"]

        # Refusals leave the chain unchanged.
        tip = second["branch_head"]
        missing = ("f" * 64, 3)
        assert "CHANGESET_EMPTY" in await _refusal(
            client, _request(graph, branch, tip, []), key=f"r1-{stem}"
        )
        assert "CHANGESET_INVALID" in await _refusal(
            client,
            _request(graph, branch, tip, [_entry("d.rs", "delete", a2)]),
            key=f"r2-{stem}",
        )
        assert "BLOB_NOT_FOUND" in await _refusal(
            client,
            _request(graph, branch, tip, [_entry("d.rs", "add", missing)]),
            key=f"r3-{stem}",
        )
        assert "CHANGESET_PARENT_NOT_ON_BRANCH" in await _refusal(
            client,
            _request(graph, branch, "e" * 64, [_entry("d.rs", "add", a2)]),
            key=f"r4-{stem}",
        )
        # The chain still ends at the second changeset: its head is a valid base.
        third = await _submit(
            client,
            _request(graph, branch, tip, [_entry("d.rs", "add", a2)]),
            key=f"s3-{stem}",
        )
        assert third["changeset"]["parents"] == [tip]
        await client.tenants.delete(graph)
    finally:
        await client.close()


# spec: MEDULLA-SCM-R002
@pytest.mark.spec("MEDULLA-SCM-R002")
def test_changeset_stores_only_changed_paths():
    asyncio.run(_scenario(f"scm-changeset-{uuid.uuid4().hex[:8]}"))


_GIT_ENV = {
    "GIT_AUTHOR_NAME": "A",
    "GIT_AUTHOR_EMAIL": "a@example.invalid",
    "GIT_COMMITTER_NAME": "A",
    "GIT_COMMITTER_EMAIL": "a@example.invalid",
}


def _git(cwd: Path, *args: str, stdin: bytes | None = None, n: int = 0) -> bytes:
    env = {
        **os.environ,
        **_GIT_ENV,
        "GIT_AUTHOR_DATE": f"{1_700_000_000 + n * 60} +0000",
        "GIT_COMMITTER_DATE": f"{1_700_000_000 + n * 60} +0000",
    }
    return subprocess.run(
        ["git", *args], cwd=cwd, input=stdin, env=env, check=True, capture_output=True
    ).stdout


async def _trailers_scenario(graph: str, workdir: Path) -> None:
    repo = workdir / "origin"
    repo.mkdir()
    _git(repo, "init", "-q", "-b", "main")
    (repo / "a.txt").write_text("one\n")
    _git(repo, "add", ".")
    # One commit whose last paragraph carries all three trailer kinds.
    message = (
        "feat: x\n\nbody\n\n"
        "Spec: MEDULLA-SCM-R002.1\n"
        "Fixes: DEF-7\n"
        "Spec-Withdraw: MEDULLA-SCM-R015.1 (replaced by the gate projection)"
    )
    _git(repo, "commit", "-q", "-m", message, n=1)
    head = _git(repo, "rev-parse", "HEAD").decode().strip()
    pack = _git(repo, "pack-objects", "--revs", "--stdout", stdin=f"{head}\n".encode())

    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
        timeout=60,
    )
    try:
        await client.tenants.create(graph, "Global")
        branch = f"feature/trailers-{uuid.uuid4().hex[:8]}"
        await client._send(
            "CreateBranch", {"tenant": TEST_TENANT, "graph": graph, "name": branch}
        )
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
        pack_digest = await client.blob.store(pack)
        imported = await client._send(
            "ImportGitHistory",
            {
                "request": {
                    "repo": graph,
                    "branch": branch,
                    "pack_digest": pack_digest,
                    "head": head,
                    "object_format": "sha1",
                }
            },
        )
        assert imported["imported"] == 1
        assert imported["skipped"] == 0

        exported = await client._send(
            "GitExportPack",
            {
                "request": {
                    "repo": graph,
                    "branch": branch,
                    "wants": [head],
                    "haves": [],
                }
            },
        )
        assert exported["object_format"] == "sha1"
        pack_bytes = await client.blob.fetch(
            exported["pack_ref"].removeprefix("cas:sha256:")
        )
        clone = workdir / "clone.git"
        clone.mkdir()
        _git(clone, "init", "-q", "--bare")
        _git(clone, "index-pack", "--stdin", stdin=pack_bytes)
        _git(clone, "update-ref", "refs/heads/main", head)
        # The exported commit carries the original id: the message with its
        # three trailer kinds round-tripped byte for byte through the store.
        assert _git(clone, "rev-parse", "refs/heads/main").decode().strip() == head
        body = _git(clone, "cat-file", "commit", "refs/heads/main").decode()
        assert "Spec: MEDULLA-SCM-R002.1" in body
        assert "Fixes: DEF-7" in body
        assert (
            "Spec-Withdraw: MEDULLA-SCM-R015.1 (replaced by the gate projection)"
            in body
        )
        await client.tenants.delete(graph)
    finally:
        await client.close()


# spec: MEDULLA-SCM-R002.1
@pytest.mark.spec("MEDULLA-SCM-R002.1")
@pytest.mark.skipif(shutil.which("git") is None, reason="needs a git client")
def test_trailers_round_trip_through_git(tmp_path: Path):
    asyncio.run(_trailers_scenario(f"scm-trailers-{uuid.uuid4().hex[:8]}", tmp_path))
