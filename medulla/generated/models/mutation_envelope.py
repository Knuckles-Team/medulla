# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: mutation envelope.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated

from pydantic import BaseModel, ConfigDict, Field

from .._shared import BoundedVec_string_64, Digest256, Nonce


class AuthorityContext(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str
    audience: str
    authority_scope: AuthorityScope
    catalog_digest: Digest256
    context_digest: Digest256
    expires_at: int
    idempotency_key: str | None = None
    ingress_surface: str
    issued_at: int
    nonce: Nonce
    operation: str
    policy_decision_id: str
    policy_digest: Digest256
    policy_epoch: Annotated[int, Field(ge=0)]
    policy_revision: str
    protocol_id: str
    purpose_kind: str
    purpose_resource: str | None = None
    request_id: str
    schema_version: str
    tenant: str
    trace_id: str


class AuthorityScope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph_incarnation: str | None = None
    kind: str
    parent_scope_ids: BoundedVec_string_64
    scope_id: str
    tenant: str | None = None


class MaintenanceEnvelope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: str
    maintenance_key: str
    serving_principal: str
    subject: str


class MutationCapability(str, Enum):
    UNVERSIONED_SYSTEM_MUTATION = "unversioned_system_mutation"


class MutationEnvelopeMaintenance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    maintenance: MaintenanceEnvelope


class MutationEnvelopeOperation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operation: OperationEnvelope


class OperationEnvelope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    authority: AuthorityContext
    canonical_payload_digest: Digest256
    method: str
    method_schema_digest: Digest256
    method_schema_id: str
    serving_principal: str
    verified_capabilities: OperationEnvelopeVerifiedCapabilities


MutationEnvelope = MutationEnvelopeOperation | MutationEnvelopeMaintenance


OperationEnvelopeVerifiedCapabilitiesItem = MutationCapability


OperationEnvelopeVerifiedCapabilities = list[OperationEnvelopeVerifiedCapabilitiesItem]
