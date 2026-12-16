//! Effective authority of a principal, and its projection into the RBAC
//! image.
//!
//! effective roles  = direct roles ∪ group roles ∪ IdP-mapped roles
//! effective scopes = ⋃ effective roles → role scopes, filtered by the registry
//!
//! The projection is the FULL RBAC identity of every principal the store owns
//! (never a partial `RegisterIdentity`), written in the same durable write as
//! the store change that produced it.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::model::{UserKind, UserStatus};
use super::RBAC_ROLE_PREFIX;
use crate::{acl::AgentIdentity, acl::Grant, acl::Role};

/// Durable session facts, not a credential or an admission verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SessionRecordProjection {
    pub session_ref: String,
    pub tenant: String,
    pub principal_id: String,
    pub absolute_expires_at_ms: u64,
    pub idle_expires_at_ms: u64,
    #[serde(deserialize_with = "deserialize_mfa_timestamp")]
    #[cfg_attr(
        feature = "contract-schema",
        schemars(required, schema_with = "nullable_mfa_schema")
    )]
    pub mfa_at_ms: Option<u64>,
}

#[cfg(feature = "contract-schema")]
fn nullable_mfa_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    generator.subschema_for::<Option<u64>>()
}

fn deserialize_mfa_timestamp<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u64>, D::Error> {
    Option::<u64>::deserialize(deserializer)
}

/// Current principal projection. The store uses `()`; public issuance requires
/// `RequestContextClaims`, composed only after credential and policy validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PrincipalResolution<C = ()> {
    /// Required in the public specialization; never a default authority.
    pub request_context: C,
    pub principal_id: String,
    pub username: String,
    pub kind: UserKind,
    pub status: UserStatus,
    pub is_bootstrap: bool,
    pub roles: BTreeSet<String>,
    pub groups: BTreeSet<String>,
    /// Registered scopes only; an unregistered scope on a role is dropped.
    pub scopes: BTreeSet<String>,
    /// A group this principal belongs to requires a second factor.
    pub mfa_required: bool,
    pub mfa_enrolled: bool,
    /// Set by `resolve_session`: the session still owes its second factor.
    #[serde(default)]
    pub session_mfa_pending: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_record: Option<SessionRecordProjection>,
}

impl PrincipalResolution {
    /// Attach server-derived authority without recomputing narrowed scopes.
    pub fn with_request_context<C>(self, request_context: C) -> PrincipalResolution<C> {
        PrincipalResolution {
            request_context,
            principal_id: self.principal_id,
            username: self.username,
            kind: self.kind,
            status: self.status,
            is_bootstrap: self.is_bootstrap,
            roles: self.roles,
            groups: self.groups,
            scopes: self.scopes,
            mfa_required: self.mfa_required,
            mfa_enrolled: self.mfa_enrolled,
            session_mfa_pending: self.session_mfa_pending,
            session_record: self.session_record,
        }
    }
}

/// The RBAC state the store owns.
#[derive(Debug, Clone, Default)]
pub struct RbacProjection {
    /// Every `idm:<role_id>` role.
    pub roles: Vec<Role>,
    /// Every grant of those roles.
    pub grants: Vec<Grant>,
    /// The identity of every ACTIVE principal (inactive ones hold none).
    pub identities: BTreeMap<String, AgentIdentity>,
    /// Every principal the store owns, active or not: their RBAC identities
    /// are replaced (or removed) wholesale by the projection.
    pub managed: BTreeSet<String>,
}

/// The RBAC role name of store role `role_id`.
pub fn rbac_role_name(role_id: &str) -> String {
    format!("{RBAC_ROLE_PREFIX}{role_id}")
}
