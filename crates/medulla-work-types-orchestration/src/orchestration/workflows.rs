//! Workflow registration identity and registry model (MEDULLA-DECISION-ENGINE-R166.1).
//!
//! This is the serializable type-level registry state. Engine initialization and
//! served invocation are owned by the runtime layer.

use medulla_method_contract::plan_step::StepAgent;
use medulla_method_contract::reasoning::StepReasoning;
use medulla_method_contract::start_order::{
    start_order, timetable, OrderedStep, StepTimetable, MAX_PLAN_STEPS,
};
use serde::{Deserialize, Serialize};

/// Identity of one immutable workflow definition.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkflowIdentity {
    pub workflow_id: String,
    pub version: String,
    /// Canonical `sha256:` digest of the workflow content.
    pub content_digest: String,
}

impl WorkflowIdentity {
    pub fn validate(&self) -> Result<(), WorkflowRegistryError> {
        if self.workflow_id.trim().is_empty() {
            return Err(WorkflowRegistryError::WorkflowIdMissing);
        }
        if self.version.trim().is_empty() {
            return Err(WorkflowRegistryError::VersionMissing);
        }
        let digest = self
            .content_digest
            .strip_prefix("sha256:")
            .ok_or(WorkflowRegistryError::ContentDigestInvalid)?;
        medulla_method_contract::contract::Digest256::parse(digest)
            .map_err(|_| WorkflowRegistryError::ContentDigestInvalid)?;
        Ok(())
    }
}

/// The registered workflow data is its identity; content is addressed by digest.
pub type WorkflowRegistration = WorkflowIdentity;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum WorkflowRegistryError {
    WorkflowIdMissing,
    VersionMissing,
    ContentDigestInvalid,
    IdentityUnknown,
    /// The workflow exists but its owner scope is not the caller's.
    Unauthorized,
}

impl WorkflowRegistryError {
    /// The registered `ServerErrorCode` token this refusal is reported under
    /// (MEDULLA-DECISION-ENGINE-R166.4).
    pub fn code(self) -> &'static str {
        use medulla_method_contract::contract::ServerErrorCode as Code;
        match self {
            Self::WorkflowIdMissing => Code::WorkflowIdMissing,
            Self::VersionMissing => Code::WorkflowVersionMissing,
            Self::ContentDigestInvalid => Code::WorkflowDigestInvalid,
            Self::IdentityUnknown => Code::WorkflowIdentityUnknown,
            Self::Unauthorized => Code::WorkflowUnauthorized,
        }
        .as_str()
    }
}

/// Where a registered workflow stands (MEDULLA-DECISION-ENGINE-R166.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum WorkflowLifecycle {
    Active,
    Withdrawn,
    Stale,
}

impl WorkflowLifecycle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Withdrawn => "withdrawn",
            Self::Stale => "stale",
        }
    }
}

/// Most steps one registration may declare.
pub const MAX_WORKFLOW_STEPS: usize = MAX_PLAN_STEPS;
/// Most example questions one registration may state, and the most bytes of one of them and of
/// the summary.
pub const MAX_WORKFLOW_QUESTIONS: usize = 256;
pub const MAX_WORKFLOW_TEXT_BYTES: usize = 16 * 1024;
/// Most assets one step may name.
pub const MAX_STEP_ASSETS: usize = 64;

/// One step of the registered definition, declared for the metadata catalog
/// (MEDULLA-TYPED-PACKS-R108.6). The step names the assets that serve it, by absolute
/// IRI: the agent versions and tools it runs. The definition body stays addressed by its
/// digest; a step is a catalog descriptor, not a copy of the body.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkflowStep {
    /// The step id, unique within the definition.
    pub step_id: String,
    /// Absolute IRIs of the agent version and tool assets that serve this step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub served_by: Vec<String>,
    /// The steps that must have ended before this one starts (MEDULLA-DECISION-ENGINE-R166.8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    /// The expected duration in milliseconds, positive when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
    /// The wish for the reasoning of the model that runs the step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<StepReasoning>,
    /// What the agent of the step is asked to do (MEDULLA-DECISION-ENGINE-R166.9). A step with an
    /// agent has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// The agent that runs the step, pinned to one definition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<StepAgent>,
    /// Whether the step changes something outside its run; absent is not stated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<bool>,
}

impl WorkflowStep {
    fn ordered(&self) -> OrderedStep {
        OrderedStep {
            step_id: self.step_id.clone(),
            depends_on: self.depends_on.clone(),
            duration_ms: self.duration_ms,
            priority_weight: None,
        }
    }
}

/// Most skills one registration may declare.
pub const MAX_WORKFLOW_SKILLS: usize = 256;
/// The only `kind` of a declared skill, the wire name of the skill component kind.
pub const WORKFLOW_SKILL_KIND: &str = "skill";

