"""A merge into main carries the source's changesets (MEDULLA-BRANCH-MERGE-R007).

L4: through the running engine, a changeset that lands on main is reachable there.
A merge of a branch whose changesets main lacks fast-forwards main's chain. When main
also moved, the merge refuses a spec row both sides edited
(`REQUIREMENT_EDIT_CONFLICT`) before it commits, joins distinct rows, and `ReadTree`
on main reads the merged tree through the two-parent commit. A native changeset between
two git imports does not move the git cursor: the incremental import extends the last
imported commit (MEDULLA-SCM-R010).
"""

from __future__ import annotations

import os
import subprocess
import uuid
from pathlib import Path

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_TENANT,
    register_commons_agents,
    request_context,
)

from medulla.client import MedullaClient

TABLE = "| `D-R1` | one |\n\nrows are separate paragraphs\n\n| `D-R2` | two |\n"
SAME_ROW = "| `D-R1` | uno |\n\nrows are separate paragraphs\n\n| `D-R2` | two |\n"
OTHER_ROW = "| `D-R1` | one |\n\nrows are separate paragraphs\n\n| `D-R3` | three |\n"
SPEC = "specs/demo/requirements.md"


async def _connect(agent: str | None = None) -> MedullaClient:
    context = (
        request_context(agent_id=agent, principal=agent) if agent else request_context()
    )
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=context,
        timeout=60,
    )


async def _grant(client: MedullaClient, graph: str, principal: str) -> None:
    await client._send(
        "SetPathGrant",
        {
            "request": {
                "repo": graph,
                "principal": principal,
                "prefix": "",
                "read": True,
                "write": True,
            }
        },
    )


async def _submit(
    client: MedullaClient,
    graph: str,
    branch: str,
    files: dict[str, str],
    key: str,
    base_head: str | None = None,
    op: str = "add",
) -> dict:
    paths = []
    for path, text in files.items():
        data = text.encode()
        digest = await client.blob.store(data)
        paths.append(
            {
                "path": path,
                "op": op,
                "blob": {"digest": digest, "size": len(data)},
                "mode": 0o100644,
                "renamed_from": None,
            }
        )
    return await client._send(
        "SubmitChangeset",
        {
            "request": {
                "repo": graph,
                "branch": branch,
                "base_head": base_head,
                "message": f"feat: {key}\n\nSpec: MEDULLA-SDLC-R015.4",
                "paths": paths,
                "trailers": None,
                "run_trace_id": None,
            }
        },
        idempotency_key=f"{graph}-{key}",
    )


async def _branch(client: MedullaClient, graph: str, name: str) -> None:
    await client._send(
        "CreateBranch", {"tenant": TEST_TENANT, "graph": graph, "name": name}
    )


async def _merge(client: MedullaClient, graph: str, source: str) -> dict:
    return await client._send(
        "BranchMerge",
        {"tenant": TEST_TENANT, "graph": graph, "source": source, "target": "main"},
    )


async def _tree(client: MedullaClient, graph: str, rev: str) -> dict[str, str]:
    tree = await client._send(
        "ReadTree",
        {
            "request": {
                "repo": graph,
                "branch": "main",
                "rev": rev,
                "prefix": "",
                "depth": 0,
            }
        },
    )
    return {entry["path"]: entry["blob_digest"] for entry in tree["entries"]}


