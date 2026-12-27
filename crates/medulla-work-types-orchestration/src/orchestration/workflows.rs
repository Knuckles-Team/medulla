//! Workflow registration identity and registry model (MEDULLA-DECISION-ENGINE-R166.1).
//!
//! This is the serializable type-level registry state. Engine initialization and
//! served invocation are owned by the runtime layer.

use medulla_types_contract::plan_step::StepAgent;
use medulla_types_contract::reasoning::StepReasoning;
use medulla_types_contract::start_order::{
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
    /// The `sha256:` digest of the engine over the content of the registration
    /// ([`WorkflowRegistrationEntry::digest_of_content`]). On `Register` it is absent or the
    /// same digest; everywhere else it is stated.
    #[serde(default)]
    pub content_digest: String,
}

impl WorkflowIdentity {
    /// The workflow and the version are named.
    pub fn validate_names(&self) -> Result<(), WorkflowRegistryError> {
        if self.workflow_id.trim().is_empty() {
            return Err(WorkflowRegistryError::WorkflowIdMissing);
        }
        if self.version.trim().is_empty() {
            return Err(WorkflowRegistryError::VersionMissing);
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), WorkflowRegistryError> {
        self.validate_names()?;
        let digest = self
            .content_digest
            .strip_prefix("sha256:")
            .ok_or(WorkflowRegistryError::ContentDigestInvalid)?;
        medulla_types_contract::contract::Digest256::parse(digest)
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
        use medulla_types_contract::contract::ServerErrorCode as Code;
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

/// Whose a registration is, as the one who asks sees it (MEDULLA-DECISION-ENGINE-R166.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum WorkflowOwner {
    /// The one who asks: nobody else reads it, unless it is shared.
    Mine,
    /// The tenant: every member reads it, the process and an administrator write it.
    Tenant,
    /// Another person, who shared it with the one who asks. Never sent on `Register`.
    Shared,
}

/// Who holds a registration: a person of a tenant, or the tenant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkflowHolder<'a> {
    pub tenant_scope: &'a str,
    /// `None` is the tenant.
    pub person: Option<&'a str>,
}

impl WorkflowHolder<'_> {
    /// The opaque name of the holder. It names no person, and the names of two holders differ.
    pub fn reference(&self) -> String {
        medulla_query_types::solve_scalar::digest_text(
            "medulla/workflow-holder/v1",
            &(self.tenant_scope, self.person),
        )
    }

    /// The node of one version of a workflow of this holder.
    pub fn node_id(&self, workflow_id: &str, version: &str) -> String {
        workflow_node_id(&self.reference(), workflow_id, version)
    }
}

