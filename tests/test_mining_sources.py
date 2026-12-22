"""MEDULLA-DURABLE-KERNEL-R082.13 served proof: a mining plan that fails is an
error and never an empty result."""

from __future__ import annotations

import os

import pytest
from conftest import request_context

SOURCE = "r082-unknown"


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R082.13")
@pytest.mark.asyncio
async def test_a_failed_plan_is_an_error(start_medulla_server) -> None:
    from medulla.client import EngineResponseError, MedullaClient

    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        with pytest.raises(EngineResponseError) as refused:
            await client._send(
                "MineCluster",
                {"plan": {"ops": [{"Foreign": {"name": SOURCE}}]}},
                "__commons__",
            )
    finally:
        await client.close()
    assert refused.value.code == "CAPABILITY_UNSUPPORTED"
    assert SOURCE in (refused.value.detail or "")
