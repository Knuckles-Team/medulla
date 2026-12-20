//! One-shot data migration of every retired ontology namespace (medulla rename,
//! 2026-10-30; single organization ontology base, 2026-11-12): every stored IRI
//! under a retired namespace in [`NAMESPACE_REWRITES`] is rewritten to its
//! replacement under the one ontology base, and every retired class IRI in
//! [`RETIRED_TERMS`] (a renamed or merged class under that base) is rewritten to
//! the class that replaces it.
//!
//! Stored node ids, edge endpoints and every MessagePack string inside node and
//! edge properties are rewritten. The pass runs after the listeners bind, as
//! part of post-bind maintenance, and writes through the ordinary mutation
//! gateway as the deployment's one System identity, the identity the
//! isolation layer bootstraps for the engine core (MEDULLA-PLACEMENT-R790.3, the
//! Namespace-migration row): every rewrite is durable, ledgered and
//! replicated like any caller's write, with no storage bypass. It is
//! idempotent: a graph holding no retired IRI plans no writes, so after the
//! first successful pass every later start is a read-only scan. The pass
//! report names every retired namespace it found and rewrote.
//!
//! medulla-rename-codemod: keep-old-names (this module must name the retired
//! namespaces; the rename codemod skips files carrying this marker).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_protocol_types::protocol::Method;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

const MIGRATION_SERVICE: &str = "namespace-migration";

/// The scope set the migration's row needs: read and write on the graph it
/// rewrites, and nothing else.
const MIGRATION_SCOPES: &[&str] = &["kg:read", "kg:write"];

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

/// Host fragments every entry of [`NAMESPACE_REWRITES`] contains; a quick filter.
const RETIRED_MARKERS: [&str; 7] = [
    "knuckles.team/",
    "medulla/owl#",
    "epistemic-graph/owl#",
    "agent-utilities.dev/ontology",
    "example.invalid/ontology/",
    "knuckles-team.github.io/agent-connector-sdk/",
    "knuckles-team.github.io/scion-sdk/",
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
fn may_hold_retired(text: &[u8]) -> bool {
    let holds = |needle: &str| {
        text.windows(needle.len())
            .any(|window| window == needle.as_bytes())
    };
    RETIRED_MARKERS.iter().any(|marker| holds(marker))
        || RETIRED_TERMS.iter().any(|(old, _)| holds(old))
}

/// Rewrite `text` until it holds no retired IRI: a retired-namespace IRI whose
/// replacement is itself a retired class IRI is rewritten twice. Replacements
/// never hold a retired IRI, so the second pass is the last.
fn rewrite_traced(text: &str, mut seen: Option<&mut BTreeSet<&'static str>>) -> Option<String> {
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

fn holds_retired(bytes: &[u8]) -> bool {
    may_hold_retired(bytes)
}

/// Every retired namespace or term (as spelled in [`NAMESPACE_REWRITES`] and
/// [`RETIRED_TERMS`]) that `bytes` still holds.
fn namespaces_in(bytes: &[u8], seen: &mut BTreeSet<&'static str>) {
    if !holds_retired(bytes) {
        return;
    }
    let text = String::from_utf8_lossy(bytes);
    let _ = rewrite_traced(&text, Some(seen));
}

/// A MessagePack document with every string value (map keys included)
/// rewritten, or `None` when it holds no retired IRI. Every other value is
/// copied byte for byte; a malformed document is an error, never truncated.
pub fn rewrite_msgpack(bytes: &[u8]) -> Result<Option<Vec<u8>>, String> {
    if !holds_retired(bytes) {
        return Ok(None);
    }
    let mut out = Vec::with_capacity(bytes.len() + 16);
    let mut cursor = 0usize;
    let mut changed = false;
    walk(bytes, &mut cursor, &mut out, &mut changed, 0)?;
    if cursor != bytes.len() {
        return Err(format!(
            "trailing bytes after MessagePack value at {cursor}"
        ));
    }
    Ok(changed.then_some(out))
}

const MAX_DEPTH: usize = 512;

fn take<'a>(bytes: &'a [u8], cursor: &mut usize, n: usize) -> Result<&'a [u8], String> {
    let end = cursor
        .checked_add(n)
        .filter(|end| *end <= bytes.len())
        .ok_or_else(|| format!("truncated MessagePack value at {cursor}"))?;
    let slice = &bytes[*cursor..end];
    *cursor = end;
    Ok(slice)
}

fn be_len(raw: &[u8]) -> usize {
    raw.iter()
        .fold(0usize, |acc, byte| (acc << 8) | usize::from(*byte))
}

fn write_str(out: &mut Vec<u8>, text: &str) {
    let len = text.len();
    if len < 32 {
        out.push(0xa0 | len as u8);
    } else if len <= u8::MAX as usize {
        out.extend_from_slice(&[0xd9, len as u8]);
    } else if len <= u16::MAX as usize {
        out.push(0xda);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0xdb);
        out.extend_from_slice(&(len as u32).to_be_bytes());
    }
    out.extend_from_slice(text.as_bytes());
}

