//! The catalog attributes a pack member carries for the fleet catalog
//! projection (contract request medulla-fleet-catalog R1).
//!
//! Each is a pure function of the entry's own content, so each belongs in the
//! definition digest like every other pack attribute:
//!
//! * `mcp.media_type` on MCP resources, resource templates and skill files;
//! * `skill.type` on skills, the `SKILL.md` front-matter `skill_type` verbatim;
//! * `skill.domain` and `skill.tags` on skills, the `SKILL.md` front-matter keys `domain` and
//!   `tags`, the tags joined by commas in written order (MEDULLA-TYPED-PACKS-R821);
//! * `skill.ontology_refs` on skills, the `SKILL.md` front-matter `ontology_refs` key
//!   (whitespace-separated IRIs) verbatim, so the fleet catalog can render the
//!   skill package from the ontology terms it references;
//! * `sdk.tool_mode` on tools, the pack builder's declaration (EG never
//!   re-derives it from the schema);
//! * `mcp.prompt_arguments` on prompts, how many arguments the prompt takes;
//! * `pack.origin`, where the publisher has the entry from.

use std::collections::BTreeMap;

use medulla_catalog_types::connector_pack::annotations::{
    ENTRY_ORIGIN_ATTRIBUTE, PROMPT_ARGUMENTS_ATTRIBUTE,
};
use medulla_catalog_types::connector_pack::digest::tool_mode_token;
use medulla_catalog_types::{connector_pack::PackEntry, connector_pack::PackEntryKind};

use super::front_matter::{declared_domain_and_tags, declared_skill_type, front_matter_value};

/// How many arguments a prompt takes. A body that is a plain text has none.
pub fn prompt_arguments(body: &[u8]) -> usize {
    let definition: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let arguments = definition.get("arguments");
    arguments.and_then(|all| all.as_array()).map_or(0, Vec::len)
}

/// Add the catalog attributes `entry` declares.
pub fn add_catalog_attributes(
    attributes: &mut BTreeMap<String, String>,
    entry: &PackEntry,
    body: &[u8],
) {
    if matches!(
        entry.kind,
        PackEntryKind::Resource | PackEntryKind::ResourceTemplate | PackEntryKind::SkillFile
    ) {
        attributes.insert("mcp.media_type".into(), entry.media_type.clone());
    }
    if entry.kind == PackEntryKind::Skill {
        if let Ok(Some(skill_type)) = declared_skill_type(body) {
            attributes.insert("skill.type".into(), skill_type.into());
        }
        if let Ok((domain, tags)) = declared_domain_and_tags(body) {
            attributes.extend(domain.map(|domain| ("skill.domain".into(), domain)));
            if !tags.is_empty() {
                attributes.insert("skill.tags".into(), tags.join(","));
            }
        }
        if let Some(refs) = front_matter_value(body, "ontology_refs") {
            attributes.insert("skill.ontology_refs".into(), refs);
        }
    }
    if entry.kind == PackEntryKind::Prompt {
        let count = prompt_arguments(body).to_string();
        attributes.insert(PROMPT_ARGUMENTS_ATTRIBUTE.into(), count);
    }
    if let Some(origin) = entry.annotations.origin {
        attributes.insert(ENTRY_ORIGIN_ATTRIBUTE.into(), origin.as_str().into());
    }
    if let Some(mode) = entry.annotations.tool_mode {
        attributes.insert("sdk.tool_mode".into(), tool_mode_token(mode).into());
    }
}
