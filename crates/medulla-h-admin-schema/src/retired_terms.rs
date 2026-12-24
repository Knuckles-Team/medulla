//! The class and property IRIs a release renamed or merged, and what replaced each one.
//!
//! Two readers share the tables: a connector pack that names a retired address is read as if it
//! named the current one (`admin::connector_pack::admitted`), and the upgrade of a store of an
//! earlier release rewrites what that release stored.
//!
//! medulla-rename-codemod: keep-old-names (this module must name the retired terms; the rename
//! codemod skips files carrying this marker).

use std::collections::BTreeSet;

/// Every retired class IRI under the one ontology base and the IRI that replaces
/// it (MEDULLA-TYPED-PACKS-R105.10.3: one local name per class across the core
/// namespaces). A class whose name repeated a core class's name is renamed in its
/// own namespace, or merged into the core class when it is the same concept. Each
/// entry is a whole IRI: it matches only when no name character follows it.
pub const RETIRED_TERMS: &[(&str, &str)] = &[
    (
        medulla_types::ontology_iri!("catalog#GlossaryTerm"),
        medulla_types::ontology_iri!("catalog#CatalogGlossaryTerm"),
    ),
    (
        medulla_types::ontology_iri!("catalog#Person"),
        medulla_types::ontology_iri!("catalog#PersonAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#Role"),
        medulla_types::ontology_iri!("catalog#RoleAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#Service"),
        medulla_types::ontology_iri!("catalog#ServiceAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#Team"),
        medulla_types::ontology_iri!("catalog#TeamAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#WorkflowDefinition"),
        medulla_types::ontology_iri!("catalog#WorkflowDefinitionAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#WorkflowStep"),
        medulla_types::ontology_iri!("catalog#WorkflowStepAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#Product"),
        medulla_types::ontology_iri!("catalog#ProductAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#Metric"),
        medulla_types::ontology_iri!("catalog#MetricAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#Article"),
        medulla_types::ontology_iri!("catalog#ArticleAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#ChangeRequest"),
        medulla_types::ontology_iri!("catalog#CatalogChangeRequest"),
    ),
    (
        medulla_types::ontology_iri!("connector-pack#AccessPolicy"),
        medulla_types::ontology_iri!("connector-pack#IngestAccessPolicy"),
    ),
    (
        medulla_types::ontology_iri!("connector-pack#Feature"),
        medulla_types::ontology_iri!("connector-pack#SurfaceFeature"),
    ),
    (
        medulla_types::ontology_iri!("connector-pack#Prompt"),
        medulla_types::ontology_iri!("connector-pack#SurfacePrompt"),
    ),
    (
        medulla_types::ontology_iri!("connector-pack#Skill"),
        medulla_types::ontology_iri!("connector-pack#SurfaceSkill"),
    ),
    (
        medulla_types::ontology_iri!("connector-pack#SourceObject"),
        medulla_types::ontology_iri!("connector-pack#SourceObjectMapping"),
    ),
    (
        medulla_types::ontology_iri!("connector-pack#Tool"),
        medulla_types::ontology_iri!("connector-pack#SurfaceTool"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#AccessPolicy"),
        medulla_types::ontology_iri!("data-platform#NamedAccessPolicy"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Model"),
        medulla_types::ontology_iri!("data-platform#TrainedModel"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Partition"),
        medulla_types::ontology_iri!("data-platform#TopicPartition"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Topic"),
        medulla_types::ontology_iri!("data-platform#StreamTopic"),
    ),
    (
        medulla_types::ontology_iri!("downtime-work#Budget"),
        medulla_types::ontology_iri!("downtime-work#ResourceBudget"),
    ),
    (
        medulla_types::ontology_iri!("identity-metadata#Preference"),
        medulla_types::ontology_iri!("identity-metadata#ScopedPreference"),
    ),
    (
        medulla_types::ontology_iri!("infrastructure#Deployment"),
        medulla_types::ontology_iri!("infrastructure#DeploymentWorkload"),
    ),
    (
        medulla_types::ontology_iri!("sdd-spec#Goal"),
        medulla_types::ontology_iri!("sdd-spec#DeliveryGoal"),
    ),
    (
        medulla_types::ontology_iri!("sdd-spec#Phase"),
        medulla_types::ontology_iri!("sdd-spec#DeliveryPhase"),
    ),
    (
        medulla_types::ontology_iri!("sdd-spec#Requirement"),
        medulla_types::ontology_iri!("sdd-spec#RequirementRow"),
    ),
    (
        medulla_types::ontology_iri!("sdd-spec#Spec"),
        medulla_types::ontology_iri!("sdd-spec#SpecFolder"),
    ),
    (
        medulla_types::ontology_iri!("sdd-spec#Task"),
        medulla_types::ontology_iri!("sdd-spec#TaskLine"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Collection"),
        medulla_types::ontology_iri!("core#DocumentCollection"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Column"),
        medulla_types::ontology_iri!("core#Column"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Database"),
        medulla_types::ontology_iri!("core#Database"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Dataset"),
        medulla_types::ontology_iri!("core#Dataset"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Schema"),
        medulla_types::ontology_iri!("core#Schema"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Table"),
        medulla_types::ontology_iri!("core#Table"),
    ),
    (
        medulla_types::ontology_iri!("infrastructure#Incident"),
        medulla_types::ontology_iri!("core#Incident"),
    ),
    // MEDULLA-MACHINE-R001.2, R003.3: one machine class and one set of hardware part terms in
    // the core namespace. The three host classes merge into `core#Machine`; the duplicate
    // interface, accelerator and interface-link terms move to their core counterparts.
    (
        medulla_types::ontology_iri!("infrastructure#Host"),
        medulla_types::ontology_iri!("core#Machine"),
    ),
    (
        medulla_types::ontology_iri!("core#InfrastructureHost"),
        medulla_types::ontology_iri!("core#Machine"),
    ),
    (
        medulla_types::ontology_iri!("core#HardwareNode"),
        medulla_types::ontology_iri!("core#Machine"),
    ),
    (
        medulla_types::ontology_iri!("infrastructure#NetworkInterface"),
        medulla_types::ontology_iri!("core#NetworkInterface"),
    ),
    (
        medulla_types::ontology_iri!("infrastructure#GPUAccelerator"),
        medulla_types::ontology_iri!("core#Accelerator"),
    ),
    (
        medulla_types::ontology_iri!("infrastructure#hasInterface"),
        medulla_types::ontology_iri!("core#hasNetworkInterface"),
    ),
];

/// The current IRI of `iri`, or `None` when it is not retired.
pub fn current_iri(iri: &str) -> Option<String> {
    // A name under the one base has no earlier namespace; it can only be a renamed term.
    if iri.starts_with(medulla_types::ontology_base!()) {
        current_term(iri).map(str::to_string)
    } else {
        rewrite_text(iri)
    }
}

/// Whether `iri` lies in a retired namespace that no entry translates. The pages of the
/// connector SDK are still served, so an address there that is no entry is a page, not a term.
pub fn is_untranslated(iri: &str) -> bool {
    RETIRED_MARKERS
        .iter()
        .filter(|marker| **marker != SDK_PAGES)
        .any(|marker| iri.contains(marker))
}

/// The first retired address in `text`, with the one that replaces it where there is one. For a
/// body that cannot be read with other names, since its author's digest covers them.
pub fn first_retired(text: &str) -> Option<(&str, Option<String>)> {
    text.match_indices("http").find_map(|(at, _)| {
        let tail = &text[at..];
        let end = tail
            .find(|c: char| c.is_whitespace() || "<>\"'\\,;)}]`".contains(c))
            .unwrap_or(tail.len());
        let iri = &tail[..end];
        let current = current_iri(iri);
        (current.is_some() || is_untranslated(iri)).then_some((iri, current))
    })
}

/// Whether a document in Turtle can name something retired. It can name it by a prefix, so the
/// quick check looks for a retired host or the last part of a renamed term.
pub fn document_may_name_retired(text: &str) -> bool {
    RETIRED_MARKERS.iter().any(|marker| text.contains(marker))
        || RETIRED_TERMS.iter().any(|(old, _)| {
            let name = old.rsplit(['#', '/']).next().unwrap_or(old);
            text.contains(name)
        })
}

fn current_term(iri: &str) -> Option<&'static str> {
    static CURRENT: std::sync::OnceLock<std::collections::HashMap<&'static str, &'static str>> =
        std::sync::OnceLock::new();
    CURRENT
        .get_or_init(|| RETIRED_TERMS.iter().copied().collect())
        .get(iri)
        .copied()
}

/// Every retired namespace and the IRI that replaces its prefix, most specific
/// first; the first matching entry wins. An old IRI ending in `#` or `/` is a
/// prefix (the rest of the IRI is kept); any other old IRI is a whole IRI and
/// matches only when no name character follows it. The replacements derive from
/// the one ontology base. The 14 governed-concept paths that existed under both
/// legacy product tokens merge into one concept each, so both token paths map to
/// the same prefix.
pub const NAMESPACE_REWRITES: &[(&str, &str)] = &[
    // The legacy `au:` alias: three names live in core (the machine class among them), everything
    // else in infrastructure.
    (
        "http://agent-utilities.dev/ontology#HardwareNode",
        medulla_types::ontology_iri!("core#Machine"),
    ),
    (
        "http://agent-utilities.dev/ontology#Agent",
        medulla_types::ontology_iri!("core#Agent"),
    ),
    (
        "http://agent-utilities.dev/ontology#WorldModel",
        medulla_types::ontology_iri!("core#WorldModel"),
    ),
    (
        "https://agent-utilities.dev/ontology#HardwareNode",
        medulla_types::ontology_iri!("core#Machine"),
    ),
    (
        "https://agent-utilities.dev/ontology#Agent",
        medulla_types::ontology_iri!("core#Agent"),
    ),
    (
        "https://agent-utilities.dev/ontology#WorldModel",
        medulla_types::ontology_iri!("core#WorldModel"),
    ),
    (
        "http://agent-utilities.dev/ontology#",
        medulla_types::ontology_iri!("infrastructure#"),
    ),
    (
        "https://agent-utilities.dev/ontology#",
        medulla_types::ontology_iri!("infrastructure#"),
    ),
    (
        "http://agent-utilities.dev/ontology",
        medulla_types::ontology_iri!("infrastructure"),
    ),
    (
        "https://agent-utilities.dev/ontology",
        medulla_types::ontology_iri!("infrastructure"),
    ),
    // The engine's runtime assertion vocabulary (both retired spellings).
    (
        "http://medulla/owl#",
        medulla_types::ontology_iri!("reasoning#"),
    ),
    (
        "http://epistemic-graph/owl#",
        medulla_types::ontology_iri!("reasoning#"),
    ),
    // Governed concepts, schemes and pillars.
    (
        "http://knuckles.team/kg/concept/AU/",
        medulla_types::ontology_iri!("concept#"),
    ),
    (
        "http://knuckles.team/kg/concept/EG/",
        medulla_types::ontology_iri!("concept#"),
    ),
    (
        "http://knuckles.team/kg/scheme/AU",
        medulla_types::ontology_iri!("concept-scheme#governed-concepts"),
    ),
    (
        "http://knuckles.team/kg/scheme/EG",
        medulla_types::ontology_iri!("concept-scheme#governed-concepts"),
    ),
    (
        "http://knuckles.team/kg/pillar/",
        medulla_types::ontology_iri!("pillar#"),
    ),
    // Modules renamed for their domain or moved under the connector prefix.
    (
        "http://knuckles.team/kg/arbora#",
        medulla_types::ontology_iri!("admission#"),
    ),
    (
        "http://knuckles.team/kg/bellwether-mcp/shape#",
        medulla_types::ontology_iri!("connector/bellwether-shapes#"),
    ),
    (
        "http://knuckles.team/kg/artcraft/workflows#",
        medulla_types::ontology_iri!("connector/artcraft-workflows#"),
    ),
    (
        "http://knuckles.team/kg/artcraft/",
        medulla_types::ontology_iri!("connector/"),
    ),
    (
        "http://knuckles.team/kg/arr",
        medulla_types::ontology_iri!("connector/arr"),
    ),
    (
        "http://knuckles.team/kg/arr#",
        medulla_types::ontology_iri!("connector/arr#"),
    ),
    (
        "http://knuckles.team/kg/qbittorrent",
        medulla_types::ontology_iri!("connector/qbittorrent"),
    ),
    (
        "http://knuckles.team/kg/qbittorrent#",
        medulla_types::ontology_iri!("connector/qbittorrent#"),
    ),
    (
        "http://knuckles.team/kg/erpnext",
        medulla_types::ontology_iri!("connector/erpnext"),
    ),
    (
        "http://knuckles.team/kg/erpnext#",
        medulla_types::ontology_iri!("connector/erpnext#"),
    ),
    (
        "http://knuckles.team/kg/emerald-finance",
        medulla_types::ontology_iri!("connector/emerald-finance"),
    ),
    (
        "http://knuckles.team/kg/emerald-finance#",
        medulla_types::ontology_iri!("connector/emerald-finance#"),
    ),
    (
        "https://knuckles-team.github.io/agent-connector-sdk/access#",
        medulla_types::ontology_iri!("access#"),
    ),
    (
        "https://knuckles-team.github.io/scion-sdk/access#",
        medulla_types::ontology_iri!("access#"),
    ),
    (
        "https://knuckles-team.github.io/scion-sdk/lifecycle",
        medulla_types::ontology_iri!("connector-lifecycle"),
    ),
    (
        "https://knuckles-team.github.io/scion-sdk/lifecycle#",
        medulla_types::ontology_iri!("connector-lifecycle#"),
    ),
    (
        "https://knuckles-team.github.io/scion-sdk/breaker#",
        medulla_types::ontology_iri!("circuit-breaker#"),
    ),
    (
        "https://knuckles-team.github.io/scion-sdk/stream",
        medulla_types::ontology_iri!("stream-transport"),
    ),
    (
        "https://knuckles-team.github.io/scion-sdk/stream#",
        medulla_types::ontology_iri!("stream-transport#"),
    ),
    (
        "https://knuckles-team.github.io/scion-sdk/contract",
        medulla_types::ontology_iri!("surface-contract"),
    ),
    (
        "https://knuckles-team.github.io/scion-sdk/contract#",
        medulla_types::ontology_iri!("surface-contract#"),
    ),
    (
        "http://knuckles.team/xsrc#",
        medulla_types::ontology_iri!("source-record#"),
    ),
    (
        "http://knuckles.team/xsrc/",
        medulla_types::ontology_iri!("source-record/"),
    ),
    (
        "http://knuckles.team/test/",
        medulla_types::ontology_iri!("test/"),
    ),
    (
        "https://example.invalid/ontology/",
        medulla_types::ontology_iri!("connector/"),
    ),
    // The shared core vocabulary, its document, and every other `kg/<module>`.
    (
        "http://knuckles.team/kg#",
        medulla_types::ontology_iri!("core#"),
    ),
    (
        "http://knuckles.team/kg",
        medulla_types::ontology_iri!("core"),
    ),
    ("http://knuckles.team/kg/", medulla_types::ontology_base!()),
];

/// The pages of the connector SDK, where some vocabularies had their address.
const SDK_PAGES: &str = "knuckles-team.github.io/scion-sdk/";

/// Host fragments every entry of [`NAMESPACE_REWRITES`] contains; a quick filter.
const RETIRED_MARKERS: [&str; 7] = [
    "knuckles.team/",
    "medulla/owl#",
    "epistemic-graph/owl#",
    "agent-utilities.dev/ontology",
    "example.invalid/ontology/",
    "knuckles-team.github.io/agent-connector-sdk/",
    SDK_PAGES,
];

fn name_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'#' | b'/')
}

/// The first rewrite entry matching the start of `tail`, with the byte length of
/// the old text it covers.
fn matching_rewrite(tail: &str) -> Option<(usize, &'static str, &'static str)> {
    RETIRED_TERMS
        .iter()
        .chain(NAMESPACE_REWRITES)
        .find_map(|(old, new)| {
            let rest = tail.strip_prefix(old)?;
            let prefix = old.ends_with(['#', '/']);
            let whole = prefix || !rest.as_bytes().first().copied().is_some_and(name_char);
            whole.then_some((old.len(), *old, *new))
        })
}

/// Whether `text` may hold a retired IRI: a retired-namespace host fragment or a
/// retired class IRI (a quick filter; matching decides).
pub fn may_hold_retired(text: &[u8]) -> bool {
    let holds = |needle: &str| {
        text.windows(needle.len())
            .any(|window| window == needle.as_bytes())
    };
    RETIRED_MARKERS.iter().any(|marker| holds(marker))
        || RETIRED_TERMS.iter().any(|(old, _)| holds(old))
}

/// Rewrite `text` until it holds no retired IRI: a retired-namespace IRI whose
/// replacement is itself a retired class IRI is rewritten twice. Replacements
/// never hold a retired IRI, so the second pass is the last. `seen` collects every old IRI met.
pub fn rewrite_traced(text: &str, mut seen: Option<&mut BTreeSet<&'static str>>) -> Option<String> {
    let mut current = rewrite_pass(text, seen.as_deref_mut())?;
    while let Some(next) = rewrite_pass(&current, seen.as_deref_mut()) {
        current = next;
    }
    Some(current)
}

fn rewrite_pass(text: &str, mut seen: Option<&mut BTreeSet<&'static str>>) -> Option<String> {
    if !may_hold_retired(text.as_bytes()) {
        return None;
    }
    let mut out = String::with_capacity(text.len() + 32);
    let mut rest = text;
    let mut changed = false;
    while let Some(at) = rest.find("http") {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        match matching_rewrite(tail) {
            Some((len, old, new)) => {
                out.push_str(new);
                rest = &tail[len..];
                changed = true;
                if let Some(seen) = seen.as_deref_mut() {
                    seen.insert(old);
                }
            }
            None => {
                out.push_str("http");
                rest = &tail[4..];
            }
        }
    }
    out.push_str(rest);
    changed.then_some(out)
}

/// `text` with every retired-namespace occurrence rewritten, or `None` when it
/// holds none.
pub fn rewrite_text(text: &str) -> Option<String> {
    rewrite_traced(text, None)
}
