"""MEDULLA-CONTRACT-R049.1: a call waits for a graph the engine is still opening."""

from __future__ import annotations

import asyncio
import json
import time
from collections.abc import Callable
from pathlib import Path
from typing import Any

import msgpack
import pytest

import medulla.client as client_module
from medulla.client import EngineResponseError, MedullaClient

try:
    from conftest import request_context
except ModuleNotFoundError:  # package-root import
    from tests.conftest import request_context

pytestmark = [
    pytest.mark.no_engine,
    pytest.mark.spec("MEDULLA-CONTRACT-R049.1"),
]

OPENING = {
    "error": "PARTIAL_MATERIALIZATION",
    "error_detail": "graph 'large' is still opening; retry",
}


def _call(
    path: Path,
    answers: list[dict[str, Any]],
    call: Callable[[MedullaClient], Any],
    timeout: float = 20.0,
) -> tuple[Any, list[dict[str, Any]]]:
    """The outcome of ``call`` against a server with ``answers``, and what it received.

    The last answer is given again to every later request.
    """
    received: list[dict[str, Any]] = []

    async def serve(reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        try:
            while True:
                size = int.from_bytes(await reader.readexactly(4), "big")
                request = msgpack.unpackb(await reader.readexactly(size), raw=False)
                answer = answers[min(len(received), len(answers) - 1)]
                received.append(request)
                frame = msgpack.packb({"id": request["id"], **answer})
                writer.write(len(frame).to_bytes(4, "big") + frame)
                await writer.drain()
        except (asyncio.IncompleteReadError, ConnectionError):
            pass
        finally:
            writer.close()

    async def run() -> Any:
        server = await asyncio.start_unix_server(serve, str(path))
        client = await MedullaClient.connect(
            socket_path=str(path),
            graph_name="large",
            auth_secret="synthetic-test-secret",
            verified_context=request_context(),
            timeout=timeout,
        )
        try:
            return await call(client)
        except EngineResponseError as refused:
            return refused
        finally:
            await client.close()
            server.close()

    return asyncio.run(run()), received


def _envelope(request: dict[str, Any]) -> dict[str, Any]:
    return json.loads(bytes.fromhex(request["auth_token"].removeprefix("eg2.")))


@pytest.mark.parametrize("key", [None, "the-callers-key"])
def test_a_call_waits_until_its_graph_is_open(tmp_path: Path, key: str | None) -> None:
    result, received = _call(
        tmp_path / "engine",
        [OPENING, OPENING, {"result": 7}],
        lambda client: client._send("NodeCount", idempotency_key=key),
    )
    assert result == 7
    assert len(received) == 3
    assert len({request["id"] for request in received}) == 1
    sent = [_envelope(request) for request in received]
    assert len({envelope["idempotency_key"] for envelope in sent}) == 1
    if key is not None:
        assert sent[0]["idempotency_key"] == key
    # Each repeat is signed anew; the engine takes one signature once.
    assert len({envelope["nonce"] for envelope in sent}) == 3


def test_a_call_does_not_wait_for_ever(tmp_path: Path, monkeypatch) -> None:
    def ask(client: MedullaClient) -> Any:
        return client._send("NodeCount")

    start = time.monotonic()
    own_limit, received = _call(tmp_path / "own", [OPENING], ask, timeout=0.4)
    assert len(received) > 1
    monkeypatch.setattr(client_module, "_OPENING_WAIT_LIMIT", 0.4)
    longest, _ = _call(tmp_path / "longest", [OPENING], ask)
    assert time.monotonic() - start < 10
    for refused in (own_limit, longest):
        assert isinstance(refused, EngineResponseError)
        assert refused.code == OPENING["error"]
        assert refused.detail == OPENING["error_detail"]
        assert "'large'" in "".join(refused.__notes__)


@pytest.mark.parametrize(
    "answer",
    [
        {"error": "GRAPH_UNREADABLE", "error_detail": "graph 'large'"},
        {**OPENING, "error_detail": '{"phase":"failed","retryable":false}'},
        {"error": "TXN_CONFLICT"},
    ],
)
def test_a_final_refusal_is_not_repeated(
    tmp_path: Path, answer: dict[str, Any]
) -> None:
    refused, received = _call(
        tmp_path / "engine", [answer], lambda client: client._send("NodeCount")
    )
    assert isinstance(refused, EngineResponseError)
    assert refused.code == answer["error"]
    assert len(received) == 1
