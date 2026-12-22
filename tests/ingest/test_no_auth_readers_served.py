"""Without sign-in the local owner reads what an ingest brings in.

MEDULLA-IDENTITY-R944.
"""

from __future__ import annotations

import uuid

import pytest
from test_connector_pack_client import _catalog
from test_connector_pack_planted import _context
from test_native_no_auth_uds_served import uds_server

from medulla import (
    ConnectorPackArchiveBuilder,
    ConnectorPackClient,
    ConnectorPackEntryContent,
)
from medulla.client import MedullaClient
from medulla.connector_pack import connector_pack_import_key
from medulla.generated.connector_pack import (
    PackAnnotations,
    PackEntryKind,
    PackProducer,
)

from .test_source_governance_served import _documents, _governed, _record
from .test_source_stream_versions_served import _connector, _declaration, _submit

# The agent id of the local owner, which a host without sign-in lists as a reader.
LOCAL_OWNER = "anonymous"


async def bring_in_the_pack(client: MedullaClient, connector: str) -> None:
    async def send(op: str, key: str, fields: dict) -> dict:
        request = {"context": _context(key, "local"), **fields}
        return await client._send(
            "ConnectorPack", {"op": {"op": op, "request": request}}, idempotency_key=key
        )

    # Without sign-in the importer is the agent id of the local owner.
    await send(
        "bind",
        f"{connector}:bind",
        {"connector": connector, "importer": "anonymous"},
    )
    server = ConnectorPackEntryContent(
        kind=PackEntryKind.MCP_SERVER,
        uri=f"mcp-server://{connector}",
        name=connector,
        media_type="application/json",
        body=b"{}",
        annotations=PackAnnotations(contract_version="1.0.0"),
    )
    archive = ConnectorPackArchiveBuilder.build(server, [_declaration(connector)])
    blob = await ConnectorPackClient(client).upload_archive(
        archive, operation_key=f"{connector}:{uuid.uuid4().hex}"
    )
    index = archive.index(
        connector=connector,
        blob_digest=blob,
        server_package_version="1.0.0",
        producer=PackProducer(name="no-auth-test", version="1"),
        catalog=_catalog(),
    )
    imported = await send(
        "import",
        connector_pack_import_key(connector, index.pack_digest, None),
        {
            "index": index.model_dump(mode="json"),
            "expected_head": None,
            "allow_mass_withdrawal": False,
        },
    )
    assert imported["result"] == "imported", imported


@pytest.mark.no_engine
@pytest.mark.spec("MEDULLA-IDENTITY-R944")
@pytest.mark.asyncio
async def test_the_local_owner_reads_the_records_listed_for_it(tmp_path) -> None:
    connector = _connector()
    lists = {
        "owner": [LOCAL_OWNER],
        "both": ["idm:administrator", LOCAL_OWNER],
    }
    records = [
        _record(
            connector,
            name,
            {
                "classification": "internal",
                "access_public": False,
                "access_read_roles": readers,
            },
        )
        for name, readers in lists.items()
    ]
    with uds_server(tmp_path) as path:
        client = await MedullaClient.connect(auth_mode="none", socket_path=path)
        try:
            await bring_in_the_pack(client, connector)
            await _submit(client, _governed(connector, 2, None, records), "records")
            assert set(await _documents(client)) == set(lists)
        finally:
            await client.close()
