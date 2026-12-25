"""MEDULLA-IDENTITY-R779.3: a method on a branch asks the right to its graph.

The owner fills a branch with rows, files and commits. A second person of the same
tenant has no share in the graph. Every method on the branch refuses that person with
the words it uses for a graph nobody created, also when the person holds a grant on
every path of the repository. Once the person holds a share, the grant narrows it.
"""

from __future__ import annotations

import asyncio
import os
import uuid

import msgpack
import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_TENANT,
    register_commons_agents,
    request_context,
)

from medulla.client import MedullaClient

MODE = 0o100644
SECRET = "the owner alone reads this"
ZERO = "0" * 64


def _doc(text: str) -> bytes:
    return msgpack.packb({"type": "Doc", "text": text})


def _branch(graph: str, **fields) -> dict:
    return {"tenant": TEST_TENANT, "graph": graph, **fields}


def _source(graph: str, **fields) -> dict:
    return {"request": {"repo": graph, **fields}}


async def _client(agent_id: str) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(agent_id=agent_id),
        timeout=30,
    )


def _grant(graph: str, principal: str, read: bool, write: bool) -> dict:
    return _source(graph, principal=principal, prefix="", read=read, write=write)


def _add(node_id: str, text: str) -> dict:
    return {
        "method": "AddNode",
        "params": {"node_id": node_id, "properties_msgpack": _doc(text)},
    }


def _changeset(graph: str, branch: str, base: str | None, digest: str, size: int):
    return _source(
        graph,
        branch=branch,
        base_head=base,
        message="add a file\n\nSpec: MEDULLA-IDENTITY-R779.3",
        paths=[
            {
                "path": "a.txt",
                "op": "add",
                "blob": {"digest": digest, "size": size},
                "mode": MODE,
                "renamed_from": None,
            }
        ],
        trailers=None,
        run_trace_id=None,
    )


async def _fill(owner: MedullaClient, graph: str) -> dict:
    """A branch with one row and one with one file; what a request about them needs."""
    await owner.tenants.create(graph, "Global")
    for name in ("rows", "files"):
        await owner._send("CreateBranch", _branch(graph, name=name))
    row = await owner._send(
        "BranchWrite",
        _branch(graph, branch="rows", mutation=_add("secret-node", SECRET)),
        idempotency_key=f"row-{graph}",
    )
    await owner._send("SetPathGrant", _grant(graph, TEST_AGENT_ID, True, True))
    data = SECRET.encode()
    digest = await owner.blob.store(data)
    file = await owner._send(
        "SubmitChangeset",
        _changeset(graph, "files", None, digest, len(data)),
        idempotency_key=f"file-{graph}",
    )
    return {
        "version": row["commit"]["engine_version"],
        "head": file["branch_head"],
        "changeset": file["changeset"]["id"],
        "blob": digest,
        "size": len(data),
    }


def _reads(graph: str, at: dict) -> dict[str, dict]:
    files = {"branch": "files", "rev": at["head"]}
    return {
        "BranchReadAt": _branch(graph, branch="rows", engine_version=at["version"]),
        "BranchDiff": _branch(graph, branch="rows"),
        "ReadTree": _source(graph, **files, prefix="", depth=0),
        "ReadPathHistory": _source(graph, **files, path="a.txt"),
        "ReadBlame": _source(graph, **files, path="a.txt"),
        "GitExportPack": _source(graph, branch="files", wants=[ZERO[:40]]),
        "GitRefsList": _source(graph),
        "BisectStep": _source(graph, branch="files", gate_id="test", bad=at["head"]),
    }


def _writes(graph: str, at: dict) -> dict[str, dict]:
    changeset = _changeset(graph, "files", at["head"], at["blob"], at["size"])
    return {
        "CreateBranch": _branch(graph, name="theirs"),
        "BranchWrite": _branch(graph, branch="rows", mutation=_add("n", "theirs")),
        "BranchMerge": _branch(graph, source="rows", target="main"),
        "SubmitChangeset": changeset,
        "RevertChangeset": _source(graph, branch="files", changeset=at["changeset"]),
        "SubmitSymbolEdit": _source(
            graph,
            branch="files",
            base_rev=at["head"],
            ops=[],
            message="edit",
            run_trace_id="r",
        ),
        "ImportGitHistory": _source(
            graph,
            branch="files",
            pack_digest=at["blob"],
            head=ZERO[:40],
            object_format="sha1",
        ),
    }


async def _answer(client: MedullaClient, method: str, params: dict) -> str:
    try:
        return f"ANSWERED {await client._send(method, params)!r}"
    except Exception as exc:
        return str(exc)


async def _answers(client: MedullaClient, graph: str, at: dict) -> dict[str, str]:
    """What each method says about `graph`, without the name of the graph."""
    requests = {**_reads(graph, at), **_writes(graph, at)}
    return {
        method: (await _answer(client, method, params)).replace(graph, "<graph>")
        for method, params in requests.items()
    }


