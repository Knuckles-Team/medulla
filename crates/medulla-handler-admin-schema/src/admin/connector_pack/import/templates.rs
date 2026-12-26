//! The agent templates of a pack, derived from its prompts (MEDULLA-TYPED-PACKS-R106.14).
//!
//! A prompt that says in its `agent` block which tools, skills, data and limits its agent has
//! becomes one template, in the write that commits the pack. Nothing is guessed: a name the pack
//! does not hold is left out and the result of the import says so. The written limits are never
//! left out. The model and the policy are left to the installation.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use medulla_agent_types::agent_component::ComponentDependency;
use medulla_agent_types::agent_library::conduct::{AgentConduct, AgentDataUse, AgentGuardrails};
use medulla_agent_types::agent_library::{AgentLibraryLifecycle, AgentRuntimeContract};
use medulla_agent_types::agent_template::{
    one_line, AgentTemplateDraft, AgentTemplateEntry, AgentTemplateMutationKind, TemplateBase,
    TemplateBlock, TemplateModel, TemplateOrigin, TemplatePolicy, MAX_TEMPLATE_PROSE_CHARS,
};
use medulla_catalog_types::connector_pack::{
    ConnectorPackImportRequest, PackEntry, PackEntryKind, PackEntryRecord, PackViolation,
    PackViolationCode, PackWarning, PackWarningCode,
};
use medulla_method_contract::contract::Digest256;
use medulla_persistence_catalog_ledgers::connector_pack::commit::ConnectorPackTemplateCommit;
use medulla_persistence_records::agent_library::AgentLibraryStore;

use medulla_handler_admin_pack_validation::admin::connector_pack::import::catalog_attributes::prompt_arguments;
use medulla_handler_admin_pack_validation::admin::connector_pack::import::facts::component_kind;
use medulla_handler_admin_pack_validation::admin::connector_pack::import::validation::{
    section_bytes, violation,
};

/// What the import does with the templates of the pack.
#[derive(Default)]
pub struct DerivedTemplates {
    /// The revisions to write. An unchanged template has none.
    pub commits: Vec<ConnectorPackTemplateCommit>,
    pub warnings: Vec<PackWarning>,
}

/// The words an `agent` block may hold. `kind` and `business_role` describe the prompt for people
/// and are no part of the template.
const BLOCK_WORDS: [&str; 7] = [
    "business_role",
    "data",
    "guardrails",
    "kind",
    "outputs",
    "skills",
    "tools",
];
const LIMIT_WORDS: [&str; 2] = ["approval_required", "never"];
const DATA_WORDS: [&str; 2] = ["reads", "writes"];

/// Take the words the engine does not know out of `block` and give them, each once and in order.
/// A misspelled limit must not make an agent looser than its prompt, so they block the template.
fn take_unknown(block: &mut serde_json::Value) -> Vec<String> {
    let mut unknown = BTreeSet::new();
    let parts: [(&str, &str, &[&str]); 3] = [
        ("", "", &BLOCK_WORDS),
        ("/guardrails", "guardrails.", &LIMIT_WORDS),
        ("/data", "data.", &DATA_WORDS),
    ];
    for (place, prefix, known) in parts {
        let part = block
            .pointer_mut(place)
            .and_then(|part| part.as_object_mut());
        let Some(part) = part else { continue };
        part.retain(|word, _| {
            let is_known = known.contains(&word.as_str());
            if !is_known {
                unknown.insert(one_line(&format!("{prefix}'{word}'"), MAX_WORD_CHARS));
            }
            is_known
        });
    }
    unknown.into_iter().collect()
}

/// Longest word that is named as unknown.
const MAX_WORD_CHARS: usize = 128;

/// The part of a prompt that describes its agent.
#[derive(Deserialize)]
struct AgentBlock {
    #[serde(default)]
    tools: Vec<String>,
    #[serde(default)]
    skills: Vec<String>,
    #[serde(default)]
    data: AgentDataUse,
    #[serde(default)]
    guardrails: WrittenLimits,
    #[serde(default)]
    outputs: Vec<String>,
}

/// The limits of a prompt.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenLimits {
    #[serde(default)]
    approval_required: Vec<String>,
    #[serde(default)]
    never: Vec<String>,
}

