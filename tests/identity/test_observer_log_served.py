"""MEDULLA-IDENTITY-R023.16: the served tenant observer event log.

``ObserverAppend`` adds one event to the verified caller tenant's log and
``ObserverList`` reads it back ascending by sequence. One tenant never lists
another's events, a secret-named attribute key refuses, and a caller without
``events:read`` is refused at the dispatch chokepoint.
"""

from __future__ import annotations

import os

import pytest
from conftest import request_context, tenant_request_context

from medulla.client import MedullaClient


async def _connect(context: dict[str, object]) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=context,
        timeout=60,
    )


@pytest.mark.spec("MEDULLA-IDENTITY-R023.16")
def test_append_and_list_keep_the_tenant_and_need_their_scopes(clean_graph):
    import asyncio

    async def scenario() -> None:
        writer = await _connect(request_context())
        try:
            first = await writer.events.append(
                "alert",
                subject="urn:alert:disk",
                state="open",
                attrs={"host": "r820"},
            )
            second = await writer.events.append("sandbox", state="started")
            assert second["seq"] > first["seq"]
            page = await writer.events.list(after_seq=first["seq"] - 1)
            seqs = [event["seq"] for event in page["events"]]
            assert seqs[:2] == [first["seq"], second["seq"]]
            assert page["events"][0]["kind"] == "alert"
            assert page["events"][0]["attrs"] == {"host": "r820"}
            only = await writer.events.list(
                kinds=["sandbox"], after_seq=first["seq"] - 1
            )
            assert [event["kind"] for event in only["events"]] == ["sandbox"]
            with pytest.raises(Exception, match="INVALID_ARGUMENT"):
                await writer.events.append("alert", attrs={"api_token": "x"})
            with pytest.raises(Exception, match="INVALID_ARGUMENT"):
                await writer.events.list(limit=501)
        finally:
            await writer.close()
        other = await _connect(tenant_request_context("tenant-observer-other"))
        try:
            assert (await other.events.list())["events"] == []
        finally:
            await other.close()
        plain = await _connect(request_context(scopes=["graph:read"]))
        try:
            with pytest.raises(Exception, match="ACCESS_DENIED|PERMISSION"):
                await plain.events.list()
            with pytest.raises(Exception, match="ACCESS_DENIED|PERMISSION"):
                await plain.events.append("alert")
        finally:
            await plain.close()

    asyncio.run(scenario())