/// One skill the workflow runs, pinned by the definition digest of its revision
/// (MEDULLA-DECISION-ENGINE-R166.7). The three fields are those of a
/// `ComponentDependency` of kind `skill`, so a caller reads a registration's skills and
/// an agent library entry's skills the same way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkflowSkill {
    pub component_id: String,
    /// Always `skill`.
    pub kind: String,
    pub definition_digest: String,
}

/// One served registration: the immutable identity, the scope that owns it and
/// its lifecycle state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkflowRegistrationEntry {
    pub identity: WorkflowIdentity,
    /// On `Register`, empty or the verified tenant scope; the engine stores the
    /// verified scope and refuses any other value.
    pub owner_scope: String,
    pub lifecycle: WorkflowLifecycle,
    /// What the workflow is for, in the words people ask with (MEDULLA-DECISION-ENGINE-R166.9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Questions the workflow answers, as people ask them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<String>,
    /// The steps of the definition: the catalog emitter reads them when the registration
    /// commits (R108.6), and the registration node keeps them, so `Read` answers them and the
    /// timetable is computed from them (R166.8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<WorkflowStep>,
    /// The digest of the engine over the steps, whatever order they were declared in; not the
    /// content digest of the definition. The engine answers it for a registration with steps.
    /// On `Register` it is absent or the same digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps_digest: Option<String>,
    /// The skills the workflow runs, stored on the registration node and answered by
    /// `Read` (R166.7). A run's attestation gate reads them from here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<WorkflowSkill>,
}

impl WorkflowRegistrationEntry {
    /// The summary and the example questions are bounded and not blank.
    pub fn validate_texts(&self) -> Result<(), String> {
        if self.questions.len() > MAX_WORKFLOW_QUESTIONS {
            return Err(format!(
                "INVALID_ARGUMENT: workflow questions: at most {MAX_WORKFLOW_QUESTIONS}"
            ));
        }
        let blank_or_long =
            |text: &String| text.trim().is_empty() || text.len() > MAX_WORKFLOW_TEXT_BYTES;
        if self
            .questions
            .iter()
            .chain(&self.summary)
            .any(blank_or_long)
        {
            return Err(format!(
                "INVALID_ARGUMENT: a workflow summary or question holds 1 to \
                 {MAX_WORKFLOW_TEXT_BYTES} bytes"
            ));
        }
        Ok(())
    }

    /// The declared skills are bounded, of kind `skill`, named and unique.
    pub fn validate_skills(&self) -> Result<(), String> {
        let invalid = |detail: String| format!("INVALID_ARGUMENT: workflow skills: {detail}");
        if self.skills.len() > MAX_WORKFLOW_SKILLS {
            return Err(invalid(format!("at most {MAX_WORKFLOW_SKILLS} skills")));
        }
        let mut seen = std::collections::BTreeSet::new();
        for skill in &self.skills {
            if skill.kind != WORKFLOW_SKILL_KIND {
                return Err(invalid(format!(
                    "skill {} has kind {}, not {WORKFLOW_SKILL_KIND}",
                    skill.component_id, skill.kind
                )));
            }
            if skill.component_id.trim().is_empty() || skill.definition_digest.trim().is_empty() {
                return Err(invalid(
                    "a skill names a component and a digest".to_string(),
                ));
            }
            if !seen.insert(skill.component_id.as_str()) {
                return Err(invalid(format!(
                    "skill {} is declared twice",
                    skill.component_id
                )));
            }
        }
        Ok(())
    }

    /// The digest over the steps in the order of their ids, with the dependencies of each in
    /// order; `None` for a registration without steps (MEDULLA-DECISION-ENGINE-R166.8).
    pub fn digest_of_steps(&self) -> Option<String> {
        if self.steps.is_empty() {
            return None;
        }
        let mut steps = self.steps.clone();
        for step in &mut steps {
            step.depends_on.sort();
            step.served_by.sort();
        }
        steps.sort_by(|a, b| a.step_id.cmp(&b.step_id));
        Some(medulla_query_types::solve_scalar::digest_text(
            "medulla/workflow-steps/v1",
            &steps,
        ))
    }

    /// The run of the stored steps with `places` places (MEDULLA-DECISION-ENGINE-R134.111.24).
    pub fn timetable(&self, places: u16) -> Result<StepTimetable, String> {
        if self.steps.is_empty() {
            return Err("INVALID_ARGUMENT: the registration declares no steps".to_string());
        }
        let steps: Vec<OrderedStep> = self.steps.iter().map(WorkflowStep::ordered).collect();
        steps_timetable(&steps, places)
    }