fn walk(
    bytes: &[u8],
    cursor: &mut usize,
    out: &mut Vec<u8>,
    changed: &mut bool,
    depth: usize,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err("MessagePack nesting too deep".into());
    }
    let start = *cursor;
    let marker = take(bytes, cursor, 1)?[0];
    // (header bytes after the marker, payload bytes, child values)
    let (header, payload, children): (usize, usize, usize) = match marker {
        0x00..=0x7f | 0xe0..=0xff | 0xc0 | 0xc2 | 0xc3 => (0, 0, 0),
        0x80..=0x8f => (0, 0, 2 * usize::from(marker & 0x0f)),
        0x90..=0x9f => (0, 0, usize::from(marker & 0x0f)),
        0xa0..=0xbf | 0xd9 | 0xda | 0xdb => {
            let len = match marker {
                0xd9 => be_len(take(bytes, cursor, 1)?),
                0xda => be_len(take(bytes, cursor, 2)?),
                0xdb => be_len(take(bytes, cursor, 4)?),
                _ => usize::from(marker & 0x1f),
            };
            let raw = take(bytes, cursor, len)?;
            match std::str::from_utf8(raw).ok().and_then(rewrite_text) {
                Some(text) => {
                    *changed = true;
                    write_str(out, &text);
                }
                None => out.extend_from_slice(&bytes[start..*cursor]),
            }
            return Ok(());
        }
        0xc4 => (1, be_len(bytes.get(*cursor..*cursor + 1).unwrap_or(&[])), 0),
        0xc5 => (2, be_len(bytes.get(*cursor..*cursor + 2).unwrap_or(&[])), 0),
        0xc6 => (4, be_len(bytes.get(*cursor..*cursor + 4).unwrap_or(&[])), 0),
        0xc7 => (
            1,
            be_len(bytes.get(*cursor..*cursor + 1).unwrap_or(&[])) + 1,
            0,
        ),
        0xc8 => (
            2,
            be_len(bytes.get(*cursor..*cursor + 2).unwrap_or(&[])) + 1,
            0,
        ),
        0xc9 => (
            4,
            be_len(bytes.get(*cursor..*cursor + 4).unwrap_or(&[])) + 1,
            0,
        ),
        0xca => (0, 4, 0),
        0xcb => (0, 8, 0),
        0xcc | 0xd0 => (0, 1, 0),
        0xcd | 0xd1 => (0, 2, 0),
        0xce | 0xd2 => (0, 4, 0),
        0xcf | 0xd3 => (0, 8, 0),
        0xd4 => (0, 2, 0),
        0xd5 => (0, 3, 0),
        0xd6 => (0, 5, 0),
        0xd7 => (0, 9, 0),
        0xd8 => (0, 17, 0),
        0xdc => (2, 0, be_len(bytes.get(*cursor..*cursor + 2).unwrap_or(&[]))),
        0xdd => (4, 0, be_len(bytes.get(*cursor..*cursor + 4).unwrap_or(&[]))),
        0xde => (
            2,
            0,
            2 * be_len(bytes.get(*cursor..*cursor + 2).unwrap_or(&[])),
        ),
        0xdf => (
            4,
            0,
            2 * be_len(bytes.get(*cursor..*cursor + 4).unwrap_or(&[])),
        ),
        0xc1 => return Err(format!("invalid MessagePack marker 0xc1 at {start}")),
    };
    take(bytes, cursor, header + payload)?;
    out.extend_from_slice(&bytes[start..*cursor]);
    for _ in 0..children {
        walk(bytes, cursor, out, changed, depth + 1)?;
    }
    Ok(())
}

/// What one graph's pass writes, and what it leaves as stored.
#[derive(Debug, Default)]
pub struct GraphPlan {
    /// The writes, in apply order.
    pub writes: Vec<Method>,
    /// Relationships whose endpoints stay and whose own properties hold a retired
    /// address; they are kept as stored.
    pub kept_in_place: usize,
}

