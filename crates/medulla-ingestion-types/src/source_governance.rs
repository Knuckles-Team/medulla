//! Governance, permission sync, deletion reconciliation and container records
//! for connector-sourced knowledge (MEDULLA-INGEST-WORKER-R900.1, R902.1, R903.1,
//! R904.1).
//!
//! Pure data. Admission parsing and the `access`, `groups`, `enumeration` and
//! `containers` batch kinds are later rows wired through `SourceIngest`.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Closed classification ladder. An unknown value fails deserialization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum Classification {
    Public,
    Internal,
    Confidential,
    Restricted,
}

/// The governance properties a connector sends with one source record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, try_from = "RecordGovernanceWire")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RecordGovernance {
    pub classification: Classification,
    /// Retention period in seconds; `None` means no retention was sent.
    #[serde(default)]
    pub retention: Option<u64>,
    #[serde(default)]
    pub legal_hold: bool,
    pub access_public: bool,
    #[serde(default)]
    pub access_read_roles: BTreeSet<String>,
    #[serde(default)]
    pub access_markings: BTreeSet<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
struct RecordGovernanceWire {
    classification: Classification,
    #[serde(default)]
    retention: Option<u64>,
    #[serde(default)]
    legal_hold: bool,
    access_public: bool,
    #[serde(default)]
    access_read_roles: BTreeSet<String>,
    #[serde(default)]
    access_markings: BTreeSet<String>,
}

/// Why a governance or source-structure record is refused at construction.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SourceGovernanceError {
    #[error("{field} must not contain a blank entry")]
    BlankEntry { field: &'static str },
    #[error("{field} must not be blank")]
    BlankIdentifier { field: &'static str },
    #[error("container {0} names itself as its parent")]
    SelfParent(String),
    #[error("{field} must not contain '/': it joins the container path")]
    SlashInContainerId { field: &'static str },
}

fn check_set(field: &'static str, set: &BTreeSet<String>) -> Result<(), SourceGovernanceError> {
    if set.iter().any(|entry| entry.trim().is_empty()) {
        return Err(SourceGovernanceError::BlankEntry { field });
    }
    Ok(())
}

fn check_id(field: &'static str, value: &str) -> Result<(), SourceGovernanceError> {
    if value.trim().is_empty() {
        return Err(SourceGovernanceError::BlankIdentifier { field });
    }
    Ok(())
}

impl TryFrom<RecordGovernanceWire> for RecordGovernance {
    type Error = SourceGovernanceError;

    fn try_from(wire: RecordGovernanceWire) -> Result<Self, Self::Error> {
        check_set("access_read_roles", &wire.access_read_roles)?;
        check_set("access_markings", &wire.access_markings)?;
        Ok(Self {
            classification: wire.classification,
            retention: wire.retention,
            legal_hold: wire.legal_hold,
            access_public: wire.access_public,
            access_read_roles: wire.access_read_roles,
            access_markings: wire.access_markings,
        })
    }
}

/// Per-batch count of governed, refused and marked records
/// (MEDULLA-INGEST-WORKER-R900.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GovernanceReport {
    /// Records that carried a `_governance` member.
    pub governed: u64,
    /// Records refused by the governance rules; a refused record writes nothing.
    pub refused: u64,
    /// Governed records that carry at least one marking.
    pub marked: u64,
}

/// One record of a batch that was refused and wrote nothing (MEDULLA-INGEST-WORKER-R900.7).
/// It names the record and the rule, and holds no value of the record itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RefusedSourceRecord {
    /// The stream the record was sent on.
    pub stream: String,
    /// The source's id of the record.
    pub record_id: String,
    /// The stable refusal code.
    pub code: String,
    /// The list that is too long, when a limit refused the record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<SourceRecordLimit>,
}

/// The limit a refused record exceeds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceRecordLimit {
    /// The field of the record that is over the limit.
    pub field: String,
    /// Entries the record sent in the field, each different entry counted once.
    pub sent: u64,
    /// Most entries the engine allows now.
    pub allowed: u64,
    /// The engine setting that holds `allowed`.
    pub setting: String,
}

impl std::fmt::Display for RefusedSourceRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: record {} of stream {}",
            self.code, self.record_id, self.stream
        )?;
        if let Some(limit) = &self.limit {
            write!(
                f,
                ": {} holds {} entries and {} allows {}",
                limit.field, limit.sent, limit.setting, limit.allowed
            )?;
        }
        Ok(())
    }
}

/// Per-batch count of row-version evidence stored, superseded and refused
/// (MEDULLA-INGEST-WORKER-R901.5). A replayed version writes nothing and is counted by none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RowVersionReport {
    /// First versions of a record: evidence stored.
    pub stored: u64,
    /// Newer versions: evidence stored and the held evidence named as superseded.
    pub superseded: u64,
    /// Records refused with `ROW_VERSION_INVALID`; a refused record writes nothing.
    pub refused: u64,
}

/// Per-batch count of access updates of an `access` batch
/// (MEDULLA-INGEST-WORKER-R902.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AccessReport {
    /// Records whose access the batch replaced.
    pub updated: u64,
    /// Items refused; they wrote nothing.
    pub refused: u64,
    /// Records whose previous sync was already older than the bound.
    pub stale: u64,
}