@pytest.mark.spec("MEDULLA-BRANCH-MERGE-R007")
@pytest.mark.asyncio
async def test_main_chain_fast_forwards_then_merges_both_moved_sides(
    start_medulla_server,
) -> None:
    graph = f"trunk-landing-{uuid.uuid4().hex[:8]}"
    person = f"person-{uuid.uuid4().hex[:8]}"
    register_commons_agents(person, graph=graph)
    admin = await _connect()
    editor = None
    try:
        await admin.tenants.create(graph, "Global")
        await _grant(admin, graph, person)
        editor = await _connect(person)

        # main has no chain until a branch lands on it; the first landing fast-forwards.
        for name in ("feature/a", "feature/b", "feature/c"):
            await _branch(editor, graph, name)
        first = await _submit(
            editor, graph, "feature/a", {SPEC: TABLE, "src/a.py": "a\n"}, "a"
        )
        landed = await _merge(editor, graph, "feature/a")
        assert landed["outcome"] == "fast_forward"
        assert set(await _tree(editor, graph, first["branch_head"])) == {
            SPEC,
            "src/a.py",
        }
        # The same branch again adds nothing.
        assert (await _merge(editor, graph, "feature/a"))["outcome"] == "up_to_date"

        # Main moved: a row both sides edited refuses before anything commits.
        await _submit(editor, graph, "feature/b", {SPEC: SAME_ROW}, "same-row")
        with pytest.raises(Exception, match="REQUIREMENT_EDIT_CONFLICT"):
            await _merge(editor, graph, "feature/b")

        # Distinct rows join: a two-parent merge whose tree holds both sides' files.
        await _submit(
            editor, graph, "feature/c", {SPEC: OTHER_ROW, "src/c.py": "c\n"}, "c"
        )
        merged = await _merge(editor, graph, "feature/c")
        assert merged["outcome"] == "merged"
        tree = await _tree(editor, graph, merged["commit"]["id"])
        assert set(tree) == {SPEC, "src/a.py", "src/c.py"}
    finally:
        if editor is not None:
            await editor.close()
        await admin.tenants.delete(graph)
        await admin.close()


def _git(cwd: Path, *args: str, n: int = 0, stdin: bytes | None = None) -> bytes:
    env = {
        **os.environ,
        "GIT_AUTHOR_NAME": "A",
        "GIT_AUTHOR_EMAIL": "a@example.invalid",
        "GIT_COMMITTER_NAME": "A",
        "GIT_COMMITTER_EMAIL": "a@example.invalid",
        "GIT_AUTHOR_DATE": f"{1_700_000_000 + n * 60} +0000",
        "GIT_COMMITTER_DATE": f"{1_700_000_000 + n * 60} +0000",
    }
    return subprocess.run(
        ["git", *args], cwd=cwd, input=stdin, env=env, check=True, capture_output=True
    ).stdout


async def _import(client, graph, branch, root: Path, head: str, have=None) -> dict:
    revs = f"{head}\n" + (f"^{have}\n" if have else "")
    pack = _git(root, "pack-objects", "--revs", "--stdout", stdin=revs.encode())
    return await client._send(
        "ImportGitHistory",
        {
            "request": {
                "repo": graph,
                "branch": branch,
                "pack_digest": await client.blob.store(pack),
                "head": head,
                "object_format": "sha1",
            }
        },
    )


@pytest.mark.spec("MEDULLA-SCM-R010")
@pytest.mark.asyncio
async def test_incremental_import_extends_the_last_imported_commit_past_a_native_one(
    start_medulla_server, tmp_path
) -> None:
    graph = f"git-cursor-{uuid.uuid4().hex[:8]}"
    client = await _connect()
    try:
        await client.tenants.create(graph, "Global")
        await _grant(client, graph, TEST_AGENT_ID)
        await _branch(client, graph, "repo")
        root = tmp_path / "repo"
        root.mkdir()
        _git(root, "init", "-q", "-b", "main")
        (root / "src").mkdir()
        (root / "src" / "demo.py").write_text("one\n")
        _git(root, "add", ".")
        _git(root, "commit", "-q", "-m", "chore: one", n=1)
        (root / "src" / "demo.py").write_text("two\n")
        _git(root, "commit", "-q", "-a", "-m", "chore: two", n=2)
        first_commit = _git(root, "rev-parse", "HEAD~1").decode().strip()
        second = _git(root, "rev-parse", "HEAD").decode().strip()
        first = await _import(client, graph, "repo", root, second)
        assert first["imported"] == 2

        # A native changeset becomes the branch head.
        native = await _submit(
            client,
            graph,
            "repo",
            {"notes/native.txt": "n\n"},
            "native",
            base_head=first["branch_head"],
        )
        assert native["branch_head"] != first["branch_head"]

        # The next git commit imports from the last imported commit, not the head. The
        # pack holds that commit: the oldest new commit is diffed against it.
        (root / "src" / "demo.py").write_text("three\n")
        _git(root, "commit", "-q", "-a", "-m", "chore: three", n=3)
        third = _git(root, "rev-parse", "HEAD").decode().strip()
        again = await _import(client, graph, "repo", root, third, have=first_commit)
        assert again["imported"] == 1
    finally:
        await client.tenants.delete(graph)
        await client.close()