/// The writes that move one graph's nodes and edges off the retired namespace, in
/// apply order. Everything that adds comes first: the renamed nodes (and the nodes
/// whose properties hold a retired IRI), then the edges re-pointed at the renamed
/// endpoints. Only after those come the removals: the old edges, then the old nodes.
/// The pass submits the writes one at a time and stops at the first refusal, so a
/// refusal or a crash before the removals leaves at most both copies, never a loss,
/// and the next pass plans from the stored state: a rewritten node or edge that is
/// already there (same content) is not added again, and one that is there with
/// different content is kept as it is and counted in a warning.
///
/// An edge whose endpoints stay put and whose own properties hold a retired IRI is the
/// one thing the plan does not rewrite: the pair cannot hold the old and the new copy at
/// once (`RemoveEdge` drops every parallel edge of the pair), so rewriting it would open a
/// window in which a crash loses the edge. Whatever cannot be rewritten without a window
/// of loss is kept as stored and counted in [`GraphPlan::kept_in_place`]. The writes are
/// empty when nothing else is stored under the retired namespace.
pub fn plan_graph(
    nodes: &[(String, Vec<u8>)],
    edges: &[(String, String, Vec<u8>)],
) -> Result<GraphPlan, String> {
    let stored_nodes: BTreeMap<&str, &[u8]> = nodes
        .iter()
        .map(|(id, properties)| (id.as_str(), properties.as_slice()))
        .collect();
    let mut stored_edges: BTreeMap<(&str, &str), Vec<&[u8]>> = BTreeMap::new();
    for (source, target, properties) in edges {
        stored_edges
            .entry((source.as_str(), target.as_str()))
            .or_default()
            .push(properties.as_slice());
    }
    let mut kept_different = 0_usize;
    let mut renamed: BTreeMap<&str, String> = BTreeMap::new();
    let mut node_adds = Vec::new();
    let mut node_removals = Vec::new();
    for (node_id, properties) in nodes {
        let new_id = rewrite_text(node_id);
        let new_props =
            rewrite_msgpack(properties).map_err(|error| format!("node {node_id}: {error}"))?;
        if new_id.is_none() && new_props.is_none() {
            continue;
        }
        let properties_msgpack = new_props.unwrap_or_else(|| properties.clone());
        let Some(new_id) = new_id else {
            node_adds.push(Method::AddNode {
                node_id: node_id.clone(),
                properties_msgpack,
            });
            continue;
        };
        match stored_nodes.get(new_id.as_str()) {
            Some(existing) if **existing == properties_msgpack[..] => {}
            Some(_) => kept_different += 1,
            None => node_adds.push(Method::AddNode {
                node_id: new_id.clone(),
                properties_msgpack,
            }),
        }
        renamed.insert(node_id.as_str(), new_id);
        node_removals.push(Method::RemoveNode {
            node_id: node_id.clone(),
        });
    }
    let endpoint = |id: &String| -> String {
        renamed
            .get(id.as_str())
            .cloned()
            .or_else(|| rewrite_text(id))
            .unwrap_or_else(|| id.clone())
    };
    let mut edge_adds = Vec::new();
    let mut moved_pairs: BTreeSet<(&str, &str)> = BTreeSet::new();
    let mut kept_in_place = 0_usize;
    for (source, target, properties) in edges {
        let (new_source, new_target) = (endpoint(source), endpoint(target));
        let moved = new_source != *source || new_target != *target;
        if !moved && !holds_retired(properties) {
            continue;
        }
        if !moved {
            kept_in_place += 1;
            continue;
        }
        let properties_msgpack = rewrite_msgpack(properties)
            .map_err(|error| format!("edge {source}->{target}: {error}"))?
            .unwrap_or_else(|| properties.clone());
        moved_pairs.insert((source.as_str(), target.as_str()));
        let there = stored_edges.get(&(new_source.as_str(), new_target.as_str()));
        match there {
            Some(existing)
                if existing
                    .iter()
                    .any(|stored| **stored == properties_msgpack[..]) => {}
            Some(_) => kept_different += 1,
            None => edge_adds.push(Method::AddEdge {
                source_id: new_source,
                target_id: new_target,
                properties_msgpack,
            }),
        }
    }
    if kept_different > 0 {
        tracing::warn!(
            kept_different,
            "namespace migration kept rewritten nodes or edges that already existed with different content"
        );
    }
    let mut writes = node_adds;
    writes.extend(edge_adds);
    writes.extend(
        moved_pairs
            .iter()
            .map(|(source, target)| Method::RemoveEdge {
                source_id: (*source).to_string(),
                target_id: (*target).to_string(),
                relationship: None,
            }),
    );
    writes.extend(node_removals);
    Ok(GraphPlan {
        writes,
        kept_in_place,
    })
}

/// The name the migration registers under in the task registry (MEDULLA-OBSERVE-R003.5).
pub const TASK_NAME: &str = "namespace-migration";

/// The code a refusal carries when its text names no declared code.
pub const MIGRATION_REFUSED: &str = "MIGRATION_REFUSED";

/// Run the migration over every registered graph as a background task registered as
/// `namespace-migration`; its cursor is the graph being visited (MEDULLA-OBSERVE-R003.5). The
/// task ends `Failed` with the code `MIGRATION_REFUSED` when any graph was refused.
pub fn spawn(state: Arc<RwLock<ServerState>>) {
    medulla_observe::spawn::spawn(
        medulla_observe::registry::tasks::TaskSpec {
            name: TASK_NAME.to_string(),
            owner: "h-admin".to_string(),
            kind: medulla_observe::registry::tasks::TaskKind::Migration,
        },
        async move {
            let started = std::time::Instant::now();
            let report = run(&state).await;
            // The pass always logs one summary, also when it wrote nothing.
            tracing::info!(
                graphs = report.graphs,
                writes = report.writes,
                refusals = report.refusals.len(),
                kept_in_place = report.kept_in_place,
                namespaces = ?report.namespaces,
                "post-bind maintenance: ontology namespace migration finished in {:.3}s \
                 (retired namespaces rewritten onto the one ontology base)",
                started.elapsed().as_secs_f64()
            );
            if report.kept_in_place > 0 {
                tracing::info!(
                    "{} relationships keep a retired address in their properties; nothing was lost",
                    report.kept_in_place
                );
            }
            for refusal in &report.refusals {
                tracing::warn!(
                    graph = %refusal.graph,
                    code = %refusal.code,
                    detail = %refusal.detail,
                    "ontology namespace migration refused"
                );
            }
            if report.refusals.is_empty() {
                Ok(())
            } else {
                Err(format!(
                    "{MIGRATION_REFUSED}: {} graph(s) refused",
                    report.refusals.len()
                ))
            }
        },
    );
}

/// One graph the pass refused, with the typed code of its refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationRefusal {
    /// The graph that was refused.
    pub graph: String,
    /// The declared code of the refusal, or [`MIGRATION_REFUSED`] when the text names none.
    pub code: String,
    /// The refusal's text; it names the cause and never holds graph content.
    pub detail: String,
}

