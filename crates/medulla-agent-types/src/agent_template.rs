//! Parameterized agents (RF-ADR-008 item C).
//!
//! A template is *a published agent plus declared axes of variation*: the same
//! role on a cheaper model, the same research agent against a different search
//! tool. It is deliberately NOT a partially-specified agent.
//!
//! # Why a template is a complete base plus substitutions
//!
//! The obvious design is holes — sentinel values in the draft that instantiation
//! fills in. It was rejected: a draft with `"${model}"` where a
//! [`crate::agent_component::ComponentDependency`] belongs is not a valid draft,
//! so `validate()` would have to be relaxed to accept it, and every reader
//! downstream would have to know which fields might be sentinels. The type would
//! stop meaning what it says.
//!
//! So a template carries a base draft that is valid on its own — it already
//! names a real model, a real prompt, real tools — and declares which of those
//! components a caller may REPLACE. That gives three properties worth having:
//!
//! * the base is runnable as-is, so a template always has a working default.
//!   What only an installation knows, its model and its policy, may be left to
//!   it by a value of the type ([`base::TemplateModel`]), never by a sentinel;
//! * `validate()` keeps its meaning everywhere, with no sentinel-aware readers;
//! * instantiation is total — apply substitutions to something valid and the
//!   result is valid, or the substitution itself was refused.
//!
//! # The property that keeps delegation one code path
//!
//! Instantiating a template yields an ordinary [`crate::agent_library::AgentLibraryEntry`]
//! whose `definition_digest` covers the **bound** values. An instance is
//! therefore admitted, delegated, pinned and traversed exactly like a
//! hand-published agent — no template-aware branch anywhere downstream.
//!
//! The one thing an instance does carry is [`TemplateInstanceRef`]: which
//! template, at which revision, with which bindings. Not for execution — for the
//! same reason L1 exists at all, so "which agents came from this template?" is a
//! traversal rather than a guess.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

use crate::agent_component::{AgentComponentKind, ComponentDependency};
use crate::agent_library::agent_library_machine::{
    lifecycle_refusal_text, AgentLibraryEvent, LifecycleFacts,
};
use crate::agent_library::conduct::AgentConduct;
use crate::agent_library::{AgentLibraryEntryDraft, AgentLibraryLifecycle};
use medulla_types::tenant_cursor::CursorFamily;
use medulla_types_contract::refusal_code::RefusalCode;

pub mod base;

pub use base::{
    ResolvedDefaults, TemplateBase, TemplateBlock, TemplateDefaults, TemplateModel,
    TemplateModelPin, TemplateOrigin, TemplatePolicy,
};

/// Validate the text header every agent-hierarchy definition carries -- its id,
/// version, tenant, actor scope and purpose, in that order -- with the calling
/// layer's own text validator, so each refuses in its own words. A macro so each
/// field name is `stringify!`d from the field it reads and the two cannot drift.
///
/// `#[macro_export]`: the agent-graph crate validates its own drafts with this
/// same macro, so the definition header cannot drift between layers. It is
/// defined here, above every use, because a `macro_rules!` macro is only in
/// textual scope from its definition onward.
#[macro_export]
macro_rules! validate_definition_texts {
    ($draft:expr, $id:ident, $validate_text:path) => {{
        let draft = $draft;
        [
            (stringify!($id), &draft.$id),
            (stringify!(version), &draft.version),
            (stringify!(tenant_id), &draft.tenant_id),
            (stringify!(actor_scope), &draft.actor_scope),
            (stringify!(purpose_id), &draft.purpose_id),
        ]
        .into_iter()
        .try_for_each(|(field, value)| $validate_text(field, value))
    }};
}

/// An instantiate binding would give the instance more than its template
/// allows: a parameter the template does not declare, a component of another
/// kind than the parameter takes, or a change to the template's budget.
const WIDENS_CODE: &str = "BINDING_WIDENS_TEMPLATE";
pub const BINDING_WIDENS_TEMPLATE: RefusalCode = RefusalCode::new(WIDENS_CODE);

/// A template leaves its model or its policy to the installation, and the request that binds it
/// brings no default (MEDULLA-TYPED-PACKS-R106.14).
pub const TEMPLATE_DEFAULT_UNRESOLVED: RefusalCode = RefusalCode::new(base::DEFAULT_CODE);
/// The request that binds a template names a policy the engine is not under
/// (MEDULLA-TYPED-PACKS-R106.14).
pub const TEMPLATE_DEFAULT_STALE: RefusalCode = RefusalCode::new(base::STALE_CODE);
const DIFFERS_CODE: &str = "INSTANCE_DIFFERS_FROM_TEMPLATE";
/// An agent says it was made of a template and is not what the template gives
/// (MEDULLA-TYPED-PACKS-R106.14).
pub const INSTANCE_DIFFERS_FROM_TEMPLATE: RefusalCode = RefusalCode::new(DIFFERS_CODE);
/// The template states why no agent can be made of it (MEDULLA-TYPED-PACKS-R106.14).
pub const TEMPLATE_NOT_STARTABLE: RefusalCode = RefusalCode::new(base::BLOCKED_CODE);
const PACK_OWNED_CODE: &str = "TEMPLATE_OF_A_PACK";
/// A request publishes or retires a template that belongs to a connector pack; only an import of
/// the pack changes it (MEDULLA-TYPED-PACKS-R106.14).
pub const TEMPLATE_OF_A_PACK: RefusalCode = RefusalCode::new(PACK_OWNED_CODE);

/// The refusal table of the template surface.
pub const REFUSALS: &[RefusalCode] = &[
    BINDING_WIDENS_TEMPLATE,
    TEMPLATE_DEFAULT_UNRESOLVED,
    TEMPLATE_DEFAULT_STALE,
    INSTANCE_DIFFERS_FROM_TEMPLATE,
    TEMPLATE_NOT_STARTABLE,
    TEMPLATE_OF_A_PACK,
];

impl TemplateOrigin {
    /// The connector whose pack brought the template.
    pub fn connector(&self) -> Option<&str> {
        match self {
            Self::Request => None,
            Self::PackPrompt { connector, .. } => Some(connector.as_str()),
        }
    }
}

/// Refuse a request that writes the template of a connector pack.
pub fn refuse_pack_owned(template_id: &str, origin: &TemplateOrigin) -> Result<(), String> {
    match origin {
        TemplateOrigin::Request => Ok(()),
        TemplateOrigin::PackPrompt { connector, .. } => Err(format!(
            "{PACK_OWNED_CODE}: agent template '{template_id}' belongs to the pack of connector \
             '{connector}'; only an import of the pack changes it"
        )),
    }
}

/// Refuse a request that publishes a template a pack could hold: one of a pack, or one whose id
/// has the form `<connector>/<prompt>`, which belongs to the packs.
pub fn refuse_pack_form(template_id: &str, origin: &TemplateOrigin) -> Result<(), String> {
    refuse_pack_owned(template_id, origin)?;
    if template_id.contains('/') {
        return Err(format!(
            "{PACK_OWNED_CODE}: agent template '{template_id}' has the id of a prompt of a \
             connector pack; an id a request publishes has no '/'"
        ));
    }
    Ok(())
}

/// The defaults of a request name `given` where the engine is under `current`.
pub fn refuse_stale_policy(given: Option<&str>, current: &str) -> Result<(), String> {
    match given {
        Some(given) if given != current => Err(format!(
            "{}: the agent is made under policy '{given}', and the engine is under '{current}'; \
             make it of its template again",
            base::STALE_CODE
        )),
        _ => Ok(()),
    }
}

/// Most templates one listing page may carry.
pub const MAX_TEMPLATE_LIST_LIMIT: u32 = 256;
/// Longest opaque template-listing cursor a caller may hand back.
pub const MAX_TEMPLATE_LIST_CURSOR_BYTES: usize = 16 * 1024;

const LIST_CURSOR: CursorFamily = CursorFamily {
    domain: b"au-eg/agent-template-list-cursor/v1",
    max_bytes: MAX_TEMPLATE_LIST_CURSOR_BYTES,
    noun: "agent template list",
};

/// Mint the opaque cursor that resumes a template listing after `template_id`.
pub fn encode_template_list_cursor(tenant_id: &str, template_id: &str) -> String {
    LIST_CURSOR.encode(tenant_id, template_id)
}

/// Recover the resume template id from an opaque cursor, or refuse it by name.
pub fn decode_template_list_cursor(tenant_id: &str, cursor: &str) -> Result<String, String> {
    LIST_CURSOR.decode(tenant_id, cursor, |id| {
        validate_text("cursor template_id", id).is_ok()
    })
}

/// Read the tenant's current templates, one page at a time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentTemplateListRequest {
    pub tenant_id: String,
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub cursor: Option<String>,
}

impl AgentTemplateListRequest {
    /// Refuse a request outside its bounds.
    pub fn validate(&self) -> Result<(), String> {
        validate_text("tenant_id", &self.tenant_id)?;
        if let Some(limit) = self.limit {
            if limit == 0 || limit > MAX_TEMPLATE_LIST_LIMIT {
                return Err(format!(
                    "agent template list limit must be 1..={MAX_TEMPLATE_LIST_LIMIT}"
                ));
            }
        }
        if let Some(cursor) = &self.cursor {
            if cursor.is_empty() || cursor.len() > MAX_TEMPLATE_LIST_CURSOR_BYTES {
                return Err("agent template list cursor is outside its bound".to_string());
            }
        }
        Ok(())
    }

    /// The page size this request asks for, defaulted and already bounded.
    pub fn page_limit(&self) -> usize {
        self.limit
            .unwrap_or(MAX_TEMPLATE_LIST_LIMIT)
            .min(MAX_TEMPLATE_LIST_LIMIT) as usize
    }
}

/// One page of the tenant's templates, each as its head revision, in template
/// id order. A retired head is listed with its lifecycle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentTemplateListPage {
    pub templates: Vec<AgentTemplateEntry>,
    /// `Some` when more of the tenant remains; hand it back unmodified.
    #[serde(default)]
    pub next_cursor: Option<String>,
}

