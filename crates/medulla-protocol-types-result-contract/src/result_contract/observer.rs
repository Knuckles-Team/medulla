//! The tenant observer event log (MEDULLA-IDENTITY-R023.16): the closed set of event kinds, the
//! bounds of one event, and the page a read answers.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The most bytes of an event `subject` IRI.
pub const OBSERVER_SUBJECT_MAX_BYTES: usize = 512;
/// The most entries of an event `attrs` map.
pub const OBSERVER_ATTRS_MAX: usize = 16;
/// The most bytes of one `attrs` value.
pub const OBSERVER_ATTR_VALUE_MAX_BYTES: usize = 256;
/// The most bytes of a `state`, `refusal` or `attrs` key token.
pub const OBSERVER_TOKEN_MAX_BYTES: usize = 32;
/// The largest page `ObserverList` answers.
pub const OBSERVER_LIST_MAX_LIMIT: u32 = 500;
/// The page size `ObserverList` answers when `limit` is absent.
pub const OBSERVER_LIST_DEFAULT_LIMIT: u32 = 200;
/// The fewest events per tenant retention may keep.
pub const OBSERVER_RETENTION_MIN_EVENTS: usize = 1000;
/// The events per tenant retention keeps unless configured otherwise.
pub const OBSERVER_RETENTION_DEFAULT_EVENTS: usize = 100_000;
/// Words that may not appear in an `attrs` key.
pub const OBSERVER_FORBIDDEN_KEY_WORDS: [&str; 4] = ["secret", "token", "password", "credential"];

/// The closed set of observer event kinds.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ObserverKind {
    Admission,
    ReleaseGate,
    CiGate,
    Alert,
    SecurityAudit,
    Remediation,
    EvolutionProposal,
    A2aHandoff,
    Sandbox,
    Query,
    Decision,
}

impl ObserverKind {
    /// Every kind, in declaration order.
    pub const ALL: [ObserverKind; 11] = [
        Self::Admission,
        Self::ReleaseGate,
        Self::CiGate,
        Self::Alert,
        Self::SecurityAudit,
        Self::Remediation,
        Self::EvolutionProposal,
        Self::A2aHandoff,
        Self::Sandbox,
        Self::Query,
        Self::Decision,
    ];

    /// The wire spelling of the kind.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Admission => "admission",
            Self::ReleaseGate => "release_gate",
            Self::CiGate => "ci_gate",
            Self::Alert => "alert",
            Self::SecurityAudit => "security_audit",
            Self::Remediation => "remediation",
            Self::EvolutionProposal => "evolution_proposal",
            Self::A2aHandoff => "a2a_handoff",
            Self::Sandbox => "sandbox",
            Self::Query => "query",
            Self::Decision => "decision",
        }
    }
}

/// One event to append: the fields a producer supplies. The log adds the sequence and the time.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ObserverDraft {
    pub kind: ObserverKind,
    #[serde(default)]
    pub subject: Option<String>,
    /// The producer's outcome token. The wire key stays `state`
    /// (MEDULLA-CONTRACT-R063): the token is an open annotation of one append,
    /// never a lifecycle of the log, so the field is named for what it is.
    #[serde(default, rename = "state")]
    pub outcome: Option<String>,
    #[serde(default)]
    pub refusal: Option<String>,
    #[serde(default)]
    pub attrs: BTreeMap<String, String>,
}

/// One stored observer event.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ObserverEvent {
    pub seq: u64,
    pub kind: ObserverKind,
    pub at_ms: u64,
    pub subject: Option<String>,
    /// The producer's outcome token; the stored key stays `state`
    /// (MEDULLA-CONTRACT-R063), for the reason on [`ObserverDraft`].
    #[serde(rename = "state")]
    pub outcome: Option<String>,
    pub refusal: Option<String>,
    pub attrs: BTreeMap<String, String>,
}

/// One page of a tenant's observer events, ascending by sequence. `next_after_seq` is the
/// sequence to resume after, or `None` on the last page.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ObserverPage {
    pub events: Vec<ObserverEvent>,
    pub next_after_seq: Option<u64>,
}

/// The receipt of an append: the sequence the event took.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ObserverAppended {
    pub seq: u64,
}

impl ObserverDraft {
    /// Whether the draft is within every bound of the log. A refusal is the
    /// `INVALID_ARGUMENT` text a served append answers.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(subject) = &self.subject {
            if subject.is_empty()
                || subject.len() > OBSERVER_SUBJECT_MAX_BYTES
                || subject.chars().any(|c| c.is_whitespace() || c.is_control())
            {
                return Err(format!(
                    "INVALID_ARGUMENT: observer subject must be an IRI of 1 to \
                     {OBSERVER_SUBJECT_MAX_BYTES} bytes with no whitespace"
                ));
            }
        }
        for (name, value) in [("state", &self.outcome), ("refusal", &self.refusal)] {
            if value.as_deref().is_some_and(|token| !is_token(token)) {
                return Err(format!(
                    "INVALID_ARGUMENT: observer {name} must match ^[a-z][a-z0-9_]{{0,31}}$"
                ));
            }
        }
        if self.attrs.len() > OBSERVER_ATTRS_MAX {
            return Err(format!(
                "INVALID_ARGUMENT: observer attrs holds at most {OBSERVER_ATTRS_MAX} entries"
            ));
        }
        for (key, value) in &self.attrs {
            if !is_token(key) {
                return Err(
                    "INVALID_ARGUMENT: observer attrs keys must match ^[a-z][a-z0-9_]{0,31}$"
                        .to_string(),
                );
            }
            if OBSERVER_FORBIDDEN_KEY_WORDS
                .iter()
                .any(|word| key.contains(word))
            {
                return Err(
                    "INVALID_ARGUMENT: observer attrs keys may not name a secret".to_string(),
                );
            }
            if value.len() > OBSERVER_ATTR_VALUE_MAX_BYTES {
                return Err(format!(
                    "INVALID_ARGUMENT: observer attrs values hold at most \
                     {OBSERVER_ATTR_VALUE_MAX_BYTES} bytes"
                ));
            }
        }
        Ok(())
    }
}

/// Whether `value` matches `^[a-z][a-z0-9_]{0,31}$`.
pub fn is_token(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= OBSERVER_TOKEN_MAX_BYTES
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
}