/// What one migration pass did.
#[derive(Debug, Default)]
pub struct MigrationReport {
    /// Graphs the pass visited.
    pub graphs: usize,
    /// Writes the pass submitted.
    pub writes: usize,
    /// Relationships that keep a retired address in their own properties because they
    /// cannot be rewritten without a window of loss; nothing was lost.
    pub kept_in_place: usize,
    /// The graphs the pass refused, in the order it met them.
    pub refusals: Vec<MigrationRefusal>,
    /// Every retired namespace found stored and rewritten, in the spelling of
    /// [`NAMESPACE_REWRITES`].
    pub namespaces: BTreeSet<&'static str>,
}

/// The typed code a refusal text starts with, or [`MIGRATION_REFUSED`].
fn refusal_code(text: &str) -> String {
    use medulla_observe::spawn::FailureCode;
    match text.to_string().failure_code().as_str() {
        "INTERNAL" => MIGRATION_REFUSED.to_string(),
        code => code.to_string(),
    }
}

/// Run one migration pass over every registered graph. Each graph records one startup step
/// (`namespace_migration`, with the graph) whose outcome is `Ok`, `Skipped` when it held no
/// retired namespace, or `Refused(code)`; each graph is `Migrating` while it is visited, and a
/// refused graph is `Degraded` with the reason `MIGRATION_REFUSED` (MEDULLA-OBSERVE-R008.3).
pub async fn run(state: &Arc<RwLock<ServerState>>) -> MigrationReport {
    use medulla_observe::machine::readiness::{DegradeReason, ReadinessEvent};
    let mut report = MigrationReport::default();
    let graphs = state.read().await.registry.list();
    for (graph, _) in graphs {
        report.graphs += 1;
        medulla_observe::spawn::progress(
            medulla_observe::registry::tasks::ProgressCursor::opaque(graph.clone()),
            report.graphs as u64,
        );
        let step = medulla_observe::startup().step("namespace_migration", &graph);
        // A graph that is still opening is migrating while the pass visits it; a graph in any
        // other state has no such edge and the refusal is the machine's answer.
        let _ = medulla_observe::readiness().apply(&graph, ReadinessEvent::BeginMigrate, None);
        let writes_before = report.writes;
        let kept_before = report.kept_in_place;
        match migrate_graph(state, &graph, &mut report).await {
            Ok(()) if report.writes == writes_before && report.kept_in_place > kept_before => {
                step.skipped("relationships keep a retired address in their properties")
            }
            Ok(()) if report.writes == writes_before => step.skipped("no retired namespace stored"),
            Ok(()) => step.ok(),
            Err(error) => {
                let code = refusal_code(&error);
                step.refused(&code);
                let _ = medulla_observe::readiness().degrade(
                    &graph,
                    DegradeReason {
                        code: MIGRATION_REFUSED.to_string(),
                        task: Some(TASK_NAME.to_string()),
                        detail: format!("namespace migration refused ({code})"),
                    },
                );
                report.refusals.push(MigrationRefusal {
                    graph: graph.clone(),
                    code,
                    detail: error,
                });
            }
        }
    }
    report
}

async fn migrate_graph(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    report: &mut MigrationReport,
) -> Result<(), String> {
    // A lazily registered graph is opened by an ordinary read first.
    if !state.read().await.registry.is_resident(graph) {
        submit(state, graph, 0, Method::NodeIds).await?;
    }
    let core = {
        let state = state.read().await;
        let Some(entry) = state.registry.get(graph) else {
            return Ok(());
        };
        entry.core.clone()
    };
    // The scope version the plan is read at keys every write of the pass, so a retired
    // IRI that appears again later is planned, keyed and rewritten again.
    let plan_version = core.version();
    let (nodes, edges) = (core.get_nodes(), core.get_edges());
    let GraphPlan {
        writes,
        kept_in_place,
    } = plan_graph(&nodes, &edges)?;
    report.kept_in_place += kept_in_place;
    if !writes.is_empty() {
        for (id, properties) in &nodes {
            namespaces_in(id.as_bytes(), &mut report.namespaces);
            namespaces_in(properties, &mut report.namespaces);
        }
        for (source, target, properties) in &edges {
            namespaces_in(source.as_bytes(), &mut report.namespaces);
            namespaces_in(target.as_bytes(), &mut report.namespaces);
            namespaces_in(properties, &mut report.namespaces);
        }
    }
    for method in writes {
        submit(state, graph, plan_version, method).await?;
        report.writes += 1;
    }
    Ok(())
}

async fn submit(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    plan_version: u64,
    method: Method,
) -> Result<(), String> {
    let (anonymous, server, principal) = {
        let state = state.read().await;
        (
            state.local_anonymous,
            state.context.clone(),
            engine_principal(&state.isolation.system_agent_ids()),
        )
    };
    let key = operation_key(graph, plan_version, &method)?;
    let context = if anonymous {
        VerifiedRequestContext::anonymous_local(Some(key))
    } else {
        migration_context(&server, key, &principal?)?
    };
    let request = medulla_protocol_types::protocol::Request {
        id: 0,
        graph: graph.to_string(),
        auth_token: String::new(),
        agent_id: Some(context.agent_id().to_string()),
        method,
        trace_id: None,
    };
    let response =
        medulla_server_api::api::reentry::dispatch_verified_request(state, request, context).await;
    match response.refusal_text() {
        None => Ok(()),
        Some(refusal) => Err(refusal.to_string()),
    }
}