/// Advanced to 2 by the pre-freeze contract review. A template's digest folds
/// in its base agent's own digest, and that digest's domain moved
/// (`agent-library-definition/v4` -> `/v5`), so every template digest moved
/// with it. Bumping here is what makes a v1 template a typed rejection rather
/// than a template whose recorded digest silently no longer re-derives. 3
/// brought the origin, the open model and policy and the reason a template can
/// not be started.
pub const AGENT_TEMPLATE_SCHEMA_VERSION: u16 = 3;
/// Format-identity constant (RF-ADR-006), advanced with the schema version.
pub const AGENT_TEMPLATE_DIGEST_DOMAIN: &[u8] = b"au-eg/agent-template-definition/v3";

const MAX_TEXT_BYTES: usize = 4 * 1024;
const MAX_PARAMS: usize = 32;
const DIGEST_PREFIX: &str = "sha256:";

/// One declared axis of variation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TemplateParam {
    /// What a caller names when binding.
    pub name: String,
    /// The component in the base definition this parameter replaces.
    ///
    /// Identified by `component_id`, not by slot index. An index would be
    /// brittle in exactly the way that matters: reordering a tool list -- which
    /// `definition_digest` deliberately treats as a no-op, since order carries
    /// no meaning -- would silently repoint every parameter.
    pub replaces: String,
    /// The kind the replacement must be. Checked against both the base
    /// component and the binding, so a parameter cannot be used to smuggle a
    /// tool in where a model profile belongs.
    pub kind: AgentComponentKind,
    /// When false, leaving this parameter unbound keeps the base component.
    pub required: bool,
    /// Human-facing description of the axis, bounded.
    pub summary: String,
}

/// Where an instantiated agent came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TemplateInstanceRef {
    pub template_id: String,
    pub entry_revision: u64,
    pub definition_digest: String,
    /// Parameter name -> the component it was bound to. Ordered, so an
    /// instance's digest does not depend on map iteration order.
    pub bindings: BTreeMap<String, ComponentDependency>,
    /// What the template left to the installation, as it was put in.
    #[serde(default, skip_serializing_if = "ResolvedDefaults::is_empty")]
    pub resolved: ResolvedDefaults,
}

impl TemplateInstanceRef {
    pub fn validate(&self) -> Result<(), String> {
        validate_text("template_id", &self.template_id)?;
        if self.entry_revision == 0 {
            return Err("agent template instance revision must be a retained revision".into());
        }
        validate_digest("definition_digest", &self.definition_digest)?;
        if self.bindings.len() > MAX_PARAMS {
            return Err("agent template instance has too many bindings".to_string());
        }
        for (name, binding) in &self.bindings {
            validate_text("binding name", name)?;
            validate_text("binding component_id", &binding.component_id)?;
            validate_digest("binding definition_digest", &binding.definition_digest)?;
        }
        Ok(())
    }
}

/// The most characters a template's title or goal has.
pub const MAX_TEMPLATE_PROSE_CHARS: usize = 1024;

/// Caller-supplied inputs for one template revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentTemplateDraft {
    pub template_id: String,
    pub version: String,
    /// The default agent. It can run once the installation's defaults are known.
    pub base: TemplateBase,
    pub params: Vec<TemplateParam>,
    pub tenant_id: String,
    pub actor_scope: String,
    pub purpose_id: String,
    pub policy_digest: String,
    /// Who made the template, and so who may change it.
    #[serde(default)]
    pub origin: TemplateOrigin,
    /// Why no agent can be made of it; absent when one can.
    #[serde(default)]
    pub blocked: Option<TemplateBlock>,
    /// Its name as a person reads it.
    #[serde(default)]
    pub title: Option<String>,
    /// Its job in a sentence, as plain text.
    #[serde(default)]
    pub goal: Option<String>,
    /// The tools its prompt names and the pack does not hold, in order. The template pins the
    /// others.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_tools: Vec<String>,
    /// The skills its prompt names and the pack does not hold, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_skills: Vec<String>,
    /// The words of its prompt's `agent` block the engine does not know, in order. A template
    /// with one is blocked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown_words: Vec<String>,
}

/// One durable, published template revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentTemplateEntry {
    pub schema_version: u16,
    pub template_id: String,
    pub version: String,
    pub base: TemplateBase,
    pub params: Vec<TemplateParam>,
    pub tenant_id: String,
    pub actor_scope: String,
    pub purpose_id: String,
    pub policy_digest: String,
    /// Who made the template, and so who may change it.
    #[serde(default)]
    pub origin: TemplateOrigin,
    /// Why no agent can be made of it; absent when one can.
    #[serde(default)]
    pub blocked: Option<TemplateBlock>,
    /// Its name as a person reads it.
    #[serde(default)]
    pub title: Option<String>,
    /// Its job in a sentence, as plain text.
    #[serde(default)]
    pub goal: Option<String>,
    /// The tools its prompt names and the pack does not hold, in order. The template pins the
    /// others.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_tools: Vec<String>,
    /// The skills its prompt names and the pack does not hold, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_skills: Vec<String>,
    /// The words of its prompt's `agent` block the engine does not know, in order. A template
    /// with one is blocked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown_words: Vec<String>,
    /// Why an import withdrew it although its pack holds the prompt; absent otherwise. No part
    /// of the definition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withdrawn_because: Option<String>,
    pub entry_revision: u64,
    pub lifecycle: AgentLibraryLifecycle,
    pub definition_digest: String,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

impl AgentTemplateEntry {
    pub fn publish(
        draft: AgentTemplateDraft,
        entry_revision: u64,
        published_at_ms: u64,
    ) -> Result<Self, String> {
        Self::create(
            draft,
            entry_revision,
            AgentLibraryLifecycle::Published,
            published_at_ms,
            published_at_ms,
        )
    }

    pub fn create(
        draft: AgentTemplateDraft,
        entry_revision: u64,
        lifecycle: AgentLibraryLifecycle,
        created_at_ms: u64,
        updated_at_ms: u64,
    ) -> Result<Self, String> {
        draft.validate()?;
        if entry_revision == 0 {
            return Err("agent template entry revision must start at one".to_string());
        }
        if updated_at_ms < created_at_ms {
            return Err("agent template entry update time precedes creation time".to_string());
        }
        let definition_digest = definition_digest(&draft);
        let entry = Self {
            schema_version: AGENT_TEMPLATE_SCHEMA_VERSION,
            template_id: draft.template_id,
            version: draft.version,
            base: draft.base,
            params: draft.params,
            tenant_id: draft.tenant_id,
            actor_scope: draft.actor_scope,
            purpose_id: draft.purpose_id,
            policy_digest: draft.policy_digest,
            origin: draft.origin,
            blocked: draft.blocked,
            title: draft.title,
            goal: draft.goal,
            missing_tools: draft.missing_tools,
            missing_skills: draft.missing_skills,
            unknown_words: draft.unknown_words,
            withdrawn_because: None,
            entry_revision,
            lifecycle,
            definition_digest,
            created_at_ms,
            updated_at_ms,
        };
        entry.validate()?;
        Ok(entry)
    }

    pub fn retire(&self, entry_revision: u64, retired_at_ms: u64) -> Result<Self, String> {
        self.validate()?;
        if self.lifecycle == AgentLibraryLifecycle::Retired {
            return Err("agent template entry is already retired".to_string());
        }
        self.moved(AgentLibraryEvent::Retire, entry_revision, retired_at_ms)
    }

    /// The template of a pack that no longer holds its prompt. A later import that brings the
    /// prompt again publishes the next revision.
    pub fn withdraw(&self, entry_revision: u64, withdrawn_at_ms: u64) -> Result<Self, String> {
        self.validate()?;
        self.moved(AgentLibraryEvent::Withdraw, entry_revision, withdrawn_at_ms)
    }

    /// The template of a prompt no template can be derived of any more. It must not stay
    /// startable with what an earlier pack said.
    pub fn withdraw_for(
        &self,
        reason: &str,
        entry_revision: u64,
        withdrawn_at_ms: u64,
    ) -> Result<Self, String> {
        let withdrawn = Self {
            withdrawn_because: Some(one_line(reason, MAX_TEMPLATE_PROSE_CHARS)),
            ..self.withdraw(entry_revision, withdrawn_at_ms)?
        };
        withdrawn.validate()?;
        Ok(withdrawn)
    }

    /// The same definition at a newer revision, in the state `event` leads to.
    fn moved(
        &self,
        event: AgentLibraryEvent,
        entry_revision: u64,
        at: u64,
    ) -> Result<Self, String> {
        if entry_revision <= self.entry_revision {
            return Err("agent template tombstone revision must advance".to_string());
        }
        let lifecycle = self
            .lifecycle
            .apply(event, &self.lifecycle_facts())
            .map_err(|refused| lifecycle_refusal_text(&refused))?;
        let moved = Self {
            withdrawn_because: None,
            entry_revision,
            lifecycle,
            updated_at_ms: at,
            ..self.clone()
        };
        moved.validate()?;
        Ok(moved)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != AGENT_TEMPLATE_SCHEMA_VERSION {
            return Err("agent template entry schema version is unsupported".to_string());
        }
        if !self.lifecycle_facts().pack_member {
            crate::agent_library::refuse_withdrawn("agent template", self.lifecycle)?;
        }
        self.as_draft().validate()?;
        if let Some(reason) = &self.withdrawn_because {
            validate_prose("withdrawn_because", reason)?;
            if self.lifecycle != AgentLibraryLifecycle::Withdrawn {
                return Err("only a withdrawn agent template says why it was".to_string());
            }
        }
        if self.entry_revision == 0 {
            return Err("agent template entry revision must start at one".to_string());
        }
        if !is_digest(&self.definition_digest) {
            return Err("agent template definition_digest is not a sha256 digest".to_string());
        }
        if self.definition_digest != definition_digest(&self.as_draft()) {
            return Err("agent template definition_digest does not match its definition".into());
        }
        Ok(())
    }

    pub fn as_draft(&self) -> AgentTemplateDraft {
        AgentTemplateDraft {
            template_id: self.template_id.clone(),
            version: self.version.clone(),
            base: self.base.clone(),
            params: self.params.clone(),
            tenant_id: self.tenant_id.clone(),
            actor_scope: self.actor_scope.clone(),
            purpose_id: self.purpose_id.clone(),
            policy_digest: self.policy_digest.clone(),
            origin: self.origin.clone(),
            blocked: self.blocked,
            title: self.title.clone(),
            goal: self.goal.clone(),
            missing_tools: self.missing_tools.clone(),
            missing_skills: self.missing_skills.clone(),
            unknown_words: self.unknown_words.clone(),
        }
    }

