//! The identity store as standard SQL relations (operator ruling: "standard
//! SQL tables to store users as a web application would").
//!
//! Every relation is REDACTED by construction: its columns are listed here,
//! and none holds a password hash, a token or session hash, a sealed secret
//! or a recovery code. The engine serves them read-only, to identity readers
//! only, inside its one authorized SQL projection, and the admin dump
//! (`export_sql`) renders the same relations as Postgres DDL + INSERTs.

use serde_json::{json, Value};

/// A column's SQL type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SqlType {
    Text,
    Integer,
    Boolean,
}

impl SqlType {
    pub fn postgres(self) -> &'static str {
        match self {
            Self::Text => "TEXT",
            Self::Integer => "BIGINT",
            Self::Boolean => "BOOLEAN",
        }
    }
}

use SqlType::{Boolean, Integer, Text};

/// One relation: its name (unqualified), its columns (the first is the key
/// column), and its rows in column order.
#[derive(Debug, Clone, PartialEq)]
pub struct SqlRelation {
    pub name: &'static str,
    pub columns: &'static [(&'static str, SqlType)],
    pub rows: Vec<Vec<Value>>,
}

pub const USERS: &[(&str, SqlType)] = &[
    ("principal_id", Text),
    ("username", Text),
    ("display_name", Text),
    ("email", Text),
    ("kind", Text),
    ("status", Text),
    ("is_bootstrap", Boolean),
    ("source", Text),
    ("created_at_ms", Integer),
    ("disabled_at_ms", Integer),
    ("last_login_at_ms", Integer),
    ("has_password", Boolean),
    ("totp_enrolled", Boolean),
];
pub const ROLES: &[(&str, SqlType)] = &[
    ("role_id", Text),
    ("name", Text),
    ("description", Text),
    ("builtin", Boolean),
];
pub const ROLE_SCOPES: &[(&str, SqlType)] = &[("role_id", Text), ("scope", Text)];
pub const ROLE_GRANTS: &[(&str, SqlType)] = &[
    ("role_id", Text),
    ("resource", Text),
    ("action", Text),
    ("effect", Text),
];
pub const GROUPS: &[(&str, SqlType)] = &[
    ("group_id", Text),
    ("name", Text),
    ("source", Text),
    ("builtin", Boolean),
    ("mfa_required", Boolean),
];
pub const GROUP_MEMBERS: &[(&str, SqlType)] =
    &[("group_id", Text), ("principal_id", Text), ("source", Text)];
pub const GROUP_ROLES: &[(&str, SqlType)] = &[("group_id", Text), ("role_id", Text)];
pub const USER_ROLES: &[(&str, SqlType)] = &[("principal_id", Text), ("role_id", Text)];
pub const SESSIONS: &[(&str, SqlType)] = &[
    ("handle", Text),
    ("principal_id", Text),
    ("created_at_ms", Integer),
    ("last_seen_at_ms", Integer),
    ("idle_expires_at_ms", Integer),
    ("absolute_expires_at_ms", Integer),
    ("auth_methods", Text),
    ("mfa_pending", Boolean),
    ("ip_prefix", Text),
    ("revoked", Boolean),
];
pub const API_KEYS: &[(&str, SqlType)] = &[
    ("key_id", Text),
    ("principal_id", Text),
    ("scopes", Text),
    ("created_at_ms", Integer),
    ("expires_at_ms", Integer),
    ("last_used_at_ms", Integer),
    ("revoked_at_ms", Integer),
];
pub const WEBAUTHN: &[(&str, SqlType)] = &[
    ("credential_id", Text),
    ("principal_id", Text),
    ("name", Text),
    ("sign_count", Integer),
    ("aaguid", Text),
    ("transports", Text),
    ("created_at_ms", Integer),
    ("last_used_at_ms", Integer),
];
pub const IDPS: &[(&str, SqlType)] = &[
    ("idp_id", Text),
    ("kind", Text),
    ("display_name", Text),
    ("enabled", Boolean),
    ("config_json", Text),
    ("secret_ref", Text),
    ("jit_policy", Text),
    ("email_domains", Text),
    ("sort_order", Integer),
];
pub const IDP_RULES: &[(&str, SqlType)] = &[
    ("idp_id", Text),
    ("rule_id", Text),
    ("claim_path", Text),
    ("match_kind", Text),
    ("value", Text),
    ("target", Text),
    ("privileged", Boolean),
];
pub const LINKS: &[(&str, SqlType)] = &[
    ("idp_id", Text),
    ("subject", Text),
    ("principal_id", Text),
    ("linked_at_ms", Integer),
    ("linked_by", Text),
];
pub const DIRECTORY_GROUPS: &[(&str, SqlType)] = &[
    ("idp_id", Text),
    ("group_id", Text),
    ("display_name", Text),
    ("external_id", Text),
];
pub const DIRECTORY_GROUP_MEMBERS: &[(&str, SqlType)] =
    &[("idp_id", Text), ("group_id", Text), ("principal_id", Text)];
pub const AUDIT: &[(&str, SqlType)] = &[
    ("seq", Integer),
    ("at_ms", Integer),
    ("actor", Text),
    ("event", Text),
    ("target", Text),
    ("ip_prefix", Text),
    ("detail", Text),
    ("prev", Text),
    ("chain", Text),
];
pub const THROTTLE: &[(&str, SqlType)] = &[
    ("key", Text),
    ("failures", Integer),
    ("window_start_ms", Integer),
    ("next_allowed_at_ms", Integer),
];
pub const CONFIG: &[(&str, SqlType)] = &[
    ("mode", Text),
    ("local_fallback", Text),
    ("registration_policy", Text),
    ("password_min_chars", Integer),
    ("epoch", Integer),
    ("issuer_kid_current", Text),
];