/// The idempotency key of one rewrite: the graph, the scope version the pass planned
/// at, and a digest of the rewrite itself.
/// A graph's pass submits several rewrites (remove an edge, remove a node, add the
/// renamed node, add the renamed edge); the kernel binds a key to exactly one
/// operation, so a key naming only the graph let the first rewrite commit and
/// refused the rest `IDEMPOTENCY_CONFLICT`, leaving the graph half rewritten. A key
/// derived from the rewrite's own content is unique per rewrite, and the plan version
/// keeps a retired IRI that appears again after a finished pass from being answered as
/// a replay of the earlier rewrite and never written.
fn operation_key(graph: &str, plan_version: u64, method: &Method) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let body = serde_json::to_vec(method).map_err(|error| {
        format!("{MIGRATION_REFUSED}: a planned rewrite does not encode: {error}")
    })?;
    Ok(format!(
        "{MIGRATION_SERVICE}:{graph}:{plan_version}:{}",
        hex::encode(Sha256::digest(&body))
    ))
}

/// The System identity the migration acts as: the deployment's one registered
/// System identity (MEDULLA-IDENTITY-R760.1: the bootstrap creates exactly one, under a
/// name of the deployment's choosing), so the isolation layer resolves it like any
/// caller's. Zero System identities (the policy awaits its bootstrap) or more than one
/// (a policy the rule forbids) refuse the pass with a message naming the count; the
/// migration never picks one of several, and never invents a principal the policy has
/// not seen.
fn engine_principal(system_agent_ids: &[String]) -> Result<String, String> {
    match system_agent_ids {
        [only] => Ok(only.clone()),
        [] => Err(format!(
            "{MIGRATION_REFUSED}: the identity policy holds no System identity; \
             the namespace migration runs once it is bootstrapped"
        )),
        several => Err(format!(
            "{MIGRATION_REFUSED}: the identity policy holds {} System identities, \
             and the namespace migration acts as exactly one",
            several.len()
        )),
    }
}