    /// The facts the lifecycle machine asks for: only the template of a pack can be withdrawn and
    /// come back.
    fn lifecycle_facts(&self) -> LifecycleFacts {
        LifecycleFacts {
            pack_member: matches!(self.origin, TemplateOrigin::PackPrompt { .. }),
        }
    }

    /// Apply `bindings` and return an ordinary agent draft.
    ///
    /// The result is a normal [`AgentLibraryEntryDraft`]: publish it and the
    /// entry is indistinguishable from a hand-authored one apart from its
    /// `instantiated_from` provenance. That is what keeps admission and
    /// delegation free of any template-aware branch.
    ///
    /// `agent_id` is supplied by the caller rather than derived: two instances
    /// of one template are two different agents, and deriving a name from the
    /// bindings would make the id change whenever a binding did.
    pub fn instantiate(
        &self,
        agent_id: &str,
        bindings: &BTreeMap<String, ComponentDependency>,
        defaults: &ResolvedDefaults,
    ) -> Result<AgentLibraryEntryDraft, String> {
        self.validate()?;
        refuse_not_published(self.lifecycle)?;
        self.refuse_blocked()?;
        validate_text("agent_id", agent_id)?;

        let declared: BTreeMap<&str, &TemplateParam> = self
            .params
            .iter()
            .map(|param| (param.name.as_str(), param))
            .collect();
        // An unknown binding is refused rather than ignored: silently dropping
        // it would hand back an agent that is not the one the caller asked for,
        // and the caller would have no way to tell.
        for name in bindings.keys() {
            if !declared.contains_key(name.as_str()) {
                return Err(format!(
                    "{WIDENS_CODE}: agent template '{}' declares no parameter '{name}'",
                    self.template_id
                ));
            }
        }
        for param in &self.params {
            if param.required && !bindings.contains_key(&param.name) {
                return Err(format!(
                    "agent template parameter '{}' is required",
                    param.name
                ));
            }
        }

        let (mut draft, resolved) = self.base.bind(agent_id, defaults)?;
        for param in &self.params {
            let Some(binding) = bindings.get(&param.name) else {
                continue; // optional and unbound: the base component stands
            };
            if binding.kind != param.kind {
                return Err(format!(
                    "{WIDENS_CODE}: agent template parameter '{}' takes a {} component, got {}",
                    param.name,
                    param.kind.as_str(),
                    binding.kind.as_str()
                ));
            }
            if !substitute(&mut draft, &param.replaces, param.kind, binding) {
                return Err(format!(
                    "agent template parameter '{}' replaces '{}', which is not in the base \
                     definition any more",
                    param.name, param.replaces
                ));
            }
        }
        draft.instantiated_from = Some(TemplateInstanceRef {
            template_id: self.template_id.clone(),
            entry_revision: self.entry_revision,
            definition_digest: self.definition_digest.clone(),
            bindings: bindings.clone(),
            resolved,
        });
        // A binding replaces components one for one. The instance keeps the
        // template's budget and its slot counts, so it can never hold more
        // tools, skills or budget than the template granted.
        if draft.runtime.usage_limits != self.base.runtime.usage_limits
            || draft.runtime.retry_policy != self.base.runtime.retry_policy
            || draft.runtime.model_settings != self.base.runtime.model_settings
            || draft.runtime.conduct != self.base.runtime.conduct
            || draft.tools.len() > self.base.tools.len()
            || draft.skills.len() > self.base.skills.len()
            || draft.runtime.toolset_refs.len() > self.base.runtime.toolset_refs.len()
        {
            return Err(format!(
                "{WIDENS_CODE}: the bindings change the template's budget or slot counts"
            ));
        }
        // The substituted draft has to stand on its own -- a binding that
        // duplicates a component already in the same slot, for instance, is
        // caught here rather than at publish.
        draft.validate()?;
        Ok(draft)
    }
}

impl AgentTemplateEntry {
    /// Refuse `agent` when it is not what this template gives with the bindings and the defaults
    /// the agent notes. `named` puts the name of a published model profile into the pins. Who
    /// made the agent and for what is its own, so neither is compared.
    pub fn require_instance(
        &self,
        agent: &AgentLibraryEntryDraft,
        named: impl Fn(&mut TemplateModelPin) -> Result<(), String>,
    ) -> Result<(), String> {
        let Some(noted) = &agent.instantiated_from else {
            return Ok(());
        };
        let mut given = noted.resolved.clone();
        if let Some(pin) = &mut given.model {
            named(pin)?;
        }
        let mut made = self.instantiate(&agent.agent_id, &noted.bindings, &given)?;
        self.name_bound_model(&mut made, named)?;
        made.actor_scope.clone_from(&agent.actor_scope);
        made.purpose_id.clone_from(&agent.purpose_id);
        if made == *agent {
            return Ok(());
        }
        let fields = |draft: &AgentLibraryEntryDraft| match serde_json::to_value(draft) {
            Ok(serde_json::Value::Object(fields)) => fields,
            _ => serde_json::Map::new(),
        };
        let (made, says) = (fields(&made), fields(agent));
        let differ: Vec<&str> = made
            .iter()
            .filter(|(field, value)| says.get(*field) != Some(value))
            .map(|(field, _)| field.as_str())
            .collect();
        Err(format!(
            "{DIFFERS_CODE}: agent '{}' is not what template '{}' gives: {}; an agent of its own \
             names no template",
            agent.agent_id,
            self.template_id,
            differ.join(", ")
        ))
    }

    /// Give the agent the name of the model a binding put in the place of the template's.
    pub fn name_bound_model(
        &self,
        agent: &mut AgentLibraryEntryDraft,
        named: impl Fn(&mut TemplateModelPin) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.base.model_profile() == Some(&agent.model_profile) {
            return Ok(());
        }
        let mut pin = TemplateModelPin {
            model_profile: agent.model_profile.clone(),
            model_identity: agent.model_identity.clone(),
        };
        named(&mut pin)?;
        agent.model_identity = pin.model_identity;
        Ok(())
    }
}

impl AgentTemplateEntry {
    /// Refuse to build on the definition `definition_digest` when this head of a pack's template
    /// says something else, or says itself that it starts nothing. An earlier pack may have been
    /// looser. A template that a request published leaves the choice of a revision to who uses it.
    pub fn refuse_other_than_head(&self, definition_digest: &str) -> Result<(), String> {
        if !self.lifecycle_facts().pack_member {
            return Ok(());
        }
        self.refuse_blocked()?;
        if self.definition_digest == definition_digest {
            return Ok(());
        }
        Err(format!(
            "{}: agent template '{}' belongs to a connector pack, and only its present revision \
             {} starts an agent",
            base::BLOCKED_CODE,
            self.template_id,
            self.entry_revision
        ))
    }

    /// Refuse a template that states why no agent can be made of it.
    pub fn refuse_blocked(&self) -> Result<(), String> {
        let Some(reason) = self.blocked else {
            return Ok(());
        };
        Err(format!(
            "{}: agent template '{}' can not be started: {}",
            base::BLOCKED_CODE,
            self.template_id,
            reason.as_str()
        ))
    }

    /// What makes an agent with `tools` and `conduct` looser than this head of a pack's template
    /// says today; none when it is within it. A tool that the prompt still names and its pack no
    /// longer holds loosens nothing.
    pub fn looser_than_head(
        &self,
        tools: &[ComponentDependency],
        skills: &[ComponentDependency],
        conduct: &AgentConduct,
    ) -> Option<String> {
        if !self.lifecycle_facts().pack_member {
            return None;
        }
        if let Some(reason) = &self.withdrawn_because {
            return Some(format!("its prompt can not be read: {reason}"));
        }
        if !self.unknown_words.is_empty() {
            let words = self.unknown_words.join(", ");
            return Some(format!(
                "its prompt has words the engine does not know: {words}"
            ));
        }
        if let Some(limit) = conduct.looser_than(&self.base.runtime.conduct) {
            return Some(limit);
        }
        let more = [
            ("tool", tools, &self.base.tools, &self.missing_tools),
            ("skill", skills, &self.base.skills, &self.missing_skills),
        ];
        more.into_iter().find_map(|(kind, own, named, missing)| {
            let id = one_more(kind, own, named, missing)?;
            Some(format!("its prompt gives the {kind} '{id}' no more"))
        })
    }
}

/// The first component of `own` that the prompt does not name. One whose name is in `missing` is
/// named still, although the pack does not hold it now.
fn one_more<'a>(
    kind: &str,
    own: &'a [ComponentDependency],
    named: &[ComponentDependency],
    missing: &[String],
) -> Option<&'a str> {
    let named: BTreeSet<&str> = named.iter().map(|pin| pin.component_id.as_str()).collect();
    let between = format!("/{kind}/");
    let gone = |id: &str| {
        let name = id.split_once(&between).map(|(_, name)| name);
        name.is_some_and(|name| missing.iter().any(|missing| missing == name))
    };
    own.iter()
        .map(|pin| pin.component_id.as_str())
        .find(|id| !named.contains(id) && !gone(id))
}

/// Refuse a template that is not published now.
pub fn refuse_not_published(lifecycle: AgentLibraryLifecycle) -> Result<(), String> {
    match lifecycle {
        AgentLibraryLifecycle::Published => Ok(()),
        AgentLibraryLifecycle::Retired => {
            Err("a retired agent template cannot be instantiated".to_string())
        }
        AgentLibraryLifecycle::Withdrawn => Err(
            "a withdrawn agent template cannot be instantiated: its pack holds the prompt no more"
                .to_string(),
        ),
    }
}

/// Replace the one dependency with `component_id == replaces` and the given
/// kind. Returns whether exactly one was found and replaced.
fn substitute(
    draft: &mut AgentLibraryEntryDraft,
    replaces: &str,
    kind: AgentComponentKind,
    binding: &ComponentDependency,
) -> bool {
    let mut replaced = false;
    let mut swap = |slot: &mut ComponentDependency| {
        if slot.component_id == replaces && slot.kind == kind {
            *slot = binding.clone();
            replaced = true;
        }
    };
    swap(&mut draft.system_prompt);
    swap(&mut draft.model_profile);
    for slot in draft
        .tools
        .iter_mut()
        .chain(draft.skills.iter_mut())
        .chain(draft.ontologies.iter_mut())
        .chain(draft.runtime.toolset_refs.iter_mut())
        .chain(draft.runtime.output_validator_refs.iter_mut())
    {
        swap(slot);
    }
    for slot in draft
        .runtime
        .deps_contract
        .iter_mut()
        .chain(draft.runtime.output_contract.iter_mut())
    {
        swap(slot);
    }
    replaced
}

