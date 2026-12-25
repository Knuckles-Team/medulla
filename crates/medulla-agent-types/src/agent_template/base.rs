//! The agent a template describes, and what of it is left to the installation
//! (MEDULLA-TYPED-PACKS-R106.14).
//!
//! A template that comes with a connector can not know which model an installation runs or which
//! policy holds there. It says so with a value of its own, [`TemplateModel::InstallationDefault`]
//! or [`TemplatePolicy::InstallationDefault`], never with an empty or made-up pin. An agent has no
//! such value: [`TemplateBase::bind`] is the one way from here to an agent, it refuses without the
//! defaults it needs, and it notes in the instance what it put in.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::agent_component::ComponentDependency;
use crate::agent_library::{
    put_opt_text, put_text, AgentLibraryEntryDraft, AgentParts, AgentRuntimeContract,
};

/// The refusal of a start that brings no value for what the template leaves to the installation.
pub(super) const DEFAULT_CODE: &str = "TEMPLATE_DEFAULT_UNRESOLVED";
/// The refusal of a start whose policy is not the one the engine is under.
pub(super) const STALE_CODE: &str = "TEMPLATE_DEFAULT_STALE";
/// The refusal of a template that can not be started.
pub(super) const BLOCKED_CODE: &str = "TEMPLATE_NOT_STARTABLE";

/// One model, pinned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TemplateModelPin {
    pub model_profile: ComponentDependency,
    /// The model the profile names.
    pub model_identity: String,
}

/// The model of a template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum TemplateModel {
    /// This model, resolved in the write as every pin is.
    Pinned(TemplateModelPin),
    /// The model the installation uses when nothing else is said.
    InstallationDefault,
}

/// The policy an agent of a template is made under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum TemplatePolicy {
    /// Exactly this policy.
    Pinned { policy_digest: String },
    /// The policy of the installation when the agent is made.
    InstallationDefault,
}

/// What an installation uses when a template leaves it open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TemplateDefaults {
    /// The engine takes the name of the model from the published profile, whatever is named here.
    pub model: TemplateModelPin,
    /// The policy the engine is under now; another one is refused.
    pub policy_digest: String,
}

/// The defaults one instance took. A value the template pinned itself is absent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ResolvedDefaults {
    #[serde(default)]
    pub model: Option<TemplateModelPin>,
    #[serde(default)]
    pub policy_digest: Option<String>,
}

/// Why a template can not be started. Closed: a reader shows the reason, it does not guess it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum TemplateBlock {
    /// Its prompt describes the agent with a word the engine does not know. The template names it.
    UnknownWord,
    /// Its prompt takes arguments, and a template has no place for them.
    PromptArguments,
    /// The pack holds none of the tools its prompt names.
    NoTool,
    /// The pack holds none of the skills its prompt names.
    NoSkill,
    /// The pack holds no ontology.
    NoOntology,
}

impl TemplateBlock {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnknownWord => "unknown_word",
            Self::PromptArguments => "prompt_arguments",
            Self::NoTool => "no_tool",
            Self::NoSkill => "no_skill",
            Self::NoOntology => "no_ontology",
        }
    }
}

/// Where a template comes from, which decides who may change it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum TemplateOrigin {
    /// Somebody published it.
    #[default]
    Request,
    /// The engine derived it from a prompt of a connector pack: only an import changes it.
    PackPrompt { connector: String, prompt: String },
}

/// The agent of a template: an [`AgentLibraryEntryDraft`] whose model and policy may be left to
/// the installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TemplateBase {
    pub agent_id: String,
    pub package_id: String,
    pub version: String,
    pub role: String,
    pub role_digest: String,
    pub system_prompt: ComponentDependency,
    pub tools: Vec<ComponentDependency>,
    pub skills: Vec<ComponentDependency>,
    pub model: TemplateModel,
    pub ontologies: Vec<ComponentDependency>,
    pub tenant_id: String,
    pub actor_scope: String,
    pub purpose_id: String,
    pub policy: TemplatePolicy,
    pub source_revision: String,
    pub source_revision_digest: String,
    #[serde(default, deserialize_with = "crate::agent_component::null_as_default")]
    pub runtime: AgentRuntimeContract,
}

impl TemplateBase {
    /// The base of a template whose agent is known in full. The provenance of an agent that came
    /// from a template is refused: a template of a template has no single origin.
    pub fn of(draft: AgentLibraryEntryDraft) -> Result<Self, String> {
        if draft.instantiated_from.is_some() {
            return Err(
                "agent template base cannot itself be a template instance: templates of \
                 templates would make an instance's provenance ambiguous"
                    .to_string(),
            );
        }
        Ok(Self {
            agent_id: draft.agent_id,
            package_id: draft.package_id,
            version: draft.version,
            role: draft.role,
            role_digest: draft.role_digest,
            system_prompt: draft.system_prompt,
            tools: draft.tools,
            skills: draft.skills,
            model: TemplateModel::Pinned(TemplateModelPin {
                model_profile: draft.model_profile,
                model_identity: draft.model_identity,
            }),
            ontologies: draft.ontologies,
            tenant_id: draft.tenant_id,
            actor_scope: draft.actor_scope,
            purpose_id: draft.purpose_id,
            policy: TemplatePolicy::Pinned {
                policy_digest: draft.policy_digest,
            },
            source_revision: draft.source_revision,
            source_revision_digest: draft.source_revision_digest,
            runtime: draft.runtime,
        })
    }