/// The node of one version of a workflow. It names the version and not its content, so a version
/// has one content; it is a digest, so no two workflows meet in one node and none can be read
/// from it.
fn workflow_node_id(owner_ref: &str, workflow_id: &str, version: &str) -> String {
    let digest = medulla_query_types::solve_scalar::digest_text(
        "medulla/workflow-version/v1",
        &(owner_ref, workflow_id, version),
    );
    format!("workflow:{digest}")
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
    /// Whose it is. On `Register` absent means `mine` for a person and `tenant` for the process.
    /// The engine always answers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<WorkflowOwner>,
    /// The opaque name of the one who holds it, which tells two workflows of one name apart. The
    /// engine answers it; on `Register` it is absent or the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_ref: Option<String>,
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

    /// The steps in the order of their ids, with what each depends on and is served by in order.
    fn ordered_steps(&self) -> Vec<WorkflowStep> {
        let mut steps = self.steps.clone();
        for step in &mut steps {
            step.depends_on.sort();
            step.served_by.sort();
        }
        steps.sort_by(|a, b| a.step_id.cmp(&b.step_id));
        steps
    }

    /// The digest over the steps in the order of their ids, with the dependencies of each in
    /// order; `None` for a registration without steps (MEDULLA-DECISION-ENGINE-R166.8).
    pub fn digest_of_steps(&self) -> Option<String> {
        if self.steps.is_empty() {
            return None;
        }
        Some(medulla_query_types::solve_scalar::digest_text(
            "medulla/workflow-steps/v1",
            &self.ordered_steps(),
        ))
    }

    /// The digest over everything a version says: its names, its summary and, whatever the order
    /// they were declared in, its questions, steps and skills
    /// (MEDULLA-DECISION-ENGINE-R166.10). The holder and the lifecycle are not content.
    pub fn digest_of_content(&self) -> String {
        let mut questions = self.questions.clone();
        questions.sort();
        let mut skills = self.skills.clone();
        skills.sort_by(|a, b| a.component_id.cmp(&b.component_id));
        medulla_query_types::solve_scalar::digest_text(
            "medulla/workflow-content/v1",
            &(
                &self.identity.workflow_id,
                &self.identity.version,
                &self.summary,
                questions,
                self.ordered_steps(),
                skills,
            ),
        )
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

    /// The graph node this registration is stored as. A registration the engine did not answer
    /// has no holder and so no node of its own.
    pub fn node_id(&self) -> String {
        workflow_node_id(
            self.owner_ref.as_deref().unwrap_or_default(),
            &self.identity.workflow_id,
            &self.identity.version,
        )
    }

    /// The tenant graph node properties this registration is stored as. The row of a person is
    /// private, that of the tenant is read by its members.
    pub fn node_properties(
        &self,
        tenant_id: &str,
        holder: WorkflowHolder<'_>,
    ) -> serde_json::Value {
        let mut row = serde_json::json!({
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
            SHARED_SCOPE: if holder.person.is_some() { "private" } else { "org" },
        });
        if let Some(person) = holder.person {
            row[OWNER_ID] = person.into();
        }
        row
    }

    /// Read a registration back from stored node properties for `reader`; `None` when the
    /// node is not a workflow registration.
    pub fn from_node_properties(
        properties: &serde_json::Map<String, serde_json::Value>,
        reader: Option<&str>,
    ) -> Option<Self> {
        let text = |key: &str| properties.get(key)?.as_str().map(str::to_string);
        if text("type")? != WORKFLOW_NODE_TYPE {
            return None;
        }
        let (owner_scope, person) = (text("owner_scope")?, text(OWNER_ID));
        let owner = match person.as_deref() {
            None => WorkflowOwner::Tenant,
            person if person == reader => WorkflowOwner::Mine,
            Some(_) => WorkflowOwner::Shared,
        };
        let holder = WorkflowHolder {
            tenant_scope: &owner_scope,
            person: person.as_deref(),
        };
        let mut entry = Self {
            owner: Some(owner),
            owner_ref: Some(holder.reference()),
            identity: WorkflowIdentity {
                workflow_id: text("workflow_id")?,
                version: text("version")?,
                content_digest: text("content_digest")?,
            },
            owner_scope: owner_scope.clone(),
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
/// The row keys that say who reads a stored registration.
const OWNER_ID: &str = "_owner_id";
const SHARED_SCOPE: &str = "_shared_scope";

/// Answer a `Read` of `identity` by `reader`, a person of the tenant or the process
/// (MEDULLA-DECISION-ENGINE-R166.10).
///
/// `row` gives the properties of a node and `rows` those of every registration, both only when
/// the reader may see them. The own registration comes first, then that of the tenant, then one
/// that another person shared. An identity names its content, so two of them say the same. An
/// unknown identity and one the reader may not see refuse alike, and no default is returned.
pub fn read_registration(
    row: impl Fn(&str) -> Option<serde_json::Map<String, serde_json::Value>>,
    rows: impl FnOnce() -> Vec<serde_json::Map<String, serde_json::Value>>,
    reader: WorkflowHolder<'_>,
    identity: &WorkflowIdentity,
) -> Result<WorkflowRegistrationEntry, WorkflowRegistryError> {
    identity.validate()?;
    let wanted = |row: serde_json::Map<String, serde_json::Value>| {
        WorkflowRegistrationEntry::from_node_properties(&row, reader.person)
            .filter(|entry| entry.owner_scope == reader.tenant_scope && entry.identity == *identity)
    };
    let tenant = WorkflowHolder {
        person: None,
        ..reader
    };
    let own = [reader, tenant].into_iter().find_map(|holder| {
        row(&holder.node_id(&identity.workflow_id, &identity.version)).and_then(wanted)
    });
    own.or_else(|| {
        let shared = rows().into_iter().filter_map(wanted);
        shared.min_by(|a, b| a.owner_ref.cmp(&b.owner_ref))
    })
    .ok_or(WorkflowRegistryError::IdentityUnknown)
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