impl AgentTemplateDraft {
    pub fn validate(&self) -> Result<(), String> {
        validate_definition_texts!(self, template_id, validate_text)?;
        validate_digest("policy_digest", &self.policy_digest)?;
        // The base must be a real agent. A template whose default does not
        // validate is a template that can produce nothing.
        self.base.validate(self.blocked.is_none())?;
        if self.base.tenant_id != self.tenant_id {
            return Err("agent template base belongs to a different tenant".to_string());
        }
        if let TemplateOrigin::PackPrompt { connector, prompt } = &self.origin {
            validate_text("connector", connector)?;
            validate_text("prompt", prompt)?;
        }
        for (field, text) in [("title", &self.title), ("goal", &self.goal)] {
            if let Some(text) = text {
                validate_prose(field, text)?;
            }
        }
        for (field, names) in [
            ("missing_tools", &self.missing_tools),
            ("missing_skills", &self.missing_skills),
            ("unknown_words", &self.unknown_words),
        ] {
            for name in names {
                validate_text(field, name)?;
            }
            if !names.is_sorted_by(|before, after| before < after) {
                return Err(format!(
                    "agent template {field} does not name each once, in order"
                ));
            }
        }
        if (self.blocked == Some(TemplateBlock::UnknownWord)) == self.unknown_words.is_empty() {
            return Err("agent template names unknown words exactly when they block it".into());
        }
        if self.params.len() > MAX_PARAMS {
            return Err("agent template declares too many parameters".to_string());
        }
        let mut names = BTreeSet::new();
        let mut replaced = BTreeSet::new();
        for param in &self.params {
            validate_text("param name", &param.name)?;
            validate_text("param replaces", &param.replaces)?;
            validate_text("param summary", &param.summary)?;
            if !names.insert(&param.name) {
                return Err(format!("agent template declares '{}' twice", param.name));
            }
            // Two parameters replacing the same component would make the result
            // depend on application order, which nothing defines.
            if !replaced.insert((&param.replaces, param.kind)) {
                return Err(format!(
                    "agent template has two parameters replacing '{}'",
                    param.replaces
                ));
            }
            // The base must actually contain what the parameter claims to
            // replace, or the parameter is dead and a caller binding it would
            // get an agent that ignored them.
            let occurrences = count_occurrences(&self.base, &param.replaces, param.kind);
            if occurrences == 0 {
                return Err(format!(
                    "agent template parameter '{}' replaces '{}' ({}), which the base \
                     definition does not contain",
                    param.name,
                    param.replaces,
                    param.kind.as_str()
                ));
            }
            if occurrences > 1 {
                return Err(format!(
                    "agent template parameter '{}' replaces '{}', which appears {occurrences} \
                     times in the base definition -- the substitution would be ambiguous",
                    param.name, param.replaces
                ));
            }
        }
        Ok(())
    }
}

fn count_occurrences(base: &TemplateBase, component_id: &str, kind: AgentComponentKind) -> usize {
    base.dependencies()
        .iter()
        .filter(|dependency| dependency.component_id == component_id && dependency.kind == kind)
        .count()
}

/// The content digest of one template DEFINITION, independent of its revision.
///
/// Public because the durable store needs it before an entry exists: the
/// replay identity of a publish attempt is minted from the definition the
/// caller asked for, so a byte-identical retry resolves to the same operation.
/// Mirrors [`crate::agent_library::draft_definition_digest`].
pub fn draft_definition_digest(draft: &AgentTemplateDraft) -> String {
    definition_digest(draft)
}

fn definition_digest(draft: &AgentTemplateDraft) -> String {
    let mut hasher = Sha256::new();
    hasher.update(AGENT_TEMPLATE_DIGEST_DOMAIN);
    put_text(&mut hasher, &draft.template_id);
    put_text(&mut hasher, &draft.version);
    // The base's own digest, so a template's identity moves whenever its
    // default agent does.
    hasher.update(draft.base.digest());
    let mut params = draft.params.clone();
    params.sort();
    hasher.update((params.len() as u64).to_be_bytes());
    for param in &params {
        put_text(&mut hasher, &param.name);
        put_text(&mut hasher, &param.replaces);
        put_text(&mut hasher, param.kind.as_str());
        hasher.update([u8::from(param.required)]);
        put_text(&mut hasher, &param.summary);
    }
    put_text(&mut hasher, &draft.tenant_id);
    put_text(&mut hasher, &draft.actor_scope);
    put_text(&mut hasher, &draft.purpose_id);
    put_text(&mut hasher, &draft.policy_digest);
    draft.origin.put(&mut hasher);
    let blocked = draft.blocked.map(TemplateBlock::as_str);
    crate::agent_library::put_opt_text(&mut hasher, blocked);
    crate::agent_library::put_opt_text(&mut hasher, draft.title.as_deref());
    crate::agent_library::put_opt_text(&mut hasher, draft.goal.as_deref());
    for (field, names) in [
        ("missing_tools", &draft.missing_tools),
        ("missing_skills", &draft.missing_skills),
        ("unknown_words", &draft.unknown_words),
    ] {
        if !names.is_empty() {
            put_text(&mut hasher, field);
            hasher.update((names.len() as u64).to_be_bytes());
            names.iter().for_each(|name| put_text(&mut hasher, name));
        }
    }
    format!("{DIGEST_PREFIX}{}", hex::encode(hasher.finalize()))
}

fn put_text(hasher: &mut Sha256, value: &str) {
    hasher.update((value.len() as u64).to_be_bytes());
    hasher.update(value.as_bytes());
}

fn is_digest(value: &str) -> bool {
    let Some(encoded) = value.strip_prefix(DIGEST_PREFIX) else {
        return false;
    };
    encoded.len() == 64
        && encoded
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn validate_prose(field: &str, text: &str) -> Result<(), String> {
    validate_text(field, text)?;
    if text.chars().count() > MAX_TEMPLATE_PROSE_CHARS {
        return Err(format!("agent template {field} is too long"));
    }
    Ok(())
}

/// `written` on one line, without control characters and of at most `chars` characters.
pub fn one_line(written: &str, chars: usize) -> String {
    let words = written.split(|c: char| c.is_whitespace() || c.is_control());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    let text: String = words.join(" ").chars().take(chars).collect();
    text.trim_end().to_string()
}

fn validate_digest(field: &str, value: &str) -> Result<(), String> {
    if !is_digest(value) {
        return Err(format!("agent template {field} is not a sha256 digest"));
    }
    Ok(())
}

fn validate_text(field: &str, value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > MAX_TEXT_BYTES
        || value.trim() != value
        || value.chars().any(char::is_control)
    {
        return Err(format!("agent template {field} is invalid"));
    }
    Ok(())
}

/// Which durable mutation a template operation performs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AgentTemplateMutationKind {
    Publish,
    Retire,
    /// An import of a pack that no longer holds the prompt.
    Withdraw,
    /// An import of a pack that holds the prompt again.
    Republish,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentTemplatePublishRequest {
    /// Shared with the other three layers: templates are published into the
    /// same owner as the components, agents and graphs they are built from, so
    /// they share its mutation context rather than growing a parallel copy of
    /// it.
    pub context: crate::agent_library::AgentLibraryMutationContext,
    pub template: AgentTemplateDraft,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentTemplateRetireRequest {
    pub context: crate::agent_library::AgentLibraryMutationContext,
    pub template_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentTemplateStatusRequest {
    pub context: crate::agent_library::AgentLibraryMutationContext,
    pub template_id: String,
    pub kind: AgentTemplateMutationKind,
}

/// Bind a template's parameters and get back an ordinary agent draft.
///
/// A READ: it resolves durable state and computes, but commits nothing. The
/// caller publishes the returned draft through `AgentLibrary::Publish` exactly
/// as it would a hand-authored one -- which is the whole point of the design,
/// and the reason there is no template-aware branch in admission or delegation.
///
/// `entry_revision` pins which template revision to bind. `None` means the
/// head. Pinning matters because [`TemplateInstanceRef`] records a revision:
/// reproducing an existing instance means binding the revision it named, not
/// whatever the head has since become.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentTemplateInstantiateRequest {
    pub tenant_id: String,
    pub template_id: String,
    /// The revision to bind, or the head when absent.
    #[serde(default)]
    pub entry_revision: Option<u64>,
    /// The instance's own agent id. Supplied, not derived -- see
    /// [`AgentTemplateEntry::instantiate`].
    pub agent_id: String,
    #[serde(default)]
    pub bindings: BTreeMap<String, ComponentDependency>,
    /// What the installation uses for what the template leaves open. A template that pins its
    /// model and its policy takes nothing of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defaults: Option<TemplateDefaults>,
}

impl AgentTemplateInstantiateRequest {
    pub fn validate(&self) -> Result<(), String> {
        validate_text("tenant_id", &self.tenant_id)?;
        validate_text("template_id", &self.template_id)?;
        validate_text("agent_id", &self.agent_id)?;
        if self.entry_revision == Some(0) {
            return Err("agent template instantiate revision must be a retained revision".into());
        }
        // Bounded before any store work: an unbounded binding map would let a
        // caller set the cost of the resolve.
        if self.bindings.len() > MAX_PARAMS {
            return Err("agent template instantiate names too many bindings".to_string());
        }
        for (name, binding) in &self.bindings {
            validate_text("binding name", name)?;
            validate_text("binding component_id", &binding.component_id)?;
            validate_digest("binding definition_digest", &binding.definition_digest)?;
        }
        Ok(())
    }
}

/// Typed template wire operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AgentTemplateOp {
    /// Boxed for the same reason as the other three layers: a publish request
    /// carries a whole draft -- and this one embeds an entire
    /// [`AgentLibraryEntryDraft`] as its base, so it is the largest of the
    /// four -- and would otherwise set the size of every `Method`. `Box` is
    /// transparent to serde, so the wire form is unchanged.
    Publish {
        request: Box<AgentTemplatePublishRequest>,
    },
    Retire {
        request: AgentTemplateRetireRequest,
    },
    Current {
        tenant_id: String,
        template_id: String,
    },
    History {
        tenant_id: String,
        template_id: String,
    },
    Status {
        request: AgentTemplateStatusRequest,
    },
    /// Bind parameters and return an ordinary agent draft -- the query this
    /// layer exists for. A read: nothing is committed until the caller
    /// publishes the draft through the agent library.
    ///
    /// NOT boxed, unlike `Publish`: this request carries only ids and a
    /// bounded binding map, so it is smaller than `Status`'s mutation context
    /// and boxing it would buy an allocation on a read path for nothing.
    Instantiate {
        request: AgentTemplateInstantiateRequest,
    },
    /// The tenant's current templates, one page at a time. A read.
    List {
        request: AgentTemplateListRequest,
    },
}

impl AgentTemplateOp {
    /// Whether this operation commits a durable revision.
    ///
    /// The access layer and the capability policy both need this split, and
    /// deriving it here means they cannot disagree about it. `Instantiate`
    /// belongs on the read side deliberately: it produces a draft, and the
    /// separate `AgentLibrary::Publish` that stores the result is what carries
    /// the write privilege.
    pub fn is_mutation(&self) -> bool {
        matches!(self, Self::Publish { .. } | Self::Retire { .. })
    }

    pub fn tenant_id(&self) -> &str {
        match self {
            Self::Publish { request } => &request.context.tenant_id,
            Self::Retire { request } => &request.context.tenant_id,
            Self::Status { request } => &request.context.tenant_id,
            Self::Instantiate { request } => &request.tenant_id,
            Self::List { request } => &request.tenant_id,
            Self::Current { tenant_id, .. } | Self::History { tenant_id, .. } => tenant_id,
        }
    }

    pub fn template_id(&self) -> &str {
        match self {
            Self::Publish { request } => &request.template.template_id,
            Self::Retire { request } => &request.template_id,
            Self::Status { request } => &request.template_id,
            Self::Instantiate { request } => &request.template_id,
            // A listing names no single template.
            Self::List { .. } => "",
            Self::Current { template_id, .. } | Self::History { template_id, .. } => template_id,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Publish { request } => {
                request.context.validate()?;
                refuse_pack_form(&request.template.template_id, &request.template.origin)?;
                request.template.validate()?;
                if request.context.tenant_id != request.template.tenant_id {
                    return Err(
                        "agent template publish context tenant does not match the template's"
                            .to_string(),
                    );
                }
                Ok(())
            }
            Self::Retire { request } => {
                request.context.validate()?;
                validate_text("template_id", &request.template_id)
            }
            Self::Status { request } => {
                request.context.validate()?;
                validate_text("template_id", &request.template_id)
            }
            Self::Instantiate { request } => request.validate(),
            Self::List { request } => request.validate(),
            Self::Current {
                tenant_id,
                template_id,
            }
            | Self::History {
                tenant_id,
                template_id,
            } => {
                validate_text("tenant_id", tenant_id)?;
                validate_text("template_id", template_id)
            }
        }
    }
}

/// What a committed template mutation returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentTemplateCommittedResult {
    pub schema_version: u16,
    pub template: AgentTemplateEntry,
    pub batch_id: String,
    pub committed_version: u64,
}

