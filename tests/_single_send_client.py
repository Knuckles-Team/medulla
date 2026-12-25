"""Calls of one client process that sends each call once.

usage: python _single_send_client.py <settings as JSON> <action>...

An action is ``rows:<n>``, ``add:<id>``, ``count`` or ``evict``. The output is one JSON
list with an entry for each action: how often it was sent, and its value or refusal. The
file imports only ``medulla`` and the standard library, so it also runs with the client
of an earlier release. Only ``evict`` is asked again.
"""

from __future__ import annotations

import asyncio
import json
import sys
from typing import Any

import medulla.client

client_module: Any = medulla.client


async def _act(client: Any, action: str) -> Any:
    name, _, value = action.partition(":")
    if name == "rows":
        operations = [
            {"op": "add_node", "id": f"n{i}", "properties": {"type": "Row"}}
            for i in range(int(value))
        ]
        for start in range(0, len(operations), 500):
            await client.lifecycle.batch_update(operations[start : start + 500])
        return None
    if name == "add":
        await client.nodes.add(value, {"type": "Row"})
        return None
    if name == "count":
        return await client.nodes.count()
    if name == "evict":
        # A graph that a worker of the engine uses at this moment stays in memory, and
        # the answer is 0. So the client asks until nobody uses it.
        for _again in range(200):
            left = await client.lifecycle.evict_lru(1)
            if left:
                return left
            await asyncio.sleep(0.05)
        return 0
    raise ValueError(action)


async def _run(settings: dict[str, Any], actions: list[str]) -> list[dict[str, Any]]:
    client: Any = await client_module.MedullaClient.connect(**settings)
    roundtrip = client._roundtrip
    sent = 0

    async def counted(*args: Any, **kwargs: Any) -> Any:
        nonlocal sent
        sent += 1
        return await roundtrip(*args, **kwargs)

    client._roundtrip = counted
    answers = []
    try:
        for action in actions:
            sent = 0
            answer: dict[str, Any] = {"action": action}
            try:
                answer["value"] = await _act(client, action)
            except client_module.EngineResponseError as refused:
                answer["refused"] = str(refused)
            answer["sent"] = sent
            answers.append(answer)
    finally:
        await client.close()
    return answers


if __name__ == "__main__":
    # The client of an earlier release has no such pauses and never repeats a call.
    if hasattr(client_module, "_opening_pauses"):
        client_module._opening_pauses = lambda _end: iter(())
    print(json.dumps(asyncio.run(_run(json.loads(sys.argv[1]), sys.argv[2:]))))
