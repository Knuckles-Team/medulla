"""A signer asked to grant a role outside its allowance is refused with a declared code.

The refusal names ``SIGNER_TRUST_DENIED`` and says no more than that the signer is not
trusted (MEDULLA-TYPED-PACKS-R074.1): the least-privilege importer route registers its
agent through a signer whose allowance includes ``pack-admin``, and a signer outside its
allowance must not learn why.
"""

from __future__ import annotations

import uuid

import pytest
from conftest import TEST_AGENT_ID, TEST_SIGNER_KEY
from ontology_pack_support import connect

from medulla.client import EngineResponseError


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R074.1")
@pytest.mark.asyncio
async def test_a_signer_outside_its_allowance_is_refused_with_a_declared_code() -> None:
    client = await connect()
    try:
        with pytest.raises(EngineResponseError) as refused:
            await client.consensus.register_identity(
                f"agent:outside-allowance-{uuid.uuid4().hex[:8]}",
                "Agent",
                [],
                ["role-outside-the-signer-allowance"],
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
    finally:
        await client.close()
    assert refused.value.code == "SIGNER_TRUST_DENIED"
    assert refused.value.detail == "signer trust denied"