/// The outbox event one committed template revision emits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentTemplateOutboxEvent {
    pub schema_version: u16,
    pub kind: AgentTemplateMutationKind,
    pub template: AgentTemplateEntry,
    pub performing_actor: String,
    pub action_actor_scope: String,
}

impl AgentTemplateOutboxEvent {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != AGENT_TEMPLATE_SCHEMA_VERSION {
            return Err("agent template outbox schema version is unsupported".to_string());
        }
        self.template.validate()?;
        let expected: &[AgentTemplateMutationKind] = match self.template.lifecycle {
            AgentLibraryLifecycle::Published => &[
                AgentTemplateMutationKind::Publish,
                AgentTemplateMutationKind::Republish,
            ],
            AgentLibraryLifecycle::Retired => &[AgentTemplateMutationKind::Retire],
            AgentLibraryLifecycle::Withdrawn => &[AgentTemplateMutationKind::Withdraw],
        };
        if !expected.contains(&self.kind) {
            return Err(
                "agent template outbox kind does not match the entry's lifecycle".to_string(),
            );
        }
        validate_text("performing_actor", &self.performing_actor)?;
        validate_text("action_actor_scope", &self.action_actor_scope)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_library::{AgentLibraryEntry, AgentRuntimeContract};

    fn digest(seed: char) -> String {
        format!("sha256:{}", seed.to_string().repeat(64))
    }

    fn dep(component_id: &str, kind: AgentComponentKind, seed: char) -> ComponentDependency {
        ComponentDependency {
            component_id: component_id.into(),
            kind,
            definition_digest: digest(seed),
        }
    }

    fn base() -> AgentLibraryEntryDraft {
        AgentLibraryEntryDraft {
            agent_id: "agent:researcher".into(),
            package_id: "package:research".into(),
            version: "1.0.0".into(),
            role: "researcher".into(),
            role_digest: digest('1'),
            system_prompt: dep("prompt:research", AgentComponentKind::SystemPrompt, '2'),
            tools: vec![
                dep("tool:web-search", AgentComponentKind::Tool, '3'),
                dep("tool:summarize", AgentComponentKind::Tool, '4'),
            ],
            skills: vec![dep("skill:research", AgentComponentKind::Skill, '5')],
            model_profile: dep("model:opus", AgentComponentKind::ModelProfile, '6'),
            model_identity: "claude-opus-5".into(),
            ontologies: vec![dep("ontology:core", AgentComponentKind::Ontology, '7')],
            tenant_id: "tenant-a".into(),
            actor_scope: "agent-builder".into(),
            purpose_id: "agent-construction".into(),
            policy_digest: digest('8'),
            source_revision: "rev-1".into(),
            source_revision_digest: digest('9'),
            runtime: AgentRuntimeContract::default(),
            instantiated_from: None,
        }
    }

    fn param(
        name: &str,
        replaces: &str,
        kind: AgentComponentKind,
        required: bool,
    ) -> TemplateParam {
        TemplateParam {
            name: name.into(),
            replaces: replaces.into(),
            kind,
            required,
            summary: format!("the {name} axis"),
        }
    }

    fn draft() -> AgentTemplateDraft {
        AgentTemplateDraft {
            template_id: "template:researcher".into(),
            version: "1.0.0".into(),
            base: TemplateBase::of(base()).expect("no instance"),
            params: vec![
                param(
                    "model",
                    "model:opus",
                    AgentComponentKind::ModelProfile,
                    false,
                ),
                param("search", "tool:web-search", AgentComponentKind::Tool, false),
            ],
            tenant_id: "tenant-a".into(),
            actor_scope: "agent-builder".into(),
            purpose_id: "agent-construction".into(),
            policy_digest: digest('8'),
            origin: TemplateOrigin::Request,
            blocked: None,
            title: None,
            goal: None,
            missing_tools: Vec::new(),
            missing_skills: Vec::new(),
            unknown_words: Vec::new(),
        }
    }

    fn template() -> AgentTemplateEntry {
        AgentTemplateEntry::publish(draft(), 1, 1_000).expect("publishes")
    }

    #[test]
    fn a_template_publishes_and_round_trips() {
        let entry = template();
        entry.validate().expect("valid");
        assert_eq!(entry.as_draft(), draft());
    }

    #[test]
    fn an_unbound_template_instantiates_to_its_base_defaults() {
        // The property that makes the base-plus-substitutions design work: a
        // template always has a working default, so instantiating with nothing
        // bound is meaningful rather than an error.
        let instance = template()
            .instantiate(
                "agent:researcher-default",
                &BTreeMap::new(),
                &ResolvedDefaults::default(),
            )
            .expect("instantiates");
        assert_eq!(instance.model_profile.component_id, "model:opus");
        assert_eq!(instance.tools[0].component_id, "tool:web-search");
        assert_eq!(instance.agent_id, "agent:researcher-default");
    }

    #[test]
    fn an_instance_is_an_ordinary_agent_and_publishes_like_one() {
        // THE property that keeps admission and delegation free of any
        // template-aware branch.
        let bindings = BTreeMap::from([(
            "model".to_string(),
            dep("model:haiku", AgentComponentKind::ModelProfile, 'a'),
        )]);
        let instance = template()
            .instantiate(
                "agent:researcher-cheap",
                &bindings,
                &ResolvedDefaults::default(),
            )
            .expect("instantiates");
        let entry = AgentLibraryEntry::publish(instance, 1, 2_000)
            .expect("an instance publishes exactly like a hand-authored agent");
        entry.validate().expect("valid");
        assert_eq!(entry.model_profile.component_id, "model:haiku");
        // And its provenance is recorded, so the template is traversable.
        let provenance = entry
            .instantiated_from
            .as_ref()
            .expect("an instance records its template");
        assert_eq!(provenance.template_id, "template:researcher");
        assert_eq!(provenance.entry_revision, 1);
        assert!(provenance.bindings.contains_key("model"));
    }

    #[test]
    fn the_bound_values_are_what_the_instance_digest_covers() {
        // Two instances differing only in a binding must be different agents.
        let cheap = template()
            .instantiate(
                "agent:x",
                &BTreeMap::from([(
                    "model".to_string(),
                    dep("model:haiku", AgentComponentKind::ModelProfile, 'a'),
                )]),
                &ResolvedDefaults::default(),
            )
            .unwrap();
        let big = template()
            .instantiate(
                "agent:x",
                &BTreeMap::from([(
                    "model".to_string(),
                    dep("model:opus", AgentComponentKind::ModelProfile, 'b'),
                )]),
                &ResolvedDefaults::default(),
            )
            .unwrap();
        assert_ne!(
            AgentLibraryEntry::publish(cheap, 1, 1)
                .unwrap()
                .definition_digest,
            AgentLibraryEntry::publish(big, 1, 1)
                .unwrap()
                .definition_digest
        );
    }

