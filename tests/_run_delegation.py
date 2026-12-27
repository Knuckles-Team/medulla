"""Record the delegation a work item of a run names, as the platform does."""

import time
import uuid

from conftest import TEST_AGENT_ID, TEST_TENANT, request_context

from medulla.client import EngineResponseError, SyncMedullaClient

ADMINISTRATOR = "usr:bootstrap"
OPERATION = "identity:self"


def _identity(client: SyncMedullaClient, family: str, op: str, request: dict) -> dict:
    body = {"family": family, "op": op, "request": request}
    return client._send(
        "Identity", {"op": body}, None, idempotency_key=uuid.uuid4().hex
    )


def initialize(client: SyncMedullaClient) -> None:
    """Open the identity store of the engine, unless another test did."""
    first = {
        "mode": "local",
        "admin_username": "first",
        "admin_password": "run-warden-passphrase-01",
    }
    try:
        _identity(client, "config", "initialize", first)
    except EngineResponseError as error:
        if "IDENTITY_ALREADY_INITIALIZED" not in str(error):
            raise


def record_for(
    person: str, delegation_id: str, record: dict, holds: tuple[str, ...] = ()
) -> None:
    """The administrator of the store records a delegation of `person`, known to it.

    The person holds the rights `holds`: a run gets no right its person does not have.
    """
    administrator = request_context(scopes=["identity:admin"])
    with SyncMedullaClient.connect(verified_context=administrator) as client:
        initialize(client)
        role = "holds-" + person.rsplit(":", 1)[-1]
        held = {"role_id": role, "name": role, "scopes": list(holds)}
        _identity(client, "access", "upsert_role", held)
        user = {
            "principal_id": person,
            "username": person.split(":")[-1],
            "kind": "human",
        }
        try:
            _identity(client, "user", "create", {**user, "roles": ["user", role]})
        except EngineResponseError as error:
            if "IDENTITY_COLLISION" not in str(error):
                raise
        request = {"work_item_id": delegation_id, "record": record}
        _identity(client, "delegation", "record", request)


def record_run_delegation(address: str, auth_secret: str, run_id: str) -> str:
    """The id of a delegation of `run_id` to the first administrator of the engine."""
    delegation_id = "delegation:" + run_id
    with SyncMedullaClient.connect(
        tcp_addr=address,
        auth_secret=auth_secret,
        verified_context=request_context(
            agent_id=TEST_AGENT_ID,
            scopes=["identity:admin", "identity:authenticate"],
        ),
    ) as client:
        initialize(client)
        record = {
            "tenant": TEST_TENANT,
            "principal": ADMINISTRATOR,
            "tool": "",
            "expires_at": int(time.time() * 1000) + 3_600_000,
            "kind": "agent_run",
            "run_id": run_id,
            "operations": [OPERATION],
        }
        _identity(
            client,
            "delegation",
            "record",
            {"work_item_id": delegation_id, "record": record},
        )
    return delegation_id