    /// The declared steps are bounded, named and unique, they depend on steps of the same
    /// definition without a cycle, and each served-by reference is non-empty. IRI shape is checked by the catalog emitter, which owns the links.
    pub fn validate_steps(&self) -> Result<(), String> {
        let invalid = |detail: String| format!("INVALID_ARGUMENT: workflow steps: {detail}");
        if self.steps.len() > MAX_WORKFLOW_STEPS {
            return Err(invalid(format!("at most {MAX_WORKFLOW_STEPS} steps")));
        }
        let mut seen = std::collections::BTreeSet::new();
        for step in &self.steps {
            if step.step_id.trim().is_empty() {
                return Err(invalid("a step id is empty".to_string()));
            }
            if !seen.insert(step.step_id.as_str()) {
                return Err(invalid(format!("step {} is declared twice", step.step_id)));
            }
            if step.served_by.len() > MAX_STEP_ASSETS
                || step.served_by.iter().any(|asset| asset.trim().is_empty())
            {
                return Err(invalid(format!(
                    "step {} names at most {MAX_STEP_ASSETS} non-empty assets",
                    step.step_id
                )));
            }
            if let Some(reasoning) = &step.reasoning {
                reasoning
                    .wish
                    .validate()
                    .map_err(|refused| invalid(format!("step {}: {refused}", step.step_id)))?;
            }
        }
        let ordered: Vec<OrderedStep> = self.steps.iter().map(WorkflowStep::ordered).collect();
        start_order(&ordered).map_err(|refused| invalid(refused.to_string()))?;
        if self.steps_digest.is_some() && self.steps_digest != self.digest_of_steps() {
            return Err(invalid(
                "steps_digest is not the digest of these steps".to_string(),
            ));
        }
        Ok(())
    }

    /// The graph node id a registration of `identity` is stored under.
    pub fn node_id(identity: &WorkflowIdentity) -> String {
        format!(
            "workflow:{}:{}:{}",
            identity.workflow_id, identity.version, identity.content_digest
        )
    }

    /// The tenant graph node properties this registration is stored as.
    pub fn node_properties(&self, tenant_id: &str) -> serde_json::Value {
        serde_json::json!({
            "type": WORKFLOW_NODE_TYPE,
            "workflow_id": self.identity.workflow_id,
            "version": self.identity.version,
            "content_digest": self.identity.content_digest,
            "owner_scope": self.owner_scope,
            "lifecycle": self.lifecycle.as_str(),
            medulla_types::tenant_identity::NODE_TENANT_PROPERTY: tenant_id,
            "skills": self.skills,
            "steps": self.steps,
            "summary": self.summary,
            "questions": self.questions,
        })
    }

    /// Read a registration back from stored node properties; `None` when the
    /// node is not a workflow registration.
    pub fn from_node_properties(
        properties: &serde_json::Map<String, serde_json::Value>,
    ) -> Option<Self> {
        let text = |key: &str| properties.get(key)?.as_str().map(str::to_string);
        if text("type")? != WORKFLOW_NODE_TYPE {
            return None;
        }
        let mut entry = Self {
            identity: WorkflowIdentity {
                workflow_id: text("workflow_id")?,
                version: text("version")?,
                content_digest: text("content_digest")?,
            },
            owner_scope: text("owner_scope")?,
            lifecycle: super::workflow_machine::WORKFLOW_MACHINE
                .state_from_stored(&text("lifecycle")?)?,
            summary: text("summary"),
            questions: match properties.get("questions") {
                Some(value) => serde_json::from_value(value.clone()).ok()?,
                None => Vec::new(),
            },
            steps: match properties.get("steps") {
                Some(value) => serde_json::from_value(value.clone()).ok()?,
                None => Vec::new(),
            },
            steps_digest: None,
            skills: match properties.get("skills") {
                Some(value) => serde_json::from_value(value.clone()).ok()?,
                None => Vec::new(),
            },
        };
        entry.steps_digest = entry.digest_of_steps();
        Some(entry)
    }
}

/// The graph node type of a stored registration.
pub const WORKFLOW_NODE_TYPE: &str = "WorkflowRegistration";

/// Answer a `Read` of `identity` from the stored node properties the caller can
/// see (`None` when no visible node exists), on behalf of `caller_scope`.
///
/// The visible registration is loaded into a [`WorkflowRegistry`] and read back
/// by exact identity, so an invalid or unknown identity refuses with the
/// registry's own error and no default workflow is ever returned. A registration
/// owned by another scope refuses [`WorkflowRegistryError::Unauthorized`].
pub fn read_registration(
    stored: Option<&serde_json::Map<String, serde_json::Value>>,
    caller_scope: &str,
    identity: &WorkflowIdentity,
) -> Result<WorkflowRegistrationEntry, WorkflowRegistryError> {
    let entry = stored.and_then(WorkflowRegistrationEntry::from_node_properties);
    let mut registry = WorkflowRegistry::default();
    if let Some(entry) = &entry {
        registry.register(entry.identity.clone())?;
    }
    registry.read(identity)?;
    let entry = entry.ok_or(WorkflowRegistryError::IdentityUnknown)?;
    if entry.owner_scope != caller_scope {
        return Err(WorkflowRegistryError::Unauthorized);
    }
    Ok(entry)
}