impl AgentBlock {
    fn conduct(&mut self) -> AgentConduct {
        AgentConduct {
            guardrails: AgentGuardrails {
                approval_required: once(&mut self.guardrails.approval_required),
                never: once(&mut self.guardrails.never),
                ..AgentGuardrails::default()
            },
            data: AgentDataUse {
                reads: once(&mut self.data.reads),
                writes: once(&mut self.data.writes),
            },
            outputs: once(&mut self.outputs),
        }
    }
}

/// The entries of a list, each once and in order.
fn once(list: &mut Vec<String>) -> Vec<String> {
    let each: BTreeSet<String> = list.drain(..).collect();
    each.into_iter().collect()
}

/// The components the import leaves the pack with, by the name the pack gives them.
struct PackParts<'a> {
    pins: BTreeMap<(&'static str, &'a str), ComponentDependency>,
    ontologies: Vec<ComponentDependency>,
}

const TOOL: &str = "tool";
const SKILL: &str = "skill";

impl<'a> PackParts<'a> {
    fn of(all: &[&'a PackEntry], records: &[PackEntryRecord]) -> Self {
        let by_uri: BTreeMap<_, _> = records.iter().map(|r| (r.uri.as_str(), r)).collect();
        let mut parts = Self {
            pins: BTreeMap::new(),
            ontologies: Vec::new(),
        };
        for entry in all {
            let Some(record) = by_uri.get(entry.uri.as_str()) else {
                continue;
            };
            let pin = ComponentDependency {
                component_id: record.component_id.clone(),
                kind: component_kind(entry),
                definition_digest: record.definition_digest.clone(),
            };
            let named = match entry.kind {
                PackEntryKind::Tool => TOOL,
                PackEntryKind::Skill => SKILL,
                PackEntryKind::Prompt => "prompt",
                PackEntryKind::Ontology => {
                    parts.ontologies.push(pin);
                    continue;
                }
                _ => continue,
            };
            parts.pins.insert((named, entry.name.as_str()), pin);
        }
        parts.ontologies.sort();
        parts
    }

    /// The pins of `names`, and the names the pack does not hold.
    fn resolve(
        &self,
        kind: &'static str,
        names: &[String],
    ) -> (Vec<ComponentDependency>, Vec<String>) {
        let mut found = Vec::new();
        let mut missing = Vec::new();
        for name in names.iter().collect::<BTreeSet<_>>() {
            match self.pins.get(&(kind, name.as_str())) {
                Some(pin) => found.push(pin.clone()),
                None => missing.push(name.clone()),
            }
        }
        (found, missing)
    }
}

/// The revisions that bring the templates of the pack to what its prompts say now.
pub fn derive(
    store: &AgentLibraryStore,
    request: &ConnectorPackImportRequest,
    archive: &[u8],
    all: &[&PackEntry],
    records: &[PackEntryRecord],
    violations: &mut Vec<PackViolation>,
) -> Result<DerivedTemplates, String> {
    let connector = request.index.connector.as_str();
    let now = request.context.created_at_ms;
    let mut current = store.templates_of_connector(&request.context.tenant_id, connector)?;
    let parts = PackParts::of(all, records);
    let mut derived = DerivedTemplates::default();
    for entry in all
        .iter()
        .filter(|entry| entry.kind == PackEntryKind::Prompt)
    {
        let body = section_bytes(archive, &entry.body)?;
        let wanted = match draft(request, entry, body, &parts, &mut derived.warnings) {
            Ok(Some(wanted)) => wanted,
            Ok(None) => continue,
            Err(detail) => {
                let code = PackViolationCode::MalformedBody;
                violations.push(violation(code, Some(&entry.uri), &detail));
                continue;
            }
        };
        let kept = current.remove(&wanted.template_id);
        match next_revision(wanted, kept.as_ref(), now) {
            Ok(Some(commit)) => {
                let earlier = kept.as_ref().and_then(|kept| {
                    let base = &kept.base;
                    let conduct = &base.runtime.conduct;
                    commit
                        .entry
                        .looser_than_head(&base.tools, &base.skills, conduct)
                });
                if let Some(limit) = earlier {
                    derived.warnings.push(PackWarning {
                        code: PackWarningCode::TemplateTightened,
                        uri: Some(entry.uri.clone()),
                        detail: shortened(format!(
                            "agents made of revision {} or earlier of template '{}' take no new \
                             work until they are made again: {limit}",
                            commit.expected_revision, commit.entry.template_id
                        )),
                    });
                }
                derived.commits.push(commit);
            }
            Ok(None) => {}
            Err(detail) => {
                // What an earlier pack said may be looser than what this one says, so it does not
                // stay startable.
                if let Some(kept) = kept.as_ref().filter(|kept| is_startable(kept)) {
                    let entry = kept.withdraw_for(&detail, kept.entry_revision + 1, now)?;
                    derived.commits.push(withdrawal(kept.entry_revision, entry));
                }
                derived.warnings.push(PackWarning {
                    code: PackWarningCode::TemplateNotDerived,
                    uri: Some(entry.uri.clone()),
                    detail: shortened(detail),
                });
            }
        }
    }
    // What is left has no prompt in the pack any more.
    for gone in current.into_values() {
        if is_startable(&gone) {
            let entry = gone.withdraw(gone.entry_revision + 1, now)?;
            derived.commits.push(withdrawal(gone.entry_revision, entry));
        }
    }
    Ok(derived)
}

/// Whether `template` is one of a pack and published.
fn is_startable(template: &AgentTemplateEntry) -> bool {
    matches!(template.origin, TemplateOrigin::PackPrompt { .. })
        && template.lifecycle == AgentLibraryLifecycle::Published
}

fn withdrawal(expected_revision: u64, entry: AgentTemplateEntry) -> ConnectorPackTemplateCommit {
    ConnectorPackTemplateCommit {
        expected_revision,
        kind: AgentTemplateMutationKind::Withdraw,
        entry,
    }
}

/// The template one prompt describes; none when it describes no agent.
fn draft(
    request: &ConnectorPackImportRequest,
    entry: &PackEntry,
    body: &[u8],
    parts: &PackParts<'_>,
    warnings: &mut Vec<PackWarning>,
) -> Result<Option<AgentTemplateDraft>, String> {
    let mut definition: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let block = definition.get_mut("agent").map(serde_json::Value::take);
    let Some(mut block) = block.filter(|block| !block.is_null()) else {
        return Ok(None);
    };
    let unknown_words = take_unknown(&mut block);
    let mut block = AgentBlock::deserialize(&block)
        .map_err(|error| format!("the prompt's agent block is not readable: {error}"))?;
    let Some(prompt) = parts.pins.get(&("prompt", entry.name.as_str())) else {
        return Ok(None);
    };
    let conduct = block.conduct();
    conduct.validate()?;
    let (tools, missing_tools) = parts.resolve(TOOL, &block.tools);
    let (skills, missing_skills) = parts.resolve(SKILL, &block.skills);
    let missing: Vec<String> = [(TOOL, &missing_tools), (SKILL, &missing_skills)]
        .into_iter()
        .flat_map(|(kind, names)| names.iter().map(move |name| format!("{kind} '{name}'")))
        .collect();
    if !missing.is_empty() {
        let names = missing.join(", ");
        warnings.push(PackWarning {
            code: PackWarningCode::PromptNameMissing,
            uri: Some(entry.uri.clone()),
            detail: shortened(format!(
                "prompt '{}' names {} the pack does not hold: {names}",
                entry.name,
                missing.len()
            )),
        });
    }
    if !unknown_words.is_empty() {
        warnings.push(PackWarning {
            code: PackWarningCode::TemplateBlocked,
            uri: Some(entry.uri.clone()),
            detail: shortened(format!(
                "no agent starts from prompt '{}': the engine does not know {}",
                entry.name,
                unknown_words.join(", ")
            )),
        });
    }
    let blocked = [
        (!unknown_words.is_empty(), TemplateBlock::UnknownWord),
        (prompt_arguments(body) > 0, TemplateBlock::PromptArguments),
        (tools.is_empty(), TemplateBlock::NoTool),
        (skills.is_empty(), TemplateBlock::NoSkill),
        (parts.ontologies.is_empty(), TemplateBlock::NoOntology),
    ];
    let blocked = blocked
        .into_iter()
        .find_map(|(holds, why)| holds.then_some(why));
    let role = plain(definition.pointer("/identity/role"));
    let role = role.unwrap_or_else(|| entry.name.clone());
    let connector = request.index.connector.as_str();
    let template_id = format!("{connector}/{}", entry.name);
    // The prompt and not the pack: a pack in which another part changed leaves the template.
    let source = medulla_catalog_types::connector_pack::digest::entry_digest(entry)?.to_hex();
    let version = entry.annotations.contract_version.clone();
    let version = version.unwrap_or_else(|| format!("entry-{}", &source[..12]));
    let context = &request.context;
    let base = TemplateBase {
        agent_id: template_id.clone(),
        package_id: connector.to_string(),
        version: version.clone(),
        role_digest: format!("sha256:{}", Digest256::sha256(role.as_bytes()).to_hex()),
        role,
        system_prompt: prompt.clone(),
        tools,
        skills,
        model: TemplateModel::InstallationDefault,
        ontologies: parts.ontologies.clone(),
        tenant_id: context.tenant_id.clone(),
        actor_scope: context.actor_scope.clone(),
        purpose_id: context.purpose_id.clone(),
        policy: TemplatePolicy::InstallationDefault,
        source_revision: "connector-pack".into(),
        source_revision_digest: format!("sha256:{source}"),
        runtime: AgentRuntimeContract {
            conduct,
            ..AgentRuntimeContract::default()
        },
    };
    Ok(Some(AgentTemplateDraft {
        template_id,
        version,
        base,
        params: Vec::new(),
        tenant_id: context.tenant_id.clone(),
        actor_scope: context.actor_scope.clone(),
        purpose_id: context.purpose_id.clone(),
        policy_digest: context.policy_digest.clone(),
        origin: TemplateOrigin::PackPrompt {
            connector: connector.to_string(),
            prompt: entry.name.clone(),
        },
        blocked,
        title: plain(definition.get("title")),
        goal: plain(definition.pointer("/identity/goal")),
        missing_tools,
        missing_skills,
        unknown_words,
    }))
}

/// The written text on one line and within the bound of a template; none when there is none. The
/// whole text stands in the prompt.
fn plain(written: Option<&serde_json::Value>) -> Option<String> {
    let text = one_line(written?.as_str()?, MAX_TEMPLATE_PROSE_CHARS);
    (!text.is_empty()).then_some(text)
}

/// The revision that turns `current` into `wanted`; none when nothing changed.
fn next_revision(
    mut wanted: AgentTemplateDraft,
    current: Option<&AgentTemplateEntry>,
    now: u64,
) -> Result<Option<ConnectorPackTemplateCommit>, String> {
    let mut kind = AgentTemplateMutationKind::Publish;
    let (mut expected_revision, mut created_at_ms) = (0, now);
    if let Some(current) = current {
        if current.origin != wanted.origin {
            return Err(format!(
                "agent template '{}' was published by a request and stays as it is",
                wanted.template_id
            ));
        }
        let kept = current.as_draft();
        // Who imported a pack last is no part of what its prompt says.
        wanted.actor_scope.clone_from(&kept.actor_scope);
        wanted.purpose_id.clone_from(&kept.purpose_id);
        wanted.policy_digest.clone_from(&kept.policy_digest);
        wanted.base.actor_scope.clone_from(&kept.base.actor_scope);
        wanted.base.purpose_id.clone_from(&kept.base.purpose_id);
        match current.lifecycle {
            AgentLibraryLifecycle::Published if kept == wanted => return Ok(None),
            AgentLibraryLifecycle::Published => {}
            AgentLibraryLifecycle::Withdrawn => kind = AgentTemplateMutationKind::Republish,
            AgentLibraryLifecycle::Retired => {
                return Err(format!(
                    "agent template '{}' is retired",
                    wanted.template_id
                ));
            }
        }
        (expected_revision, created_at_ms) = (current.entry_revision, current.created_at_ms);
    }
    let state = AgentLibraryLifecycle::Published;
    let revision = expected_revision + 1;
    Ok(Some(ConnectorPackTemplateCommit {
        expected_revision,
        kind,
        entry: AgentTemplateEntry::create(wanted, revision, state, created_at_ms, now)?,
    }))
}

fn shortened(detail: String) -> String {
    detail.chars().take(1024).collect()
}