/// Evidence of an enumeration batch (MEDULLA-INGEST-WORKER-R903.5).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ReconcileReport {
    /// The digest of the sorted identifiers of the run; empty before its last page.
    pub ids_digest: String,
    /// Held records the run no longer lists and the plan now holds.
    pub missing_count: u64,
    /// Records deleted by this batch. The sweep deletes after the grace window, so an
    /// admission deletes none.
    pub deleted_count: u64,
    /// The principal whose `source:reconcile:override` lifted the mass-delete guard;
    /// empty when no override was needed.
    pub override_principal: String,
}

/// The access of one held record as last synced from its source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AccessSnapshot {
    pub source: String,
    pub record_ref: String,
    pub access_public: bool,
    #[serde(default)]
    pub read_principals: BTreeSet<String>,
    #[serde(default)]
    pub read_groups: BTreeSet<String>,
    /// Sync time in milliseconds since the Unix epoch.
    pub synced_at: u64,
}

impl AccessSnapshot {
    pub fn validate(&self) -> Result<(), SourceGovernanceError> {
        check_id("source", &self.source)?;
        check_id("record_ref", &self.record_ref)
    }
}

/// The member set of one source group as last synced.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceGroup {
    pub source: String,
    pub group_id: String,
    #[serde(default)]
    pub members: BTreeSet<String>,
    pub synced_at: u64,
}

impl SourceGroup {
    pub fn validate(&self) -> Result<(), SourceGovernanceError> {
        check_id("source", &self.source)?;
        check_id("group_id", &self.group_id)
    }
}

/// An identifier-only listing of one source run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceEnumeration {
    pub source: String,
    pub run_id: String,
    pub ids_digest: String,
    /// Only a complete enumeration may ever drive a deletion.
    pub complete: bool,
}

impl SourceEnumeration {
    pub fn validate(&self) -> Result<(), SourceGovernanceError> {
        check_id("source", &self.source)?;
        check_id("run_id", &self.run_id)?;
        check_id("ids_digest", &self.ids_digest)
    }
}

/// Held records missing from a complete enumeration, pending their grace window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ReconcilePlan {
    pub source: String,
    #[serde(default)]
    pub missing: BTreeSet<String>,
    /// End of the grace window in milliseconds since the Unix epoch.
    pub grace_until: u64,
}

impl ReconcilePlan {
    pub fn validate(&self) -> Result<(), SourceGovernanceError> {
        check_id("source", &self.source)
    }
}

/// One node of a source's container tree (space, folder, channel).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceContainer {
    pub source: String,
    pub container_id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub title: String,
}

impl SourceContainer {
    pub fn validate(&self) -> Result<(), SourceGovernanceError> {
        check_id("source", &self.source)?;
        check_id("container_id", &self.container_id)?;
        if self.container_id.contains('/') {
            return Err(SourceGovernanceError::SlashInContainerId {
                field: "container_id",
            });
        }
        if let Some(parent) = &self.parent_id {
            check_id("parent_id", parent)?;
            if parent.contains('/') {
                return Err(SourceGovernanceError::SlashInContainerId { field: "parent_id" });
            }
            if parent == &self.container_id {
                return Err(SourceGovernanceError::SelfParent(self.container_id.clone()));
            }
        }
        Ok(())
    }
}

/// What one `containers` batch wrote (MEDULLA-INGEST-WORKER-R904.5): the container nodes
/// upserted and the `containedIn` edges written and removed. Observation evidence: not part
/// of the receipt digest, because the batch digest already covers the container content.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ContainerReport {
    pub containers_upserted: u64,
    pub edges_written: u64,
    pub edges_removed: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // spec: MEDULLA-INGEST-WORKER-R904.5
    #[test]
    fn a_container_id_with_a_slash_is_refused() {
        let container = |id: &str, parent: Option<&str>| SourceContainer {
            source: "wiki".into(),
            container_id: id.into(),
            parent_id: parent.map(str::to_string),
            title: "t".into(),
        };
        assert!(container("docs", Some("root")).validate().is_ok());
        assert_eq!(
            container("a/b", None).validate(),
            Err(SourceGovernanceError::SlashInContainerId {
                field: "container_id"
            })
        );
        assert_eq!(
            container("b", Some("a/c")).validate(),
            Err(SourceGovernanceError::SlashInContainerId { field: "parent_id" })
        );
    }

    // spec: MEDULLA-INGEST-WORKER-R900.1
    #[test]
    fn record_governance_round_trips_and_rejects_invalid_shapes() {
        let value = json!({
            "classification": "restricted",
            "retention": 31_536_000,
            "legal_hold": true,
            "access_public": false,
            "access_read_roles": ["legal", "auditor"],
            "access_markings": ["pii"]
        });
        let governance: RecordGovernance = serde_json::from_value(value).unwrap();
        assert_eq!(governance.classification, Classification::Restricted);
        assert_eq!(
            governance.access_read_roles.iter().collect::<Vec<_>>(),
            ["auditor", "legal"],
            "read roles are a sorted set"
        );
        let encoded = serde_json::to_value(&governance).unwrap();
        assert_eq!(
            serde_json::from_value::<RecordGovernance>(encoded).unwrap(),
            governance
        );

        let unknown = json!({"classification": "secret", "access_public": false});
        assert!(serde_json::from_value::<RecordGovernance>(unknown).is_err());

        let blank = json!({
            "classification": "internal",
            "access_public": false,
            "access_markings": [" "]
        });
        assert!(serde_json::from_value::<RecordGovernance>(blank).is_err());
    }
}