/// What a timetable is computed for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum TimetableSource {
    /// The stored steps of a registered workflow.
    Workflow { identity: WorkflowIdentity },
    /// The steps of a task plan, as its answer carries them.
    Steps { steps: Vec<OrderedStep> },
}

/// The run of a plan for a number of places, and which steps it was computed over.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkflowTimetable {
    /// The digest of the stored steps; absent for steps the caller stated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps_digest: Option<String>,
    /// When each step starts and ends.
    pub timetable: StepTimetable,
}

/// The run of `steps` with `places` places, as a served answer
/// (MEDULLA-DECISION-ENGINE-R134.111.24).
pub fn steps_timetable(steps: &[OrderedStep], places: u16) -> Result<StepTimetable, String> {
    if steps.is_empty() || steps.len() > MAX_WORKFLOW_STEPS {
        return Err(format!(
            "INVALID_ARGUMENT: a timetable is for 1 to {MAX_WORKFLOW_STEPS} steps"
        ));
    }
    timetable(steps, places).map_err(|refused| format!("INVALID_ARGUMENT: {refused}"))
}

/// One workflow registry operation (`Method::WorkflowRegistry`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum WorkflowRegistryOp {
    /// Store one registration; registering the same record again is a no-op.
    Register {
        registration: WorkflowRegistrationEntry,
    },
    /// Read one registration by exact identity.
    Read { identity: WorkflowIdentity },
    /// How the steps run with a number of places: a free place takes the ready step with the
    /// best start rank (MEDULLA-DECISION-ENGINE-R134.111.24). It starts and stores nothing.
    Timetable { of: TimetableSource, places: u16 },
}

impl WorkflowRegistryOp {
    /// Whether this operation changes durable state.
    pub fn is_mutation(&self) -> bool {
        matches!(self, Self::Register { .. })
    }
}

/// Deterministic, serializable registration records with exact-identity lookup.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkflowRegistry {
    registrations: Vec<WorkflowRegistration>,
}

impl WorkflowRegistry {
    pub fn register(
        &mut self,
        registration: WorkflowRegistration,
    ) -> Result<WorkflowRegistration, WorkflowRegistryError> {
        registration.validate()?;
        if !self.registrations.contains(&registration) {
            self.registrations.push(registration.clone());
            self.registrations.sort();
        }
        Ok(registration)
    }

    pub fn read(
        &self,
        identity: &WorkflowIdentity,
    ) -> Result<&WorkflowRegistration, WorkflowRegistryError> {
        identity.validate()?;
        self.registrations
            .iter()
            .find(|registration| *registration == identity)
            .ok_or(WorkflowRegistryError::IdentityUnknown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity() -> WorkflowIdentity {
        WorkflowIdentity {
            workflow_id: "summarize".into(),
            version: "1.2.0".into(),
            content_digest: format!("sha256:{}", "a".repeat(64)),
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R166.1
    #[test]
    fn registration_round_trips_and_reads_by_exact_identity() {
        let expected = identity();
        let mut registry = WorkflowRegistry::default();
        assert_eq!(registry.register(expected.clone()), Ok(expected.clone()));
        let encoded = serde_json::to_string(&registry).unwrap();
        let restored: WorkflowRegistry = serde_json::from_str(&encoded).unwrap();
        let read = restored.read(&expected).unwrap();
        assert_eq!(read.workflow_id, expected.workflow_id);
        assert_eq!(read.version, expected.version);
        assert_eq!(read.content_digest, expected.content_digest);
    }

    // spec: MEDULLA-DECISION-ENGINE-R166.1
    #[test]
    fn invalid_or_unknown_identity_is_typed_refusal() {
        let mut registry = WorkflowRegistry::default();
        let mut invalid = identity();
        invalid.workflow_id.clear();
        assert_eq!(
            registry.register(invalid),
            Err(WorkflowRegistryError::WorkflowIdMissing)
        );
        let mut invalid = identity();
        invalid.version.clear();
        assert_eq!(
            registry.register(invalid),
            Err(WorkflowRegistryError::VersionMissing)
        );
        let mut invalid = identity();
        invalid.content_digest.clear();
        assert_eq!(
            registry.register(invalid),
            Err(WorkflowRegistryError::ContentDigestInvalid)
        );
        assert_eq!(
            registry.read(&identity()),
            Err(WorkflowRegistryError::IdentityUnknown)
        );
    }
}
