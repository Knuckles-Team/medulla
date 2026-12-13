"""Stewardship helpers for the typed-pack served tests.

A change request is opened by a registered non-System agent (the assigner) and
reviewed by another (an approver never opened the request it approves,
`SELF_APPROVAL_DENIED`), so a served test that needs an approved request speaks
as three registered principals: the suite's System identity (which applies), the
assigner (which assigns stewards and opens the request — a non-System create is
owner-stamped, MEDULLA-IDENTITY-R760.6, so the rows the request names are
readable by the reviewers that read them back), and the reviewer.
"""

from __future__ import annotations

import os
from typing import Any

import msgpack
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    register_commons_agents,
    request_context,
)

from medulla.client import SyncMedullaClient

REVIEWER = "agent-change-reviewer"
STRANGER = "agent-change-stranger"
ASSIGNER = "agent-change-assigner"
#: The ``suite:``-namespaced role carrying the RBAC Admin grant the R760.4
#: write guard's governance-admin capability needs for assignment writes: for
#: an agent the admin capability is the only claim that satisfies the guard
#: (asset ownership never does). The namespace is already an allowed signer
#: allowance, so no new signer entry is required.
ASSIGNER_CAP_ROLE = "suite:change-assigner-cap"
DIGEST = "sha256:" + "ab" * 32

_provisioned_assigners: set[tuple[str, str]] = set()


def connect(graph: str | None = None, *, agent_id: str | None = None) -> Any:
    context = request_context(agent_id=agent_id) if agent_id else request_context()
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=context,
    )


def decode(value: Any) -> Any:
    if isinstance(value, (bytes, bytearray)):
        return msgpack.unpackb(value, raw=False)
    return value


def principal(agent_id: str | None = None) -> str:
    return (
        request_context(agent_id=agent_id)["principal"]
        if agent_id
        else request_context()["principal"]
    )


def stewardship(client: Any, graph: str, op: dict[str, Any]) -> dict[str, Any]:
    return decode(client._send("Stewardship", {"op": op}, graph))


def register_agents(graph: str, *agent_ids: str) -> None:
    """Let the named agents read and write `graph`."""
    register_commons_agents(*agent_ids, graph=graph)


def provision_assigner(graph: str) -> None:
    """Register the change-request assigner for `graph`, idempotent per engine
    and graph.

    The assigner is a registered non-System agent holding BOTH the graph's
    read/write role and the governance-admin capability role: `register_identity`
    REPLACES the identity, so both roles go in ONE registration. A create by a
    non-System writer is owner-stamped (MEDULLA-IDENTITY-R760.6), so the
    assignment and change-request rows the assigner writes are readable by every
    caller of the graph — which is what lets the reviewers it names read the
    requests they review.
    """
    socket_path = os.environ["GRAPH_SERVICE_SOCKET"]
    if (socket_path, graph) in _provisioned_assigners:
        return
    system = SyncMedullaClient.connect(
        socket_path=socket_path,
        verified_context=request_context(),
    )
    try:
        graph_role = f"graph-access:{graph}"
        system.rbac.add_role(graph_role)
        for action in ("Read", "Write"):
            system.rbac.add_grant(graph_role, {"Graph": graph}, action)
        system.rbac.add_role(ASSIGNER_CAP_ROLE)
        system.rbac.add_grant(ASSIGNER_CAP_ROLE, "All", "Admin", "Allow")
        system.consensus.register_identity(
            ASSIGNER,
            "Agent",
            [],
            [graph_role, ASSIGNER_CAP_ROLE],
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
    finally:
        system.close()
    _provisioned_assigners.add((socket_path, graph))


def assigner(graph: str) -> Any:
    """A client speaking as the provisioned assigner for `graph`."""
    provision_assigner(graph)
    return connect(agent_id=ASSIGNER)


def assign_stewards(client: Any, graph: str, asset: str, *who: str) -> None:
    for name in who:
        stewardship(
            client,
            graph,
            {
                "op": "assign",
                "assignment": {
                    "scope": {"kind": "asset", "id": asset},
                    "role": "steward",
                    "principal": name,
                },
            },
        )


def open_request(client: Any, graph: str, asset: str, digest: str = DIGEST) -> str:
    opened = stewardship(
        client,
        graph,
        {
            "op": "open_change_request",
            "target": asset,
            "proposed_digest": digest,
            "scopes": {"asset": asset},
        },
    )
    return opened["id"]


def approved_request(reviewer: Any, graph: str, asset: str) -> str:
    """Steward `asset` by System and the reviewer, open the request as the
    assigner, and have the reviewer approve it."""
    opener = assigner(graph)
    try:
        assign_stewards(opener, graph, asset, principal(), principal(REVIEWER))
        request_id = open_request(opener, graph, asset)
        stewardship(
            reviewer, graph, {"op": "review", "request_id": request_id, "approve": True}
        )
    finally:
        opener.close()
    return request_id