    #[test]
    fn an_unknown_binding_is_refused_rather_than_ignored() {
        // Silently dropping it would hand back an agent that is not the one the
        // caller asked for, with no way for them to tell.
        let error = template()
            .instantiate(
                "agent:x",
                &BTreeMap::from([(
                    "nonexistent".to_string(),
                    dep("model:haiku", AgentComponentKind::ModelProfile, 'a'),
                )]),
                &ResolvedDefaults::default(),
            )
            .expect_err("must be refused");
        assert!(
            error.contains("declares no parameter 'nonexistent'"),
            "got: {error}"
        );
    }

    // spec: MEDULLA-ORCH-VOCAB-R819, MEDULLA-ORCH-VOCAB-R819.2
    #[test]
    fn a_widening_binding_refuses_with_its_declared_code() {
        let unknown = template()
            .instantiate(
                "agent:x",
                &BTreeMap::from([(
                    "nonexistent".to_string(),
                    dep("model:haiku", AgentComponentKind::ModelProfile, 'a'),
                )]),
                &ResolvedDefaults::default(),
            )
            .expect_err("an undeclared parameter widens the template");
        assert!(
            unknown.starts_with("BINDING_WIDENS_TEMPLATE: "),
            "got: {unknown}"
        );
        let wrong_kind = template()
            .instantiate(
                "agent:x",
                &BTreeMap::from([(
                    "model".to_string(),
                    dep("tool:other", AgentComponentKind::Tool, 'a'),
                )]),
                &ResolvedDefaults::default(),
            )
            .expect_err("a component of another kind widens the template");
        assert!(wrong_kind.starts_with("BINDING_WIDENS_TEMPLATE: "));
        assert!(REFUSALS.contains(&BINDING_WIDENS_TEMPLATE));
    }

    // spec: MEDULLA-ORCH-VOCAB-R819.1
    #[test]
    fn a_template_list_cursor_resumes_only_for_its_tenant() {
        let cursor = encode_template_list_cursor("tenant-a", "template-7");
        assert_eq!(
            decode_template_list_cursor("tenant-a", &cursor).unwrap(),
            "template-7"
        );
        assert!(decode_template_list_cursor("tenant-b", &cursor).is_err());
        let list = |limit, cursor: Option<&str>| AgentTemplateListRequest {
            tenant_id: "tenant-a".into(),
            limit,
            cursor: cursor.map(str::to_string),
        };
        assert!(list(None, None).validate().is_ok());
        assert!(list(Some(0), None).validate().is_err());
        assert!(list(Some(MAX_TEMPLATE_LIST_LIMIT + 1), None)
            .validate()
            .is_err());
        assert!(list(None, Some("")).validate().is_err());
        assert_eq!(list(Some(5), None).page_limit(), 5);
    }

    #[test]
    fn a_required_parameter_must_be_bound() {
        let mut source = draft();
        source.params[0].required = true;
        let entry = AgentTemplateEntry::publish(source, 1, 1_000).unwrap();
        let error = entry
            .instantiate("agent:x", &BTreeMap::new(), &ResolvedDefaults::default())
            .expect_err("must be refused");
        assert!(error.contains("is required"), "got: {error}");
    }

    #[test]
    fn a_binding_of_the_wrong_kind_is_refused() {
        let error = template()
            .instantiate(
                "agent:x",
                &BTreeMap::from([(
                    "model".to_string(),
                    dep("tool:other", AgentComponentKind::Tool, 'a'),
                )]),
                &ResolvedDefaults::default(),
            )
            .expect_err("must be refused");
        assert!(
            error.contains("takes a model_profile component"),
            "got: {error}"
        );
    }

    #[test]
    fn a_parameter_must_replace_something_the_base_actually_contains() {
        // Otherwise the parameter is dead and a caller binding it would get an
        // agent that quietly ignored them.
        let mut source = draft();
        source.params.push(param(
            "ghost",
            "tool:not-in-the-base",
            AgentComponentKind::Tool,
            false,
        ));
        let error = AgentTemplateEntry::publish(source, 1, 1_000).expect_err("must be refused");
        assert!(error.contains("does not contain"), "got: {error}");
    }

    #[test]
    fn an_ambiguous_substitution_is_refused_at_publish() {
        // The same component in two slots means "replace it" has no single
        // answer, and it is caught when the template is PUBLISHED rather than
        // when someone instantiates it.
        //
        // Reaching this case takes care, and that is itself worth recording:
        // per-slot kind checking makes most of it unrepresentable, because two
        // slots that accept different kinds cannot hold the same
        // `(component_id, kind)` pair, and two occurrences within one slot are
        // already refused as duplicates. The one same-kind pair that remains is
        // `deps_contract` and `output_contract`, both `Schema` -- and an agent
        // whose input and output share a schema is perfectly ordinary (a
        // refiner). So this is the real case, not a contrived one.
        let shared = dep("schema:document", AgentComponentKind::Schema, 'd');
        let mut source = draft();
        source.base.runtime.deps_contract = Some(shared.clone());
        source.base.runtime.output_contract = Some(shared);
        source.base.runtime.output_mode = Some(crate::agent_library::AgentOutputMode::Tool);
        source.params.push(param(
            "schema",
            "schema:document",
            AgentComponentKind::Schema,
            false,
        ));
        let error = AgentTemplateEntry::publish(source, 1, 1_000).expect_err("must be refused");
        assert!(error.contains("would be ambiguous"), "got: {error}");
    }

    #[test]
    fn two_parameters_cannot_replace_the_same_component() {
        // The result would depend on application order, which nothing defines.
        let mut source = draft();
        source.params.push(param(
            "model_again",
            "model:opus",
            AgentComponentKind::ModelProfile,
            false,
        ));
        let error = AgentTemplateEntry::publish(source, 1, 1_000).expect_err("must be refused");
        assert!(error.contains("two parameters replacing"), "got: {error}");
    }

    #[test]
    fn duplicate_parameter_names_are_refused() {
        let mut source = draft();
        source.params.push(param(
            "model",
            "tool:summarize",
            AgentComponentKind::Tool,
            false,
        ));
        let error = AgentTemplateEntry::publish(source, 1, 1_000).expect_err("must be refused");
        assert!(error.contains("declares 'model' twice"), "got: {error}");
    }

    #[test]
    fn a_template_of_a_template_is_refused() {
        // A base that is itself an instance would make an instance's provenance
        // ambiguous: two templates would both claim it.
        let mut source = base();
        source.instantiated_from = Some(TemplateInstanceRef {
            template_id: "template:other".into(),
            entry_revision: 1,
            definition_digest: digest('c'),
            bindings: BTreeMap::new(),
            resolved: ResolvedDefaults::default(),
        });
        let error = TemplateBase::of(source).expect_err("must be refused");
        assert!(error.contains("templates of"), "got: {error}");
    }

    #[test]
    fn a_binding_that_duplicates_an_existing_tool_is_refused() {
        // Swapping the search tool for one the agent already has would leave a
        // duplicate in the tool list. The substituted draft has to stand on its
        // own, so this is caught at instantiation rather than at publish.
        let error = template()
            .instantiate(
                "agent:x",
                &BTreeMap::from([(
                    "search".to_string(),
                    dep("tool:summarize", AgentComponentKind::Tool, '4'),
                )]),
                &ResolvedDefaults::default(),
            )
            .expect_err("must be refused");
        assert!(error.contains("duplicate"), "got: {error}");
    }

    #[test]
    fn a_retired_template_cannot_be_instantiated() {
        let retired = template().retire(2, 2_000).expect("retires");
        let error = retired
            .instantiate("agent:x", &BTreeMap::new(), &ResolvedDefaults::default())
            .expect_err("must be refused");
        assert!(error.contains("retired"), "got: {error}");
    }

    #[test]
    fn a_templates_digest_moves_when_its_base_agent_does() {
        // A template's identity has to follow its default: otherwise two
        // templates with different defaults could share a digest.
        let baseline = template().definition_digest;
        let mut changed = draft();
        changed.base.role = "another role".into();
        assert_ne!(
            AgentTemplateEntry::publish(changed, 1, 1_000)
                .unwrap()
                .definition_digest,
            baseline
        );
        let mut reworded = draft();
        reworded.params[0].summary = "something else".into();
        assert_ne!(
            AgentTemplateEntry::publish(reworded, 1, 1_000)
                .unwrap()
                .definition_digest,
            baseline
        );
    }

    #[test]
    fn parameter_order_does_not_change_the_template_digest() {
        let mut reordered = draft();
        reordered.params.reverse();
        assert_eq!(
            AgentTemplateEntry::publish(reordered, 1, 1_000)
                .unwrap()
                .definition_digest,
            template().definition_digest
        );
    }
    // ---- wire operations ----

    fn context() -> crate::agent_library::AgentLibraryMutationContext {
        crate::agent_library::AgentLibraryMutationContext {
            request_id: 1,
            principal: format!("principal:sha256:{}", "0".repeat(64)),
            caller_principal: format!("principal:sha256:{}", "a".repeat(64)),
            attempt_nonce: medulla_types_contract::contract::Nonce::from_bytes([7; 32]),
            tenant_id: "tenant-a".into(),
            actor_scope: "agent-builder".into(),
            purpose_id: "agent-template:publish".into(),
            policy_revision: "policy-v1".into(),
            policy_digest: digest('8'),
            policy_decision_id: "agent-template:decision".into(),
            idempotency_key: "key-1".into(),
            expected_revision: Some(0),
            trace_id: None,
            created_at_ms: 10,
        }
    }

    #[test]
    fn publish_and_retire_are_the_only_mutating_operations() {
        // The access layer and the capability policy both delegate to this, so
        // a misclassification here would silently move a write onto the read
        // path in BOTH of them at once.
        assert!(AgentTemplateOp::Publish {
            request: Box::new(AgentTemplatePublishRequest {
                context: context(),
                template: draft(),
            }),
        }
        .is_mutation());
        assert!(AgentTemplateOp::Retire {
            request: AgentTemplateRetireRequest {
                context: context(),
                template_id: "template:researcher".into(),
            },
        }
        .is_mutation());
        for op in [
            AgentTemplateOp::Current {
                tenant_id: "tenant-a".into(),
                template_id: "template:researcher".into(),
            },
            AgentTemplateOp::History {
                tenant_id: "tenant-a".into(),
                template_id: "template:researcher".into(),
            },
            AgentTemplateOp::Status {
                request: AgentTemplateStatusRequest {
                    context: context(),
                    template_id: "template:researcher".into(),
                    kind: AgentTemplateMutationKind::Publish,
                },
            },
            AgentTemplateOp::Instantiate {
                request: AgentTemplateInstantiateRequest {
                    tenant_id: "tenant-a".into(),
                    template_id: "template:researcher".into(),
                    entry_revision: None,
                    agent_id: "agent:cheap".into(),
                    bindings: BTreeMap::new(),
                    defaults: None,
                },
            },
        ] {
            assert!(!op.is_mutation(), "{op:?} must classify as a read");
        }
    }

