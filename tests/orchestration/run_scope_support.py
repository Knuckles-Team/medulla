"""Run-scope provisioning for the served assembly proofs (MEDULLA-IDENTITY-R008).

``AgentAssemble`` and ``AgentExecutionAnswer`` admit the plan's tool set
against the caller's STORED ``:RunScopePolicy`` node before any candidate
fact is read (MEDULLA-IDENTITY-R008.1): a principal with no policy node gets
the EMPTY bound, so every component of the tenant is out of bound and
the assembly refuses with ``SCOPE_EXCEEDS_POLICY`` before it solves. The
served fixtures here publish their components through the tenant-level Agent
Library, which no ``graph.clear()`` reaches; this module stores the one
policy node the engine reads, naming every component the tenant currently
holds, so the fixture's own publications sit inside the bound.

The gate reads the component id of EVERY candidate entry whatever its kind,
and the candidate set is the tenant's whole library filtered by the request's
kinds, so the policy names EVERY component of the tenant, not only the test's
own: a component published by an earlier test in the same engine session is a
candidate of a later one and would otherwise refuse it.
"""

from __future__ import annotations

import hashlib
from typing import Any

from conftest import TEST_AGENT_ID, TEST_TENANT

#: The graph the sync clients write and the assembly reads (``__commons__``,
#: the default graph name of ``SyncMedullaClient.connect``).
RUN_GRAPH = "__commons__"

#: The node id the bound is read from: ``urn:policy:run-scope:`` plus the
#: caller's persistence id, ``principal:sha256:<sha256 of the principal>``
#: (MEDULLA-IDENTITY-R008.4). The served clients all connect as
#: ``TEST_AGENT_ID``, so the id is derived from it, never hardcoded.
POLICY_ID = (
    "urn:policy:run-scope:principal:sha256:"
    + hashlib.sha256(TEST_AGENT_ID.encode("utf-8")).hexdigest()
)


#: The component kinds the served assemblies gate: the plan's tool set is the
#: component id of every candidate entry whatever its kind, and these are the
#: kinds the fixtures publish (the agent slots the solver staffs: exactly one
#: model profile and system prompt, at least one tool, skill and ontology).
GATED_KINDS = ["tool", "model_profile", "system_prompt", "skill", "ontology"]


def tenant_component_ids(client: Any) -> list[str]:
    """Every component id of the test tenant in ``GATED_KINDS``, one search
    page at a time. A page may be empty and still carry a cursor, so the loop
    ends on the cursor, not on the page.

    The search fields ride the op's boxed ``request`` (``AgentComponentOp::
    Search { request }``, internally tagged, unknown fields refused): the
    client pre-validates every frame through the engine's own decoder, so a
    flat frame is refused before it is sent.
    """
    ids: list[str] = []
    cursor: str | None = None
    while True:
        request: dict[str, Any] = {
            "tenant_id": TEST_TENANT,
            "kinds": GATED_KINDS,
        }
        if cursor is not None:
            request["cursor"] = cursor
        page = client._send(
            "AgentComponent", {"op": {"op": "search", "request": request}}
        )
        ids.extend(entry["component_id"] for entry in page["entries"])
        cursor = page["next_cursor"]
        if cursor is None:
            return ids


def provision_run_scope(client: Any) -> list[str]:
    """Store the caller's ``:RunScopePolicy`` naming every gated component of
    the tenant.

    Call AFTER the test publishes its own components and BEFORE the first
    ``AgentAssemble`` / ``AgentExecutionAnswer``: the bound is read from the
    request graph at admission time, and ``clean_graph`` clears that graph
    per test, so each test stores its own node. Returns the component ids
    named.
    """
    component_ids = tenant_component_ids(client)
    client.nodes.add(
        POLICY_ID,
        {
            "node_type": "RunScopePolicy",
            "tenant_id": TEST_TENANT,
            "allowed_tools": component_ids,
            "allowed_graphs": [RUN_GRAPH],
        },
    )
    return component_ids