/// The context one migration graph's rewrites commit under
/// (MEDULLA-PLACEMENT-R790.3, the Namespace-migration row): the migration acts
/// as `principal`, the deployment's one System identity (see [`engine_principal`]),
/// holding exactly [`MIGRATION_SCOPES`]. The claims are hand-minted from the
/// deployment's own policy — the shape [`VerifiedRequestContext::anonymous_local`]
/// uses for the engine's own work — never a fixed service actor: the migration is
/// the engine rewriting its own stored namespaces. Each dispatch gets a fresh
/// nonce and the rewrite's own operation key (see [`operation_key`]); every
/// rewrite is an idempotent IRI substitution, so a re-delivered pass converges on
/// the same graph instead of writing twice.
fn migration_context(
    server: &medulla_server_api_knob_config::server_context::ServerContext,
    key: String,
    principal: &str,
) -> Result<VerifiedRequestContext, String> {
    let policy = server.request_policy()?;
    let principal = principal.to_string();
    Ok(VerifiedRequestContext::from_verified_claims_with_nonce(
        medulla_identity_core_types::acl::RequestContextClaims {
            principal: principal.clone(),
            tenant: policy.expected_tenant.clone(),
            audience: policy.expected_audience.clone(),
            agent_id: principal,
            roles: vec!["system".to_string()],
            scopes: MIGRATION_SCOPES
                .iter()
                .map(|scope| (*scope).to_string())
                .collect(),
            policy_version: policy.expected_policy_version.clone(),
            delegation: Vec::new(),
            node: None,
            priority: None,
            delegation_id: None,
        },
        key,
        Some(medulla_types_contract::contract::Nonce::minted()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(value: &serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(value).unwrap()
    }

    fn decode(bytes: &[u8]) -> serde_json::Value {
        rmp_serde::from_slice(bytes).unwrap()
    }

    #[test]
    fn msgpack_strings_are_rewritten_and_everything_else_is_kept() {
        let long_tail = "x".repeat(300);
        let value = serde_json::json!({
            "type": "http://epistemic-graph/owl#Agent",
            "n": 7, "f": 1.5, "ok": true, "none": null,
            "list": ["http://epistemic-graph/owl#a", "keep", -3],
            "nested": {"http://epistemic-graph/owl#key": format!("http://epistemic-graph/owl#{long_tail}")},
        });
        let rewritten = rewrite_msgpack(&props(&value)).unwrap().expect("changed");
        let text = serde_json::to_string(&decode(&rewritten)).unwrap();
        assert!(!text.contains("epistemic-graph/owl#"));
        let expected = serde_json::from_str::<serde_json::Value>(
            &serde_json::to_string(&value).unwrap().replace(
                "http://epistemic-graph/owl#",
                medulla_types::ontology_iri!("reasoning#"),
            ),
        )
        .unwrap();
        assert_eq!(decode(&rewritten), expected);
        // Idempotent: the rewritten document holds nothing to migrate.
        assert_eq!(rewrite_msgpack(&rewritten).unwrap(), None);
    }

    #[test]
    fn malformed_msgpack_is_refused_not_truncated() {
        // The retired IRI stays whole; the cut removes the trailing value, so the
        // document still looks migratable but its last map entry is missing.
        let mut bytes = props(&serde_json::json!({"t": "http://epistemic-graph/owl#A", "n": 1}));
        bytes.truncate(bytes.len() - 1);
        assert!(rewrite_msgpack(&bytes).is_err());
    }

    #[test]
    fn plan_renames_nodes_and_rewires_their_edges() {
        let old = "http://epistemic-graph/owl#Agent".to_string();
        let new = medulla_types::ontology_iri!("reasoning#Agent").to_string();
        let nodes = vec![
            (old.clone(), props(&serde_json::json!({"label": "Agent"}))),
            (
                "plain".to_string(),
                props(&serde_json::json!({"type": old.clone()})),
            ),
            (
                "untouched".to_string(),
                props(&serde_json::json!({"type": "Thing"})),
            ),
        ];
        let edges = vec![
            (
                "plain".to_string(),
                old.clone(),
                props(&serde_json::json!({"rel": "is"})),
            ),
            (
                "untouched".to_string(),
                "plain".to_string(),
                props(&serde_json::json!({})),
            ),
        ];
        let writes = plan_graph(&nodes, &edges).unwrap().writes;
        let names: Vec<&'static str> = writes.iter().map(|m| m.into()).collect();
        // Adds first (the renamed node, the node holding a retired IRI, the re-pointed
        // edge), removals last (the old edge, then the old node).
        assert_eq!(
            names,
            ["AddNode", "AddNode", "AddEdge", "RemoveEdge", "RemoveNode"]
        );
        match &writes[0] {
            Method::AddNode { node_id, .. } => assert_eq!(node_id, &new),
            other => panic!("unexpected {other:?}"),
        }
        match &writes[1] {
            Method::AddNode {
                node_id,
                properties_msgpack,
            } => {
                assert_eq!(node_id, "plain");
                assert_eq!(decode(properties_msgpack)["type"], serde_json::json!(new));
            }
            other => panic!("unexpected {other:?}"),
        }
        match &writes[2] {
            Method::AddEdge {
                source_id,
                target_id,
                ..
            } => {
                assert_eq!(
                    (source_id.as_str(), target_id.as_str()),
                    ("plain", new.as_str())
                );
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    type Nodes = Vec<(String, Vec<u8>)>;
    type Edges = Vec<(String, String, Vec<u8>)>;

    /// A stored graph after one write, as the engine applies it: `AddNode` upserts,
    /// `RemoveNode` drops the node and its edges, `AddEdge` appends a parallel edge and
    /// `RemoveEdge` drops every edge of the pair.
    fn apply(nodes: &mut Nodes, edges: &mut Edges, write: &Method) {
        match write {
            Method::AddNode {
                node_id,
                properties_msgpack,
            } => {
                nodes.retain(|(id, _)| id != node_id);
                nodes.push((node_id.clone(), properties_msgpack.clone()));
            }
            Method::RemoveNode { node_id } => {
                nodes.retain(|(id, _)| id != node_id);
                edges.retain(|(source, target, _)| source != node_id && target != node_id);
            }
            Method::AddEdge {
                source_id,
                target_id,
                properties_msgpack,
            } => edges.push((
                source_id.clone(),
                target_id.clone(),
                properties_msgpack.clone(),
            )),
            Method::RemoveEdge {
                source_id,
                target_id,
                ..
            } => edges.retain(|(source, target, _)| source != source_id || target != target_id),
            other => panic!("the plan never writes {other:?}"),
        }
    }

    /// The graph the crash tests migrate: a retired-IRI node with an edge to a plain
    /// node whose properties hold a retired IRI, and an edge that needs nothing.
    fn crash_graph() -> (Nodes, Edges, String) {
        let old = "http://epistemic-graph/owl#Agent".to_string();
        let new = medulla_types::ontology_iri!("reasoning#Agent").to_string();
        let nodes = vec![
            (old.clone(), props(&serde_json::json!({"label": "Agent"}))),
            (
                "plain".to_string(),
                props(&serde_json::json!({"type": old.clone()})),
            ),
            ("untouched".to_string(), props(&serde_json::json!({"n": 1}))),
        ];
        let edges = vec![
            (
                "plain".to_string(),
                old,
                props(&serde_json::json!({"rel": "is"})),
            ),
            (
                "untouched".to_string(),
                "plain".to_string(),
                props(&serde_json::json!({})),
            ),
        ];
        (nodes, edges, new)
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn every_add_comes_before_the_first_removal() {
        let (nodes, edges, _) = crash_graph();
        let writes = plan_graph(&nodes, &edges).unwrap().writes;
        let first_removal = writes
            .iter()
            .position(|write| {
                matches!(write, Method::RemoveEdge { .. } | Method::RemoveNode { .. })
            })
            .expect("the plan removes the old copies");
        // A refusal at any write before the first removal stops the pass with no
        // removal submitted: only adds were applied, so nothing is lost.
        for stop in 0..=first_removal {
            assert!(
                writes[..stop]
                    .iter()
                    .all(|write| matches!(write, Method::AddNode { .. } | Method::AddEdge { .. })),
                "a removal before write {stop}"
            );
        }
        assert!(writes[first_removal..]
            .iter()
            .all(|write| matches!(write, Method::RemoveEdge { .. } | Method::RemoveNode { .. })));
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn a_crash_after_any_write_is_finished_by_the_next_pass_without_loss_or_duplicates() {
        let (start_nodes, start_edges, new) = crash_graph();
        let full = plan_graph(&start_nodes, &start_edges).unwrap().writes;
        for crash_after in 0..=full.len() {
            let (mut nodes, mut edges) = (start_nodes.clone(), start_edges.clone());
            for write in &full[..crash_after] {
                apply(&mut nodes, &mut edges, write);
            }
            // The next pass plans from the stored state and finishes the rewrite.
            for write in plan_graph(&nodes, &edges).unwrap().writes {
                apply(&mut nodes, &mut edges, &write);
            }
            let ids: BTreeSet<&str> = nodes.iter().map(|(id, _)| id.as_str()).collect();
            assert_eq!(
                ids,
                BTreeSet::from([new.as_str(), "plain", "untouched"]),
                "after a crash after write {crash_after}"
            );
            let pairs: Vec<(&str, &str)> = edges
                .iter()
                .map(|(source, target, _)| (source.as_str(), target.as_str()))
                .collect();
            assert_eq!(pairs.len(), 2, "after a crash after write {crash_after}");
            assert!(pairs.contains(&("plain", new.as_str())), "{crash_after}");
            assert!(pairs.contains(&("untouched", "plain")), "{crash_after}");
            // The second pass has nothing left to do.
            assert!(plan_graph(&nodes, &edges).unwrap().writes.is_empty());
        }
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn a_rewritten_node_that_already_exists_with_other_content_is_kept() {
        let old = "http://epistemic-graph/owl#Agent".to_string();
        let new = medulla_types::ontology_iri!("reasoning#Agent").to_string();
        let nodes = vec![
            (old.clone(), props(&serde_json::json!({"label": "old"}))),
            (new.clone(), props(&serde_json::json!({"label": "newer"}))),
        ];
        let writes = plan_graph(&nodes, &[]).unwrap().writes;
        let names: Vec<&'static str> = writes.iter().map(|m| m.into()).collect();
        // The existing node under the new id is not overwritten; only the old copy goes.
        assert_eq!(names, ["RemoveNode"]);
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn an_edge_whose_endpoints_stay_is_kept_as_stored_and_counted() {
        let old = "http://epistemic-graph/owl#Agent".to_string();
        let nodes = vec![
            ("a".to_string(), props(&serde_json::json!({}))),
            ("b".to_string(), props(&serde_json::json!({}))),
        ];
        let edges = vec![(
            "a".to_string(),
            "b".to_string(),
            props(&serde_json::json!({"rel": old})),
        )];
        let plan = plan_graph(&nodes, &edges).unwrap();
        // Rewriting it would open a window in which a crash loses the edge, so the plan
        // writes nothing for it and reports it.
        assert!(plan.writes.is_empty());
        assert_eq!(plan.kept_in_place, 1);
    }

    #[test]
    fn operation_keys_differ_by_plan_version_and_by_rewrite() {
        let first = Method::RemoveNode {
            node_id: "a".to_string(),
        };
        let second = Method::RemoveNode {
            node_id: "b".to_string(),
        };
        let key = operation_key("g", 7, &first).unwrap();
        assert_eq!(key, operation_key("g", 7, &first).unwrap());
        assert_ne!(key, operation_key("g", 8, &first).unwrap());
        assert_ne!(key, operation_key("g", 7, &second).unwrap());
        assert!(key.starts_with("namespace-migration:g:7:"));
    }

    #[test]
    fn migrated_graph_plans_nothing() {
        let nodes = vec![(
            medulla_types::ontology_iri!("reasoning#Agent").to_string(),
            props(&serde_json::json!({"t": "x"})),
        )];
        assert!(plan_graph(&nodes, &[]).unwrap().writes.is_empty());
    }

    #[test]
    fn every_retired_namespace_maps_under_the_one_base() {
        let base = medulla_types::ontology_base::ONTOLOGY_BASE;
        for (old, new) in NAMESPACE_REWRITES {
            assert!(new.starts_with(base), "{old} -> {new}");
            assert!(!old.starts_with(base), "{old} is already under the base");
            let sample = if old.ends_with(['#', '/']) {
                format!("{old}X")
            } else {
                (*old).to_string()
            };
            let rewritten = rewrite_text(&sample).unwrap_or_else(|| panic!("{old} not rewritten"));
            assert!(rewritten.starts_with(base), "{old} -> {rewritten}");
            assert_eq!(rewrite_text(&rewritten), None, "{old} is not idempotent");
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R105.10.3
    #[test]
    fn every_retired_term_maps_to_a_live_term_under_the_one_base() {
        let base = medulla_types::ontology_base::ONTOLOGY_BASE;
        let olds: BTreeSet<&str> = RETIRED_TERMS.iter().map(|(old, _)| *old).collect();
        assert_eq!(
            olds.len(),
            RETIRED_TERMS.len(),
            "one entry per retired term"
        );
        for (old, new) in RETIRED_TERMS {
            assert!(
                old.starts_with(base) && new.starts_with(base),
                "{old} -> {new}"
            );
            assert!(!old.ends_with(['#', '/']), "{old} is a whole IRI");
            assert!(!olds.contains(new), "{new} is itself retired");
            assert_eq!(rewrite_text(old).as_deref(), Some(*new), "{old}");
            assert_eq!(rewrite_text(new), None, "{new} is not idempotent");
            // A longer live name that starts with the retired one is kept.
            assert_eq!(rewrite_text(&format!("{old}Shape")), None, "{old}Shape");
        }
        let tool = medulla_types::ontology_iri!("connector-pack#Tool");
        let surface = medulla_types::ontology_iri!("connector-pack#SurfaceTool");
        assert_eq!(
            rewrite_text(&format!("<{tool}> <{tool}>")).as_deref(),
            Some(format!("<{surface}> <{surface}>").as_str())
        );
        // A retired-namespace IRI whose rewrite is a retired term lands on the
        // live term in one call.
        assert_eq!(
            rewrite_text("http://knuckles.team/kg/connector-pack#Tool").as_deref(),
            Some(surface)
        );
        let mut seen = BTreeSet::new();
        namespaces_in(tool.as_bytes(), &mut seen);
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), [tool]);
    }

    #[test]
    fn rewrites_follow_the_published_map() {
        let cases = [
            ("http://knuckles.team/kg#Person", "core#Person"),
            ("http://knuckles.team/kg", "core"),
            (
                "http://knuckles.team/kg/infrastructure#Host",
                "core#Machine",
            ),
            ("http://knuckles.team/kg/commercial", "commercial"),
            (
                "http://knuckles.team/kg/arbora#CredentialLease",
                "admission#CredentialLease",
            ),
            (
                "http://knuckles.team/kg/artcraft/cadcraft#Part",
                "connector/cadcraft#Part",
            ),
            (
                "http://knuckles.team/kg/concept/AU/KG/memory",
                "concept#KG/memory",
            ),
            (
                "http://knuckles.team/kg/concept/EG/KG/memory",
                "concept#KG/memory",
            ),
            (
                "http://knuckles.team/kg/scheme/AU",
                "concept-scheme#governed-concepts",
            ),
            (
                "http://knuckles.team/kg/scheme/EG",
                "concept-scheme#governed-concepts",
            ),
            ("http://knuckles.team/kg/pillar/ORCH", "pillar#ORCH"),
            (
                "http://knuckles.team/xsrc#supplier-acme",
                "source-record#supplier-acme",
            ),
            ("http://knuckles.team/test/recorded#a", "test/recorded#a"),
            ("http://medulla/owl#confidence", "reasoning#confidence"),
            (
                "http://epistemic-graph/owl#confidence",
                "reasoning#confidence",
            ),
            (
                "http://agent-utilities.dev/ontology#HardwareNode",
                "core#Machine",
            ),
            (
                "https://agent-utilities.dev/ontology#PlatformService",
                "infrastructure#PlatformService",
            ),
            (
                "https://knuckles-team.github.io/scion-sdk/breaker#Open",
                "circuit-breaker#Open",
            ),
            (
                "https://knuckles-team.github.io/agent-connector-sdk/access#AccessContract",
                "access#AccessContract",
            ),
        ];
        for (old, new) in cases {
            assert_eq!(
                rewrite_text(old).as_deref(),
                Some(format!("{}{new}", medulla_types::ontology_base::ONTOLOGY_BASE).as_str()),
                "{old}"
            );
        }
        // A look-alike host is not a retired namespace.
        assert_eq!(rewrite_text("http://knuckles.team/kgx"), None);
        // Text around a retired IRI is kept.
        assert_eq!(
            rewrite_text("a <http://knuckles.team/kg#A> b").as_deref(),
            Some(
                format!(
                    "a <{}core#A> b",
                    medulla_types::ontology_base::ONTOLOGY_BASE
                )
                .as_str()
            )
        );
    }

    #[test]
    fn the_report_names_each_retired_namespace_it_rewrote() {
        let mut seen = BTreeSet::new();
        namespaces_in(b"http://medulla/owl#a http://knuckles.team/kg#b", &mut seen);
        assert_eq!(
            seen.into_iter().collect::<Vec<_>>(),
            ["http://knuckles.team/kg#", "http://medulla/owl#"]
        );
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn the_migration_acts_as_the_one_system_identity_and_refuses_any_other_count() {
        let one = vec!["service:operator".to_string()];
        assert_eq!(super::engine_principal(&one).unwrap(), "service:operator");
        let none = super::engine_principal(&[]).unwrap_err();
        assert!(none.starts_with("MIGRATION_REFUSED: "), "{none}");
        assert!(none.contains("no System identity"), "{none}");
        let two = vec!["a".to_string(), "b".to_string()];
        let several = super::engine_principal(&two).unwrap_err();
        assert!(several.starts_with("MIGRATION_REFUSED: "), "{several}");
        assert!(several.contains("2 System identities"), "{several}");
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[cfg(feature = "test-support")]
    #[test]
    fn the_migration_runs_as_the_system_identity_with_its_rows_scope_set() {
        // The registry is the classification table's Namespace-migration row.
        assert_eq!(super::MIGRATION_SCOPES, &["kg:read", "kg:write"]);

        // The mint gives the engine its one System identity: principal and
        // agent id both the System identity, the deployment's own tenant, the row's
        // scope set, no delegation, no acting host, and the operation key the
        // caller derived for the rewrite.
        let server = medulla_server_api_knob_config::server_context::ServerContext::fixture();
        let policy = server.request_policy().expect("the fixture policy");
        let context = super::migration_context(
            &server,
            "namespace-migration:tenant-graph:d1".to_string(),
            "service:operator",
        )
        .expect("the mint");
        assert!(context.is_authenticated());
        assert_eq!(context.principal(), "service:operator");
        assert_eq!(context.agent_id(), "service:operator");
        assert_eq!(context.tenant(), policy.expected_tenant);
        assert_eq!(context.claims().scopes, vec!["kg:read", "kg:write"]);
        assert!(context.claims().delegation.is_empty());
        assert!(context.acting_host().is_none());
        assert_eq!(
            context.idempotency_key(),
            "namespace-migration:tenant-graph:d1"
        );
    }
}