    #[test]
    fn a_publish_whose_context_names_another_tenant_is_refused() {
        let mut request = AgentTemplatePublishRequest {
            context: context(),
            template: draft(),
        };
        request.context.tenant_id = "tenant-b".into();
        let error = AgentTemplateOp::Publish {
            request: Box::new(request),
        }
        .validate()
        .expect_err("a cross-tenant publish must be refused");
        assert!(error.contains("tenant"), "got: {error}");
    }

    #[test]
    fn an_instantiate_refuses_an_unbounded_binding_map_by_name() {
        let mut bindings = BTreeMap::new();
        for index in 0..=MAX_PARAMS {
            bindings.insert(
                format!("param-{index}"),
                dep("tool:x", AgentComponentKind::Tool, '3'),
            );
        }
        let error = AgentTemplateOp::Instantiate {
            request: AgentTemplateInstantiateRequest {
                tenant_id: "tenant-a".into(),
                template_id: "template:researcher".into(),
                entry_revision: None,
                agent_id: "agent:cheap".into(),
                bindings,
                defaults: None,
            },
        }
        .validate()
        .expect_err("an over-large binding map must be refused");
        assert!(error.contains("too many bindings"), "got: {error}");
    }

    #[test]
    fn an_instantiate_cannot_pin_revision_zero() {
        // Revision zero is "no revision yet", never a retained one. Accepting
        // it would turn a typo into a head read the caller did not ask for.
        let error = AgentTemplateOp::Instantiate {
            request: AgentTemplateInstantiateRequest {
                tenant_id: "tenant-a".into(),
                template_id: "template:researcher".into(),
                entry_revision: Some(0),
                agent_id: "agent:cheap".into(),
                bindings: BTreeMap::new(),
                defaults: None,
            },
        }
        .validate()
        .expect_err("revision zero must be refused");
        assert!(error.contains("retained revision"), "got: {error}");
    }

    #[test]
    fn the_publish_request_is_boxed_so_a_template_op_stays_small() {
        // A template's publish request embeds an entire agent draft as its
        // base, so it is the largest request of the four layers. Unboxed it
        // would set the size of every `Method` in the protocol.
        use std::mem::size_of;
        assert!(
            size_of::<AgentTemplateOp>() <= size_of::<crate::agent_component::AgentComponentOp>(),
            "AgentTemplateOp is {} bytes, larger than the AgentComponentOp it mirrors ({})",
            size_of::<AgentTemplateOp>(),
            size_of::<crate::agent_component::AgentComponentOp>()
        );
    }

    #[test]
    fn an_outbox_event_whose_kind_contradicts_its_lifecycle_is_refused() {
        let event = AgentTemplateOutboxEvent {
            schema_version: AGENT_TEMPLATE_SCHEMA_VERSION,
            kind: AgentTemplateMutationKind::Retire,
            template: template(),
            performing_actor: "principal:a".into(),
            action_actor_scope: "agent-builder".into(),
        };
        let error = event
            .validate()
            .expect_err("a published entry cannot carry a retire event");
        assert!(error.contains("lifecycle"), "got: {error}");
    }

    // ---- digest coverage ----

    #[test]
    fn every_stored_definition_field_moves_the_digest() {
        // A stored-but-UNHASHED field is how an approved template gets
        // silently altered: the digest an approver signed off on still
        // matches after the change. The destructuring is the tripwire -- a
        // field added to `AgentTemplateDraft` stops this test compiling until
        // it is covered below.
        let AgentTemplateDraft {
            template_id: _,
            version: _,
            base: _,
            params: _,
            tenant_id: _,
            actor_scope: _,
            purpose_id: _,
            policy_digest: _,
            origin: _,
            blocked: _,
            title: _,
            goal: _,
            missing_tools: _,
            missing_skills: _,
            unknown_words: _,
        } = draft();

        type Mutator = (&'static str, fn(&mut AgentTemplateDraft));
        let mutators: &[Mutator] = &[
            ("template_id", |d| d.template_id = "template:other".into()),
            ("version", |d| d.version = "2.0.0".into()),
            ("base", |d| d.base.version = "9.9.9".into()),
            ("params.name", |d| {
                d.params[0].name = "model-tier".into();
            }),
            ("params.replaces", |d| {
                d.params[1].replaces = "tool:summarize".into();
            }),
            ("params.kind", |d| {
                // `replaces` has to move with the kind, or the parameter no
                // longer names anything in the base and publish refuses it.
                d.params[1].kind = AgentComponentKind::Skill;
                d.params[1].replaces = "skill:research".into();
            }),
            ("params.required", |d| d.params[0].required = true),
            ("params.summary", |d| {
                d.params[0].summary = "a different axis".into();
            }),
            ("tenant_id", |d| {
                // The base carries the same tenant and validate() enforces it.
                d.tenant_id = "tenant-b".into();
                d.base.tenant_id = "tenant-b".into();
            }),
            ("actor_scope", |d| d.actor_scope = "operator".into()),
            ("purpose_id", |d| d.purpose_id = "agent-rebuild".into()),
            ("policy_digest", |d| d.policy_digest = digest('a')),
            ("origin", |d| {
                d.origin = TemplateOrigin::PackPrompt {
                    connector: "connector-a".into(),
                    prompt: "researcher".into(),
                }
            }),
            ("blocked", |d| {
                d.blocked = Some(TemplateBlock::PromptArguments)
            }),
            ("title", |d| d.title = Some("Researcher".into())),
            ("goal", |d| d.goal = Some("Finds sources.".into())),
            ("missing_tools", |d| d.missing_tools = vec!["gone".into()]),
            ("missing_skills", |d| d.missing_skills = vec!["gone".into()]),
            ("unknown_words", |d| {
                d.unknown_words = vec!["guardrail".into()];
                d.blocked = Some(TemplateBlock::UnknownWord)
            }),
            ("base.model", |d| {
                d.params.remove(0);
                d.base.model = TemplateModel::InstallationDefault;
            }),
            ("base.policy", |d| {
                d.base.policy = TemplatePolicy::InstallationDefault
            }),
        ];

        let baseline = template().definition_digest;
        for (field, mutate) in mutators {
            let mut altered = draft();
            mutate(&mut altered);
            assert_ne!(
                altered,
                draft(),
                "{field}: the mutator changed nothing, so the test proves nothing"
            );
            let moved = AgentTemplateEntry::publish(altered, 1, 1_000)
                .unwrap_or_else(|error| panic!("{field} must still publish: {error}"))
                .definition_digest;
            assert_ne!(
                moved, baseline,
                "{field} is stored but not covered by the definition digest"
            );
        }
    }

    /// The template a pack leaves to the installation: neither a model nor a policy.
    fn open_template() -> AgentTemplateDraft {
        let mut open = draft();
        open.params.clear();
        open.base.model = TemplateModel::InstallationDefault;
        open.base.policy = TemplatePolicy::InstallationDefault;
        open.base.runtime.conduct.guardrails.never = vec!["send mail".into()];
        open.origin = TemplateOrigin::PackPrompt {
            connector: "connector-a".into(),
            prompt: "researcher".into(),
        };
        open
    }

    fn defaults() -> TemplateDefaults {
        TemplateDefaults {
            model: TemplateModelPin {
                model_profile: dep("model:local", AgentComponentKind::ModelProfile, 'b'),
                model_identity: "local".into(),
            },
            policy_digest: digest('c'),
        }
    }

    /// Only the head of a pack's template counts, and each way in which it can say more than an
    /// older one is found.
    // spec: MEDULLA-TYPED-PACKS-R106.14
    #[test]
    fn an_older_looser_revision_of_a_pack_s_template_counts_for_nothing() {
        let made = |change: &dyn Fn(&mut AgentTemplateDraft)| {
            let mut draft = open_template();
            draft.base.tools = vec![dep("mcp:a/tool/list", AgentComponentKind::Tool, '1')];
            draft.base.skills = vec![dep("mcp:a/skill/how", AgentComponentKind::Skill, '2')];
            change(&mut draft);
            AgentTemplateEntry::publish(draft, 1, 1_000).unwrap()
        };
        let old = made(&|_| {});
        let judge = |head: &AgentTemplateEntry| {
            let refused = head.refuse_other_than_head(&old.definition_digest);
            let conduct = &old.base.runtime.conduct;
            let base = &old.base;
            (
                refused,
                head.looser_than_head(&base.tools, &base.skills, conduct),
            )
        };
        assert_eq!(judge(&old), (Ok(()), None));
        type Case<'a> = (
            &'a str,
            &'a dyn Fn(&mut AgentTemplateDraft),
            Option<&'a str>,
        );
        let cases: [Case<'_>; 8] = [
            (
                "a limit more",
                &|d| d.base.runtime.conduct.guardrails.never.push("pay".into()),
                Some("never: pay"),
            ),
            (
                "an approval",
                &|d| {
                    d.base
                        .runtime
                        .conduct
                        .guardrails
                        .approval_required
                        .push("buy".into())
                },
                Some("approval_required: buy"),
            ),
            (
                "the data",
                &|d| d.base.runtime.conduct.data.reads.push("orders".into()),
                Some("data reads is not stated"),
            ),
            (
                "another tool",
                &|d| d.base.tools[0].component_id = "mcp:a/tool/show".into(),
                Some("'mcp:a/tool/list'"),
            ),
            (
                "a tool the pack lost",
                &|d| {
                    d.base.tools[0].component_id = "mcp:a/tool/show".into();
                    d.missing_tools = vec!["list".into()];
                },
                None,
            ),
            (
                "a skill less",
                &|d| d.base.skills[0].component_id = "mcp:a/skill/other".into(),
                Some("gives the skill"),
            ),
            (
                "a skill the pack lost",
                &|d| {
                    d.base.skills.clear();
                    d.missing_skills = vec!["how".into()];
                    // It names no skill the pack still holds, so nothing starts from it.
                    d.blocked = Some(TemplateBlock::NoSkill);
                },
                None,
            ),
            (
                "an unknown word",
                &|d| {
                    d.blocked = Some(TemplateBlock::UnknownWord);
                    d.unknown_words = vec!["'guardrail'".into()];
                },
                Some("'guardrail'"),
            ),
        ];
        for (name, change, looser) in cases {
            let (refused, says) = judge(&made(change));
            let refused = refused.unwrap_err();
            assert!(
                refused.starts_with("TEMPLATE_NOT_STARTABLE"),
                "{name}: {refused}"
            );
            match (looser, &says) {
                (Some(part), Some(says)) => assert!(says.contains(part), "{name}: {says}"),
                (None, None) => {}
                _ => panic!("{name}: {says:?}"),
            }
        }
        // What was written of the data and is not any more, or of fewer data, is looser as well.
        let few = made(&|d| d.base.runtime.conduct.data.reads = vec!["a".into()]);
        let many = made(&|d| d.base.runtime.conduct.data.reads = vec!["a".into(), "b".into()]);
        let looser = |head: &AgentTemplateEntry, of: &AgentTemplateEntry| {
            let base = &of.base;
            head.looser_than_head(&base.tools, &base.skills, &base.runtime.conduct)
        };
        assert_eq!(looser(&many, &few), None);
        assert_eq!(looser(&few, &many).as_deref(), Some("data reads: b"));
        // A template that a request published leaves the choice to who uses it.
        let mut own = open_template();
        own.origin = TemplateOrigin::Request;
        let own = AgentTemplateEntry::publish(own, 2, 1_000).unwrap();
        assert_eq!(judge(&own), (Ok(()), None));
    }