async def _stranger_scenario(stem: str) -> None:
    graph, stranger_id = f"right-{stem}", f"service:stranger-{stem}"
    await asyncio.to_thread(register_commons_agents, stranger_id)
    owner, stranger = await _client(TEST_AGENT_ID), await _client(stranger_id)
    try:
        at = await _fill(owner, graph)
        absent = await _answers(stranger, f"none-{stem}", at)
        without_grant = await _answers(stranger, graph, at)
        await owner._send("SetPathGrant", _grant(graph, stranger_id, True, True))
        with_grant = await _answers(stranger, graph, at)
        for method, said in absent.items():
            print(f"{method}\n  absent {said}\n  none   {without_grant[method]}")
            print(f"  grant  {with_grant[method]}")
        for answers in (absent, without_grant, with_grant):
            told = {m: a for m, a in answers.items() if "ACCESS_DENIED" not in a}
            assert told == {}, "a person without a share is answered"
        assert without_grant == absent, "the refusal tells that the graph exists"
        assert with_grant == absent, "a grant on paths stands in for the share"
        # Nothing of the refused writes is there.
        refs = await owner._send("BranchDiff", _branch(graph, branch="rows"))
        assert len(refs["commits"]) == 1
        unknown = await _answer(owner, "BranchDiff", _branch(graph, branch="theirs"))
        assert "BRANCH_UNKNOWN" in unknown
        await owner.tenants.delete(graph)
    finally:
        await stranger.close()
        await owner.close()


# spec: MEDULLA-IDENTITY-R779.3
@pytest.mark.spec("MEDULLA-IDENTITY-R779.3")
def test_a_branch_answers_nobody_without_a_share_in_its_graph():
    asyncio.run(_stranger_scenario(uuid.uuid4().hex[:8]))


async def _member_scenario(stem: str) -> None:
    graph, member_id = f"share-{stem}", f"service:member-{stem}"
    owner = await _client(TEST_AGENT_ID)
    member: MedullaClient | None = None
    try:
        at = await _fill(owner, graph)
        await asyncio.to_thread(register_commons_agents, member_id, graph=graph)
        member = await _client(member_id)
        diff = await member._send("BranchDiff", _branch(graph, branch="rows"))
        assert len(diff["commits"]) == 1
        # A share without a grant reads no path; the grant narrows the share.
        read_blame = _reads(graph, at)["ReadBlame"]
        assert "PATH_READ_DENIED" in await _answer(member, "ReadBlame", read_blame)
        await owner._send("SetPathGrant", _grant(graph, member_id, True, False))
        assert (await member._send("ReadBlame", read_blame))["runs"]
        refused = await _answer(
            member, "SubmitChangeset", _writes(graph, at)["SubmitChangeset"]
        )
        assert "PATH_WRITE_DENIED" in refused
        await owner.tenants.delete(graph)
    finally:
        if member is not None:
            await member.close()
        await owner.close()


# spec: MEDULLA-IDENTITY-R779.3
@pytest.mark.spec("MEDULLA-IDENTITY-R779.3")
def test_a_path_grant_narrows_a_share():
    asyncio.run(_member_scenario(uuid.uuid4().hex[:8]))


async def _self_grant_scenario(stem: str) -> None:
    """Neither a stranger nor a member with every right to the graph grants a path."""
    graph, stranger_id = f"grant-{stem}", f"service:stranger-{stem}"
    member_id = f"service:member-{stem}"
    await asyncio.to_thread(register_commons_agents, stranger_id)
    owner, stranger = await _client(TEST_AGENT_ID), await _client(stranger_id)
    member: MedullaClient | None = None
    try:
        at = await _fill(owner, graph)
        await asyncio.to_thread(register_commons_agents, member_id, graph=graph)
        member = await _client(member_id)
        read_tree = _reads(graph, at)["ReadTree"]
        for client, principal in ((stranger, stranger_id), (member, member_id)):
            refused = await _answer(
                client, "SetPathGrant", _grant(graph, principal, True, True)
            )
            assert "ACCESS_DENIED" in refused, refused
            listed = await owner._send(
                "ListPathGrants", _source(graph, principal=principal)
            )
            assert listed["grants"] == []
            told = await _answer(client, "ReadTree", read_tree)
            assert at["blob"] not in told, told
        # A person cannot take a grant of another away either.
        refused = await _answer(
            member, "SetPathGrant", _grant(graph, TEST_AGENT_ID, False, False)
        )
        assert "ACCESS_DENIED" in refused, refused
        assert at["blob"] in repr(await owner._send("ReadTree", read_tree))
        # A grant to somebody without a share is not even listed to that person.
        await owner._send("SetPathGrant", _grant(graph, stranger_id, True, True))
        listing = {"request": {"principal": stranger_id}}
        assert (await stranger._send("ListPathGrants", listing))["grants"] == []
        assert len((await owner._send("ListPathGrants", listing))["grants"]) == 1
        await owner.tenants.delete(graph)
    finally:
        for opened in (member, stranger, owner):
            if opened is not None:
                await opened.close()


# spec: MEDULLA-SCM-R007.2
@pytest.mark.spec("MEDULLA-SCM-R007.2")
def test_nobody_grants_paths_without_the_right_to_share_the_graph():
    asyncio.run(_self_grant_scenario(uuid.uuid4().hex[:8]))
