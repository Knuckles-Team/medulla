//! What a host states about a connector beside its pack (MEDULLA-TYPED-PACKS-R106.10).
//!
//! The engine derives the catalog of a connector from the pack it holds. A host adds what a pack
//! cannot know: the graph of the catalog, the version of the running server, the owner, the
//! receipt of its admission, and the tools whose server says something else than the pack.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use medulla_agent_types::agent_library::AgentLibraryMutationContext;
use medulla_method_contract::contract::{Digest256, ResourceId};

/// The most connectors one request describes.
pub const MAX_DESCRIBED_CONNECTORS: usize = 1_024;
const MAX_TEXT: usize = 512;

/// What a host says a call of a tool does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum StatedEffect {
    /// Reads only.
    Read,
    /// Writes.
    Write,
    /// Can destroy what it touches.
    Destroy,
}

/// One tool about which the running server and the pack do not agree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ToolDifference {
    /// The name of the tool.
    pub tool: String,
    /// Whether the running server has the tool.
    pub served: bool,
    /// What a call does, when the host knows it to be stricter than the pack says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<StatedEffect>,
}

/// The head of the receipt under which the host admitted the connector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AdmissionReceiptHead {
    /// The identity of the receipt.
    pub receipt_id: String,
    /// The digest of the evidence it stands for.
    pub evidence_digest: Digest256,
    /// When the host admitted the connector.
    pub admitted_at_ms: u64,
}

/// What the host states about one connector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorStatement {
    /// The connector.
    pub connector: ResourceId,
    /// The digest of the pack the host saw; it has to be the one of the current head.
    pub pack_digest: Digest256,
    /// The version the running server reports.
    pub server_version: String,
    /// The owner, when the host knows one that the pack does not declare.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// The receipt of the admission.
    pub receipt: AdmissionReceiptHead,
    /// Only the tools that differ from the pack, by name.
    #[serde(default)]
    pub differences: Vec<ToolDifference>,
}

impl ConnectorStatement {
    /// Whether the statement is complete by itself; what it says about the pack is judged
    /// against the pack.
    pub fn validate(&self) -> Result<(), String> {
        super::validate_connector(&self.connector)?;
        let texts = [
            Some(("server_version", &self.server_version)),
            Some(("receipt_id", &self.receipt.receipt_id)),
            self.owner.as_ref().map(|owner| ("owner", owner)),
        ];
        let differing = self.differences.iter().map(|row| ("tool", &row.tool));
        for (field, text) in texts.into_iter().flatten().chain(differing) {
            if text.trim().is_empty() || text.len() > MAX_TEXT || text.contains(char::is_control) {
                return Err(format!(
                    "INVALID_ARGUMENT: {field} must be 1 to {MAX_TEXT} bytes without control characters"
                ));
            }
        }
        let names: BTreeSet<&str> = self
            .differences
            .iter()
            .map(|row| row.tool.as_str())
            .collect();
        if names.len() < self.differences.len() {
            return Err("INVALID_ARGUMENT: a differing tool is named more than once".into());
        }
        for digest in [&self.pack_digest, &self.receipt.evidence_digest] {
            if is_digest_of_nothing(digest) {
                return Err(format!(
                    "EMPTY_EVIDENCE: {} is the digest of an empty value and proves nothing",
                    digest.to_hex()
                ));
            }
        }
        Ok(())
    }
}

/// Whether a digest stands for no content: an empty value in one of its written forms, or zeros.
pub fn is_digest_of_nothing(digest: &Digest256) -> bool {
    let empty: [&[u8]; 5] = [b"", b"{}", b"[]", b"null", b"\"\""];
    digest.as_bytes() == &[0; 32] || empty.iter().any(|text| Digest256::sha256(text) == *digest)
}

/// Describe connectors after their import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackDescribeRequest {
    /// Who writes, for which tenant.
    pub context: AgentLibraryMutationContext,
    /// The graph that holds the catalog of the tenant.
    pub graph: String,
    /// One statement per connector.
    pub statements: Vec<ConnectorStatement>,
}

/// How the running server compares with the pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PackAgreement {
    /// The server has the tools of the pack.
    Matches,
    /// The server has a tool the pack lacks, or lacks one the pack has.
    DiffersFromPack,
}

/// What became of one statement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum StatementOutcome {
    /// It is durable, and the catalog follows from it.
    Accepted {
        /// The connector.
        connector: ResourceId,
        /// The pack the catalog is derived from.
        pack_digest: Digest256,
        /// How the server compares with it.
        agreement: PackAgreement,
    },
    /// Nothing of it is stored.
    Refused {
        /// The connector.
        connector: ResourceId,
        /// The stable code of the refusal.
        code: String,
        /// What was wrong.
        detail: String,
    },
}

/// The answer of a description: one outcome per statement, in their order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackDescribeResult {
    /// The schema version of the pack operations.
    pub schema_version: u16,
    /// The tenant.
    pub tenant_id: String,
    /// The outcomes.
    pub outcomes: Vec<StatementOutcome>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn statement() -> ConnectorStatement {
        ConnectorStatement {
            connector: ResourceId::new("demo").unwrap(),
            pack_digest: Digest256::sha256(b"pack"),
            server_version: "1.0".into(),
            owner: None,
            receipt: AdmissionReceiptHead {
                receipt_id: "r1".into(),
                evidence_digest: Digest256::sha256(b"evidence"),
                admitted_at_ms: 1,
            },
            differences: Vec::new(),
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R106.10
    #[test]
    fn a_digest_of_an_empty_value_is_no_evidence() {
        assert_eq!(statement().validate(), Ok(()));
        for nothing in ["", "{}", "[]", "null", "\"\""] {
            for of_pack in [true, false] {
                let mut row = statement();
                let digest = Digest256::sha256(nothing.as_bytes());
                if of_pack {
                    row.pack_digest = digest;
                } else {
                    row.receipt.evidence_digest = digest;
                }
                assert!(row.validate().unwrap_err().starts_with("EMPTY_EVIDENCE:"));
            }
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R106.10
    #[test]
    fn a_statement_names_each_tool_once_and_nothing_blank() {
        let tool = |name: &str| ToolDifference {
            tool: name.into(),
            served: true,
            effect: Some(StatedEffect::Destroy),
        };
        let with = |names: &[&str]| ConnectorStatement {
            differences: names.iter().map(|name| tool(name)).collect(),
            ..statement()
        };
        assert_eq!(with(&["a", "b"]).validate(), Ok(()));
        for bad in [with(&["a", "a"]), with(&[" "]), with(&["a\u{7}"])] {
            assert!(bad.validate().unwrap_err().starts_with("INVALID_ARGUMENT:"));
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R106.10
    #[test]
    fn a_statement_lists_every_tool_that_differs() {
        let mut row = statement();
        row.differences = (0..12_000)
            .map(|number| ToolDifference {
                tool: format!("tool_{number}"),
                served: true,
                effect: None,
            })
            .collect();
        assert_eq!(row.validate(), Ok(()));
    }
}
