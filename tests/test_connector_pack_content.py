"""The stable AgentComponent.Content method returns the imported body bytes."""

from __future__ import annotations

import asyncio
import hashlib
import uuid
from typing import Any

import pytest
from conftest import TEST_TENANT
from test_connector_pack_client import _catalog
from test_connector_pack_planted import IMPORTER, _bind, _context, pack_admin_client

from medulla import (
    ConnectorPackArchiveBuilder,
    ConnectorPackClient,
    ConnectorPackEntryContent,
)
from medulla.connector_pack import MAX_PACK_BODY_BYTES, connector_pack_import_key
from medulla.generated.connector_pack import (
    PackAnnotations,
    PackEntryKind,
    PackProducer,
)

_SKILL = (
    b"---\nname: body\ndescription: stable content fixture\n---\n\n"
    b"body from the signed pack\n"
)


# spec: MEDULLA-TYPED-PACKS-R094.1
def test_stable_content_returns_body() -> None:
    """A generated-client content read must return the verified pack body.

    The fixture imports through the same Blob CAS and ConnectorPack.Import
    boundaries used by production, then reads through the generated facade.
    A dispatch-only refusal does not satisfy this acceptance.
    """

    _import_and_read_back(_SKILL)


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R023.2")
def test_a_body_over_one_chunk_built_by_the_client_reads_back_whole() -> None:
    """The client's builder splits a large body; the engine imports and joins it."""

    line = b"one line of a long reference\n"
    _import_and_read_back(_SKILL + line * (MAX_PACK_BODY_BYTES // len(line) + 1))


def _import_and_read_back(body: bytes) -> None:
    async def exercise() -> None:
        connector = f"stable-content-{uuid.uuid4().hex[:10]}"
        # MEDULLA-TYPED-PACKS-R074.1/R074.2: the import runs as the provisioned
        # pack-admin importer the binding names; the body read goes through the
        # same client (a pack-read op the importer holds).
        client = await pack_admin_client()
        try:
            await _bind(client, connector, IMPORTER)
            archive = ConnectorPackArchiveBuilder.build(
                ConnectorPackEntryContent(
                    kind=PackEntryKind.MCP_SERVER,
                    uri=f"mcp-server://{connector}",
                    name=connector,
                    media_type="application/json",
                    body=b'{"name":"stable-content"}',
                    annotations=PackAnnotations(contract_version="1.0.0"),
                ),
                [
                    ConnectorPackEntryContent(
                        kind=PackEntryKind.SKILL,
                        uri=f"skill://{connector}/body",
                        name="body",
                        media_type="text/markdown",
                        body=body,
                        annotations=PackAnnotations(contract_version="1.0.0"),
                    )
                ],
            )
            packs = ConnectorPackClient(client)
            blob = await packs.upload_archive(
                archive,
                operation_key=f"r094.1:{connector}",
            )
            index = archive.index(
                connector=connector,
                blob_digest=blob,
                server_package_version="1.0.0",
                producer=PackProducer(name="r094.1-test", version="1"),
                catalog=_catalog(),
            )
            key = connector_pack_import_key(connector, index.pack_digest, None)
            result: dict[str, Any] = await client._send(
                "ConnectorPack",
                {
                    "op": {
                        "op": "import",
                        "request": {
                            "context": _context(key),
                            "index": index.model_dump(mode="json"),
                            "expected_head": None,
                            "allow_mass_withdrawal": False,
                        },
                    }
                },
                None,
                idempotency_key=key,
            )
            assert result["result"] == "imported", result

            served = await packs.content(
                tenant_id=TEST_TENANT,
                component_id=f"mcp:{connector}/skill/body",
            )
            assert served.body == body
            assert served.media_type == "text/markdown"
            assert served.content_digest == "sha256:" + hashlib.sha256(body).hexdigest()
        finally:
            await client.close()

    asyncio.run(exercise())
