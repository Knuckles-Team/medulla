"""MEDULLA-CONTRACT-R108 served proof: a write that loses a race says so."""

from __future__ import annotations

import asyncio
import os

import pytest
from conftest import request_context

WRITERS = 8
NAMESPACE = "r108"
KEY = "one-key"


@pytest.mark.spec("MEDULLA-CONTRACT-R108")
@pytest.mark.asyncio
async def test_simultaneous_writes_of_one_key_never_answer_internal(
    start_medulla_server,
) -> None:
    from medulla.client import EngineResponseError, MedullaClient

    clients = [
        await MedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            verified_context=request_context(),
        )
        for _ in range(WRITERS)
    ]
    try:
        answers = await asyncio.gather(
            *(
                client._send(
                    "KvCas",
                    {
                        "namespace": NAMESPACE,
                        "key": KEY,
                        "expected_version": 0,
                        "new": b"writer-%d" % index,
                    },
                )
                for index, client in enumerate(clients)
            ),
            return_exceptions=True,
        )
    finally:
        for client in clients:
            await client.close()

    applied = []
    for answer in answers:
        if isinstance(answer, BaseException):
            assert isinstance(answer, EngineResponseError), repr(answer)
            assert answer.code == "WRITE_CONFLICT", repr(answer)
        elif answer["swapped"]:
            applied.append(answer)
        else:
            # Refused by version only: the row is no longer absent.
            assert answer["version"] != 0, answer
    assert len(applied) == 1, answers