    // spec: MEDULLA-TYPED-PACKS-R106.14
    #[test]
    fn what_a_template_leaves_open_is_put_in_and_noted_at_the_start() {
        let open = AgentTemplateEntry::publish(open_template(), 1, 1_000).unwrap();
        let none = BTreeMap::new();
        let refused = open
            .instantiate("agent:x", &none, &ResolvedDefaults::default())
            .unwrap_err();
        assert!(
            refused.starts_with(TEMPLATE_DEFAULT_UNRESOLVED.as_str()),
            "{refused}"
        );
        let agent = open
            .instantiate("agent:x", &none, &Some(&defaults()).into())
            .unwrap();
        assert_eq!(agent.model_identity, "local");
        assert_eq!(agent.policy_digest, digest('c'));
        // The written limits come with the agent.
        assert_eq!(agent.runtime.conduct, open.base.runtime.conduct);
        let noted = agent.instantiated_from.clone().unwrap().resolved;
        assert_eq!(noted.model, Some(defaults().model));
        assert_eq!(noted.policy_digest, Some(digest('c')));
        // Another default is another agent.
        let mut other = defaults();
        other.policy_digest = digest('d');
        let other = open
            .instantiate("agent:x", &none, &Some(&other).into())
            .unwrap();
        let published = |draft| {
            AgentLibraryEntry::publish(draft, 1, 1)
                .unwrap()
                .definition_digest
        };
        assert_ne!(published(agent), published(other));
        // A pin of the template is not replaced by a default, and nothing is noted.
        let pinned = template()
            .instantiate("agent:x", &none, &Some(&defaults()).into())
            .unwrap();
        assert_eq!(pinned.model_identity, "claude-opus-5");
        assert_eq!(
            pinned.instantiated_from.unwrap().resolved,
            ResolvedDefaults::default()
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R106.14
    #[test]
    fn a_template_without_a_tool_is_kept_and_can_not_be_started() {
        let mut bare = open_template();
        bare.base.tools.clear();
        AgentTemplateEntry::publish(bare.clone(), 1, 1_000).expect_err("it does not say why");
        bare.blocked = Some(TemplateBlock::NoTool);
        let kept = AgentTemplateEntry::publish(bare, 1, 1_000).unwrap();
        let refused = kept.instantiate("agent:x", &BTreeMap::new(), &Some(&defaults()).into());
        let refused = refused.unwrap_err();
        assert!(
            refused.starts_with(TEMPLATE_NOT_STARTABLE.as_str()),
            "{refused}"
        );
        assert!(refused.ends_with("no_tool"), "{refused}");
    }

    /// The names of the published model profiles.
    fn local(pin: &mut TemplateModelPin) -> Result<(), String> {
        pin.model_identity = "local".into();
        Ok(())
    }

    // spec: MEDULLA-TYPED-PACKS-R106.14
    #[test]
    fn an_agent_that_names_a_template_is_what_the_template_gives() {
        let open = AgentTemplateEntry::publish(open_template(), 1, 1_000).unwrap();
        let agent = open
            .instantiate("agent:x", &BTreeMap::new(), &Some(&defaults()).into())
            .unwrap();
        open.require_instance(&agent, local).unwrap();
        // Who makes it, and for what, is the maker's.
        let mut mine = agent.clone();
        mine.actor_scope = "agent:maker".into();
        mine.purpose_id = "orders".into();
        open.require_instance(&mine, local).unwrap();

        type Change = fn(&mut AgentLibraryEntryDraft);
        let changes: [(&str, Change); 5] = [
            ("runtime", |agent| {
                agent.runtime.conduct.guardrails.never.clear()
            }),
            ("tools", |agent| {
                let more = dep("tool:more", AgentComponentKind::Tool, 'e');
                agent.tools.push(more);
            }),
            ("role", |agent| agent.role = "another".into()),
            ("model_identity", |agent| {
                agent.model_identity = "another".into()
            }),
            ("instantiated_from", |agent| {
                let noted = agent.instantiated_from.as_mut().unwrap();
                noted.resolved.model.as_mut().unwrap().model_identity = "another".into();
            }),
        ];
        for (field, change) in changes {
            let mut other = agent.clone();
            change(&mut other);
            let refused = open.require_instance(&other, local).unwrap_err();
            assert!(
                refused.starts_with(INSTANCE_DIFFERS_FROM_TEMPLATE.as_str())
                    && refused.contains(field),
                "{refused}"
            );
            // The same agent is anybody's own when it names no template.
            other.instantiated_from = None;
            open.require_instance(&other, local).unwrap();
        }
        // A template that can not be started gives no agent, whoever wrote one.
        let mut blocked = open_template();
        blocked.blocked = Some(TemplateBlock::PromptArguments);
        let blocked = AgentTemplateEntry::publish(blocked, 1, 1_000).unwrap();
        let refused = blocked.require_instance(&agent, local).unwrap_err();
        assert!(
            refused.starts_with(TEMPLATE_NOT_STARTABLE.as_str()),
            "{refused}"
        );
        // A start under another policy than the engine's.
        refuse_stale_policy(None, "now").unwrap();
        refuse_stale_policy(Some("now"), "now").unwrap();
        let refused = refuse_stale_policy(Some("before"), "now").unwrap_err();
        assert!(
            refused.starts_with(TEMPLATE_DEFAULT_STALE.as_str()),
            "{refused}"
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R106.14
    #[test]
    fn a_template_names_the_words_that_block_it_and_why_it_was_withdrawn() {
        let mut unknown = open_template();
        unknown.unknown_words = vec!["guardrail".into()];
        assert!(unknown.validate().is_err(), "a word that blocks nothing");
        unknown.blocked = Some(TemplateBlock::UnknownWord);
        unknown.validate().unwrap();
        let none = AgentTemplateEntry::publish(open_template(), 1, 1).unwrap();
        let named = AgentTemplateEntry::publish(unknown, 1, 1).unwrap();
        assert_ne!(named.definition_digest, none.definition_digest);

        let gone = none.withdraw_for("no\nrole", 2, 2).unwrap();
        assert_eq!(gone.withdrawn_because.as_deref(), Some("no role"));
        assert_eq!(gone.definition_digest, none.definition_digest);
        let mut lying = none.clone();
        lying.withdrawn_because = Some("no role".into());
        assert!(
            lying.validate().is_err(),
            "a published template says no reason"
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R106.14
    #[test]
    fn only_the_template_of_a_pack_is_withdrawn_and_comes_back() {
        let own = template().withdraw(2, 2_000).unwrap_err();
        assert!(own.starts_with("WITHDRAWN_NOT_ALLOWED"), "{own}");
        let packed = AgentTemplateEntry::publish(open_template(), 1, 1_000).unwrap();
        let withdrawn = packed.withdraw(2, 2_000).unwrap();
        assert_eq!(withdrawn.lifecycle, AgentLibraryLifecycle::Withdrawn);
        withdrawn
            .instantiate("agent:x", &BTreeMap::new(), &Some(&defaults()).into())
            .expect_err("a withdrawn template makes no agent");
        // A request may not write it.
        let refused = refuse_pack_owned(&packed.template_id, &packed.origin).unwrap_err();
        assert!(
            refused.starts_with(TEMPLATE_OF_A_PACK.as_str()),
            "{refused}"
        );
        // Nor take the form of its id.
        let own = TemplateOrigin::Request;
        refuse_pack_form("template:clerk", &own).unwrap();
        let refused = refuse_pack_form("connector-a/clerk", &own).unwrap_err();
        assert!(
            refused.starts_with(TEMPLATE_OF_A_PACK.as_str()),
            "{refused}"
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R106.14
    #[test]
    fn an_open_template_keeps_its_form_over_both_encodings() {
        let entry = AgentTemplateEntry::publish(open_template(), 1, 1_000).unwrap();
        let json = serde_json::to_value(&entry).unwrap();
        assert_eq!(json["base"]["model"]["source"], "installation_default");
        let limits = &json["base"]["runtime"]["conduct"]["guardrails"];
        assert_eq!(limits["enforcement"], "by_the_runner_not_the_engine");
        assert_eq!(
            serde_json::from_value::<AgentTemplateEntry>(json).unwrap(),
            entry
        );
        for entry in [entry, template()] {
            let bytes = rmp_serde::to_vec_named(&entry).unwrap();
            assert_eq!(
                rmp_serde::from_slice::<AgentTemplateEntry>(&bytes).unwrap(),
                entry
            );
        }
    }
}
