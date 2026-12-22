"""MEDULLA-DURABLE-KERNEL-R925 served proof: two writes of one tenant do not refuse
each other."""

from __future__ import annotations

import asyncio
import os
from collections.abc import AsyncIterator

import pytest
import pytest_asyncio
from conftest import request_context

WRITERS = 8
CHUNK = 1024


@pytest_asyncio.fixture
async def writers(start_medulla_server) -> AsyncIterator[list]:
    from medulla.client import MedullaClient

    clients = [
        await MedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            verified_context=request_context(),
        )
        for _ in range(WRITERS)
    ]
    try:
        yield clients
    finally:
        for client in clients:
            await client.close()


async def _upload_all(writers: list, contents: list[bytes]) -> list[str]:
    digests = await asyncio.gather(
        *(
            client.blob.store(content, chunk_size=CHUNK)
            for client, content in zip(writers, contents, strict=True)
        )
    )
    for digest, content in zip(digests, contents, strict=True):
        assert await writers[0].blob.fetch(digest) == content
    return digests


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R925")
@pytest.mark.asyncio
async def test_parallel_uploads_of_different_content_all_succeed(writers) -> None:
    contents = [bytes([index]) * (CHUNK * 8) for index in range(WRITERS)]
    assert len(set(await _upload_all(writers, contents))) == WRITERS


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R925")
@pytest.mark.asyncio
async def test_parallel_uploads_of_the_same_content_all_succeed(writers) -> None:
    contents = [b"r925-same" * CHUNK] * WRITERS
    assert len(set(await _upload_all(writers, contents))) == 1


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R925")
@pytest.mark.asyncio
async def test_two_swaps_of_one_key_have_exactly_one_winner(writers) -> None:
    async def swap(client, round_: int, value: bytes) -> dict:
        return await client._send(
            "KvCas",
            {
                "namespace": "r925",
                "key": f"key-{round_}",
                "expected_version": 0,
                "new": value,
            },
        )

    # Several rounds, so the two writers overlap in at least one.
    for round_ in range(32):
        answers = await asyncio.gather(
            swap(writers[0], round_, b"first"), swap(writers[1], round_, b"second")
        )
        assert sorted(answer["swapped"] for answer in answers) == [False, True]