    /// The model profile the base pins; none when it leaves the model to the installation.
    pub fn model_profile(&self) -> Option<&ComponentDependency> {
        self.model_pin().map(|pin| &pin.model_profile)
    }

    fn model_pin(&self) -> Option<&TemplateModelPin> {
        match &self.model {
            TemplateModel::Pinned(pin) => Some(pin),
            TemplateModel::InstallationDefault => None,
        }
    }

    fn policy_pin(&self) -> Option<&str> {
        match &self.policy {
            TemplatePolicy::Pinned { policy_digest } => Some(policy_digest),
            TemplatePolicy::InstallationDefault => None,
        }
    }

    fn parts(&self) -> AgentParts<'_> {
        AgentParts {
            key: (&self.tenant_id, &self.agent_id),
            texts: [
                ("package_id", &self.package_id),
                ("version", &self.version),
                ("role", &self.role),
                ("actor_scope", &self.actor_scope),
                ("purpose_id", &self.purpose_id),
                ("source_revision", &self.source_revision),
            ],
            digests: [
                ("role_digest", &self.role_digest),
                ("source_revision_digest", &self.source_revision_digest),
            ],
            system_prompt: &self.system_prompt,
            model: self
                .model_pin()
                .map(|pin| (&pin.model_profile, pin.model_identity.as_str())),
            policy_digest: self.policy_pin(),
            tools: &self.tools,
            skills: &self.skills,
            ontologies: &self.ontologies,
            runtime: &self.runtime,
        }
    }

    /// Every component the base pins. A model left to the installation is none.
    pub fn dependencies(&self) -> Vec<&ComponentDependency> {
        self.parts().dependencies()
    }

    /// Whether the base can stand. A template that is not startable may lack parts.
    pub(super) fn validate(&self, startable: bool) -> Result<(), String> {
        self.parts().validate(!startable)
    }

    /// The agent of this base, with the values of `given` where the base leaves them open, and
    /// which of them were used.
    pub(super) fn bind(
        &self,
        agent_id: &str,
        given: &ResolvedDefaults,
    ) -> Result<(AgentLibraryEntryDraft, ResolvedDefaults), String> {
        let missing = |what: &str| {
            format!(
                "{DEFAULT_CODE}: the template leaves its {what} to the installation, and the \
                 request brings no default for it"
            )
        };
        let mut resolved = ResolvedDefaults::default();
        let model = match self.model_pin() {
            Some(pin) => pin.clone(),
            None => {
                resolved.model.clone_from(&given.model);
                given.model.clone().ok_or_else(|| missing("model"))?
            }
        };
        let policy_digest = match self.policy_pin() {
            Some(pinned) => pinned.to_string(),
            None => {
                resolved.policy_digest.clone_from(&given.policy_digest);
                let policy = given.policy_digest.clone();
                policy.ok_or_else(|| missing("policy"))?
            }
        };
        let draft = AgentLibraryEntryDraft {
            agent_id: agent_id.to_string(),
            package_id: self.package_id.clone(),
            version: self.version.clone(),
            role: self.role.clone(),
            role_digest: self.role_digest.clone(),
            system_prompt: self.system_prompt.clone(),
            tools: self.tools.clone(),
            skills: self.skills.clone(),
            model_profile: model.model_profile,
            model_identity: model.model_identity,
            ontologies: self.ontologies.clone(),
            tenant_id: self.tenant_id.clone(),
            actor_scope: self.actor_scope.clone(),
            purpose_id: self.purpose_id.clone(),
            policy_digest,
            source_revision: self.source_revision.clone(),
            source_revision_digest: self.source_revision_digest.clone(),
            runtime: self.runtime.clone(),
            instantiated_from: None,
        };
        Ok((draft, resolved))
    }

    /// The digest of the base, so that the identity of a template moves with its agent.
    pub(super) fn digest(&self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        self.parts().put(&mut hasher);
        hasher.finalize().into()
    }
}

impl From<Option<&TemplateDefaults>> for ResolvedDefaults {
    fn from(given: Option<&TemplateDefaults>) -> Self {
        Self {
            model: given.map(|given| given.model.clone()),
            policy_digest: given.map(|given| given.policy_digest.clone()),
        }
    }
}

impl ResolvedDefaults {
    /// Whether the template left nothing open.
    pub fn is_empty(&self) -> bool {
        self.model.is_none() && self.policy_digest.is_none()
    }

    pub(crate) fn put(&self, hasher: &mut Sha256) {
        let model = self.model.as_ref();
        let profile = model.map(|model| &model.model_profile);
        put_opt_text(hasher, profile.map(|pin| pin.component_id.as_str()));
        put_opt_text(hasher, profile.map(|pin| pin.definition_digest.as_str()));
        put_opt_text(hasher, model.map(|model| model.model_identity.as_str()));
        put_opt_text(hasher, self.policy_digest.as_deref());
    }
}

impl TemplateOrigin {
    pub(super) fn put(&self, hasher: &mut Sha256) {
        match self {
            Self::Request => put_text(hasher, "request"),
            Self::PackPrompt { connector, prompt } => {
                put_text(hasher, "pack_prompt");
                put_text(hasher, connector);
                put_text(hasher, prompt);
            }
        }
    }
}
