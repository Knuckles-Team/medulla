//! What a person who wrote an agent says it may do (MEDULLA-TYPED-PACKS-R106.14).
//!
//! The engine keeps these statements, binds them into the definition digest and hands them on
//! from a template to its instance. It does NOT enforce them: they are free text, and what an
//! agent does happens outside the engine. Whoever runs the agent applies them or does not run it.
//! The rights of the caller are judged by the engine whatever is written here.

use serde::{Deserialize, Serialize};
use sha2::Sha256;

use super::{put_refs, put_text, validate_each_ref};

/// Who applies the guardrails of an agent. The one value says that the engine does not, so that a
/// reader of an answer sees it beside them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum GuardrailEnforcement {
    /// The program that runs the agent has to apply them; the engine only states them.
    #[default]
    ByTheRunnerNotTheEngine,
}

/// The limits somebody wrote for an agent. The engine does not enforce them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentGuardrails {
    /// What needs the approval of a person first, as it was written.
    #[serde(default)]
    pub approval_required: Vec<String>,
    /// What the agent must never do, as it was written.
    #[serde(default)]
    pub never: Vec<String>,
    /// Who applies them: not the engine.
    #[serde(default)]
    pub enforcement: GuardrailEnforcement,
}

/// The data an agent says it uses. It grants nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentDataUse {
    #[serde(default)]
    pub reads: Vec<String>,
    #[serde(default)]
    pub writes: Vec<String>,
}

/// What is written about how an agent behaves. The engine carries it and enforces none of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentConduct {
    /// Its limits; NOT enforced by the engine.
    #[serde(default)]
    pub guardrails: AgentGuardrails,
    /// The data it says it uses.
    #[serde(default)]
    pub data: AgentDataUse,
    /// What it hands back, in words.
    #[serde(default)]
    pub outputs: Vec<String>,
}

impl AgentConduct {
    /// Every list with the name a refusal uses, in the order of the digest.
    fn lists(&self) -> [(&'static str, &[String]); 5] {
        [
            ("approval_required", &self.guardrails.approval_required),
            ("never", &self.guardrails.never),
            ("data reads", &self.data.reads),
            ("data writes", &self.data.writes),
            ("outputs", &self.outputs),
        ]
    }

    /// The first statement of `limits` that this one lacks, or the first use of data beyond it. A
    /// use that is not stated is beyond one that is.
    pub fn looser_than(&self, limits: &Self) -> Option<String> {
        let (own, all) = (self.lists(), limits.lists());
        for ((name, own), (_, limits)) in own.into_iter().zip(all).take(4) {
            let is_limit = matches!(name, "approval_required" | "never");
            let (few, many) = if is_limit {
                (own, limits)
            } else {
                (limits, own)
            };
            if let Some(more) = many.iter().find(|one| !few.contains(one)) {
                return Some(format!("{name}: {more}"));
            }
            if !is_limit && own.is_empty() && !limits.is_empty() {
                return Some(format!("{name} is not stated"));
            }
        }
        None
    }

    /// The bytes of every written statement, which count against the size of the agent.
    pub(super) fn written_bytes(&self) -> usize {
        let lists = self.lists().into_iter();
        lists.flat_map(|(_, list)| list).map(String::len).sum()
    }

    /// Refuse a statement that is empty, too long or written twice.
    pub fn validate(&self) -> Result<(), String> {
        self.lists()
            .into_iter()
            .try_for_each(|(field, list)| validate_each_ref(field, list))
    }

    /// Whether nothing is written. Such an agent is stored and digested as one from before there
    /// was anything to write.
    pub fn is_empty(&self) -> bool {
        self.lists().into_iter().all(|(_, list)| list.is_empty())
    }

    pub(super) fn put(&self, hasher: &mut Sha256) {
        if self.is_empty() {
            return;
        }
        put_text(hasher, "conduct");
        for (_, list) in self.lists() {
            put_refs(hasher, list);
        }
    }
}
