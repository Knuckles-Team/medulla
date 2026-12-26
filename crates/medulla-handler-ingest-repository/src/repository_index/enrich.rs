//! MEDULLA-REPO-INGEST-R600.3 — post-commit code enrichment of a scoped
//! `IndexRepository` batch.
//!
//! The index commit carries ONE durable follow-on work item: an outbox intent
//! on [`TOPIC`] whose payload is only the index digest and its scope. It is
//! part of the index envelope's own batch, so it becomes claimable exactly
//! when the index commits and is never lost between the two; the index
//! response never waits for it. The in-process consumer ([`spawn`]) claims
//! the item through the durable outbox claim path, reads the committed index
//! envelope by digest, rebuilds [`EnrichInput`] from the committed rows (the
//! symbols, their call edges, the R011 communities computed over that call
//! graph by the shared detector, and the R801 package and layer facts), runs
//! [`medulla_enrich::code::enrich_repository`] under
//! `SchedulerConfig.enrich_timeout_ms`, and commits the output as the second
//! envelope `repository-enrich:<digest>` through the public envelope
//! authority. The envelope id is the index digest, so a replayed claim
//! replays the same envelope instead of committing twice. Hooks of R601.3,
//! R602.3 and R603.3 attach inside [`run_after_commit`].

pub mod fingerprint;
pub mod hooks;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use medulla_enrich::code::{
    CodeEntity, CodeKind, EdgeRelation, EnrichInput, EnrichOutput, EnrichRunReport, EnrichmentEdge,
    Rung, StructuralFacts, TestQualityThresholds,
};
use medulla_enrich::history::HistoryConfig;
use medulla_enrich::Id;
use medulla_mutation_types::mutation_scope::MutationOutboxIntent;
use medulla_protocol_types::change_envelope::ChangeEnvelope;
use medulla_protocol_types::protocol::Method;
use serde::{Deserialize, Serialize};

use super::ecosystem::{DEPENDS_ON_PACKAGE, IN_LAYER, LAYER_TYPE, PACKAGE_TYPE};
use super::IndexWriteSet;
use crate::ingestion_rung::{outranked, rung_label, PRODUCING_RUNG};
use medulla_decision_outcome_types::decision::ingestion_ladder::ProvenanceRung;

/// The rung community-derived feature facts are produced under.
const FEATURE_RUNG: ProvenanceRung = ProvenanceRung::StatisticalOrCommunity;
/// The rung structurally detected design-pattern facts are produced under.
const PATTERN_RUNG: ProvenanceRung = ProvenanceRung::SymbolResolution;

/// The second envelope's id prefix: `repository-enrich:<index digest>`.
pub const ENVELOPE_PREFIX: &str = "repository-enrich:";
/// The outbox topic of the follow-on work item.
pub const TOPIC: &str = medulla_protocol_types::mutation_batch::REPOSITORY_ENRICH_CODE_TOPIC;
/// The durable consumer that claims the follow-on work item.
pub const CONSUMER: &str = "repository-enrich-code-v1";
/// The enrichment service's name: the acting host of the originator mints the
/// consumer issues, and the first delegation link of those mints
/// (MEDULLA-PLACEMENT-R790.3). The consumer commits as the work item's
/// originator, never as a service actor.
pub const SERVICE: &str = "repository-enrich-code-v1";
/// Node type of one enrichment run (one per index envelope).
pub const RUN_TYPE: &str = "RepositoryEnrichmentRun";
/// Node type of one feature (one call-graph community).
pub const FEATURE_TYPE: &str = "CodeFeature";
/// Node type of one design pattern.
pub const PATTERN_TYPE: &str = "DesignPattern";
const INDEX_PREFIX: &str = "repository-index:";
const FOLLOW_ON_SCHEMA: u16 = 1;
const MAX_FOLLOW_ON_BYTES: usize = 16 * 1024;

/// The scope a follow-on work item enriches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowOnScope {
    pub tenant: String,
    pub graph: String,
    pub repository_id: String,
}

/// The follow-on work item: the index digest, its scope, and the originator
/// the index commit ran under. The originator is action provenance the
/// consumer mints under (MEDULLA-PLACEMENT-R790.3): the follow-on commits as
/// the principal that ran the index, never as a service actor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowOn {
    pub schema_version: u16,
    pub index_digest: String,
    pub scope: FollowOnScope,
    /// The principal that ran the `IndexRepository` this item enriches.
    /// `default` so a row written before the field existed decodes (and is
    /// then refused by [`decode_follow_on`]) instead of corrupting the stream.
    #[serde(default)]
    pub originator: String,
}

impl FollowOn {
    /// The committed index envelope this item enriches.
    pub fn index_envelope_id(&self) -> String {
        format!("{INDEX_PREFIX}{}", self.index_digest)
    }

    /// The enrichment run node of this item.
    pub fn run_id(&self) -> String {
        format!("repository-enrich-run:{}", self.index_digest)
    }

    /// The enrichment envelope this item commits.
    pub fn enrich_envelope_id(&self) -> String {
        format!("{ENVELOPE_PREFIX}{}", self.index_digest)
    }
}

fn digest_of(index_envelope_id: &str) -> Result<&str, String> {
    index_envelope_id
        .strip_prefix(INDEX_PREFIX)
        .filter(|digest| {
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
        .ok_or_else(|| "CONFLICT: repository enrichment needs a repository-index envelope".into())
}

/// The follow-on work item the index commit carries in its own outbox. The
/// originator is the principal the index commit ran under; the consumer mints
/// the enrichment commit as that principal (MEDULLA-PLACEMENT-R790.3).
pub fn follow_on_intent(
    index_envelope_id: &str,
    scope: FollowOnScope,
    originator: &str,
) -> Result<MutationOutboxIntent, String> {
    if originator.trim().is_empty() {
        return Err(
            "REPOSITORY_ENRICH_NO_ORIGINATOR: the index commit names no performing actor; its follow-on is refused".to_string(),
        );
    }
    let item = FollowOn {
        schema_version: FOLLOW_ON_SCHEMA,
        index_digest: digest_of(index_envelope_id)?.to_string(),
        scope,
        originator: originator.to_string(),
    };
    let payload = rmp_serde::to_vec_named(&item)
        .map_err(|error| format!("repository enrichment work item encoding failed: {error}"))?;
    Ok(MutationOutboxIntent {
        topic: TOPIC.to_string(),
        key: item.enrich_envelope_id(),
        payload,
        headers: BTreeMap::new(),
    })
}

/// Decode a claimed follow-on work item. A row that names no originator — a
/// row written before the field existed — is refused with the typed code
/// instead of being run as a service actor (MEDULLA-PLACEMENT-R790.3).
pub fn decode_follow_on(intent: &MutationOutboxIntent) -> Result<FollowOn, String> {
    if intent.topic != TOPIC || intent.payload.len() > MAX_FOLLOW_ON_BYTES {
        return Err("CONFLICT: repository enrichment work item is invalid".into());
    }
    let item: FollowOn = rmp_serde::from_slice(&intent.payload)
        .map_err(|_| "CONFLICT: repository enrichment work item payload is invalid")?;
    if item.schema_version != FOLLOW_ON_SCHEMA
        || intent.key != item.enrich_envelope_id()
        || digest_of(&item.index_envelope_id()).is_err()
    {
        return Err("CONFLICT: repository enrichment work item is invalid".into());
    }
    if item.originator.trim().is_empty() {
        return Err(
            "REPOSITORY_ENRICH_NO_ORIGINATOR: the work item names no performing actor; its enrichment is refused"
                .to_string(),
        );
    }
    Ok(item)
}

/// One committed row of the index envelope.
enum Row {
    Node {
        id: String,
        properties: BTreeMap<String, String>,
    },
    Edge {
        source: String,
        target: String,
        relationship: String,
    },
}

fn decode_properties(bytes: &[u8]) -> BTreeMap<String, String> {
    rmp_serde::from_slice::<BTreeMap<String, String>>(bytes).unwrap_or_default()
}

fn committed_rows(index: &ChangeEnvelope) -> Vec<Row> {
    index
        .mutation
        .operations
        .iter()
        .filter_map(|operation| match &operation.method {
            Method::AddNode {
                node_id,
                properties_msgpack,
            } => Some(Row::Node {
                id: node_id.clone(),
                properties: decode_properties(properties_msgpack),
            }),
            Method::AddEdge {
                source_id,
                target_id,
                properties_msgpack,
            } => Some(Row::Edge {
                source: source_id.clone(),
                target: target_id.clone(),
                relationship: decode_properties(properties_msgpack)
                    .remove("relationship")
                    .unwrap_or_default(),
            }),
            _ => None,
        })
        .collect()
}

/// The rows of `rows` that are still stored: whoever removes one of them before the enrichment runs
/// takes its facts away, and an edge to it could never be written.
fn stored_rows(
    rows: Vec<Row>,
    is_stored: &dyn Fn(&str) -> Result<bool, String>,
) -> Result<Vec<Row>, String> {
    let mut known: HashMap<String, bool> = HashMap::new();
    let mut holds = |id: &str| -> Result<bool, String> {
        if let Some(held) = known.get(id) {
            return Ok(*held);
        }
        let held = is_stored(id)?;
        known.insert(id.to_string(), held);
        Ok(held)
    };
    let mut kept = Vec::with_capacity(rows.len());
    for row in rows {
        let stands = match &row {
            // The rule of a service names the service it belongs to.
            Row::Node { id, properties } => {
                let service = (properties.get("type").map(String::as_str)
                    == Some(super::scope_facts::SERVICE_PREFIX_TYPE))
                .then(|| properties.get("service"))
                .flatten();
                holds(id)? && service.map_or(Ok(true), |service| holds(service))?
            }
            Row::Edge { source, target, .. } => holds(source)? && holds(target)?,
        };
        if stands {
            kept.push(row);
        }
    }
    Ok(kept)
}

fn code_kind(symbol_type: &str) -> Option<CodeKind> {
    match symbol_type {
        "Module" => Some(CodeKind::Module),
        "Class" | "Struct" | "Interface" | "Trait" => Some(CodeKind::Class),
        "Function" => Some(CodeKind::Function),
        "Method" => Some(CodeKind::Method),
        _ => None,
    }
}

fn relation(edge_type: &str) -> Option<(EdgeRelation, Rung)> {
    match edge_type {
        "calls" => Some((EdgeRelation::Calls, Rung::Resolved)),
        "inherits" | "realizes" | "implements" => {
            Some((EdgeRelation::Implements, Rung::Structural))
        }
        "contains" | "hasSymbol" => Some((EdgeRelation::Contains, Rung::Structural)),
        "uses" | "imports" => Some((EdgeRelation::Uses, Rung::Lexical)),
        _ => None,
    }
}

/// The R011 communities of the committed call graph, through the shared
/// community detector (no second detector), labelled under `digest`.
pub fn communities(
    symbols: &BTreeSet<String>,
    calls: &[(String, String)],
    digest: &str,
) -> Result<BTreeMap<Id, String>, String> {
    let core = medulla_graph_core::graph::GraphCore::new();
    let type_props = rmp_serde::to_vec_named(&BTreeMap::from([("type", "SYMBOL")]))
        .map_err(|error| error.to_string())?;
    for symbol in symbols {
        core.add_node(symbol.clone(), type_props.clone());
    }
    for (source, target) in calls {
        if symbols.contains(source) && symbols.contains(target) {
            core.add_edge(source.clone(), target.clone(), type_props.clone())
                .map_err(|error| format!("repository enrichment call graph: {error}"))?;
        }
    }
    let view = core.analysis_snapshot();
    let groups = medulla_graph_algos::algorithms::community_detection(&view, 1.0);
    let label = &digest[..16.min(digest.len())];
    let mut assignment = BTreeMap::new();
    for (index, members) in groups.iter().enumerate() {
        if members.len() < 2 {
            continue;
        }
        for member in members {
            let id = Id::new(member.clone()).map_err(|error| error.to_string())?;
            assignment.insert(id, format!("{label}-c{index}"));
        }
    }
    Ok(assignment)
}

/// The feature node and the `memberOfFeature` edges of every community of
/// `assignment` (entity to community label), under the rung and node shape the
/// enrichment run writes; the one writer of feature nodes, also used by the
/// changeset re-index (MEDULLA-SCM-R006).
pub fn feature_methods(assignment: &BTreeMap<Id, String>) -> Result<Vec<Method>, String> {
    let mut methods = Vec::new();
    for feature in medulla_enrich::code::features_from_communities(assignment)
        .map_err(|error| error.to_string())?
    {
        let feature_id = feature.id.as_str().to_string();
        methods.push(add_node(
            feature_id.clone(),
            &[
                ("type", FEATURE_TYPE.to_string()),
                ("members", feature.members.len().to_string()),
                (PRODUCING_RUNG, rung_label(FEATURE_RUNG)),
            ],
        )?);
        for member in &feature.members {
            methods.push(add_edge(
                member.as_str().to_string(),
                feature_id.clone(),
                "memberOfFeature",
            )?);
        }
    }
    Ok(methods)
}

/// The facts the enrichment run reads, all from the committed index envelope.
pub struct CommittedFacts {
    pub input: EnrichInput,
    pub packages: BTreeSet<String>,
    pub layers: BTreeSet<String>,
    pub package_layers: BTreeMap<String, String>,
    pub package_dependencies: BTreeSet<(String, String)>,
}

/// Rebuild the enrichment input from the rows of the committed index envelope of `digest`.
fn committed_facts(rows: &[Row], digest: &str) -> Result<CommittedFacts, String> {
    let mut entities = Vec::new();
    let mut symbols = BTreeSet::new();
    let mut qualified: Vec<(String, CodeKind, String)> = Vec::new();
    let mut packages = BTreeSet::new();
    let mut layers = BTreeSet::new();
    for row in rows {
        let Row::Node { id, properties } = row else {
            continue;
        };
        match properties.get("type").map(String::as_str) {
            Some("SYMBOL") => {
                let Some(kind) = properties
                    .get("symbol_type")
                    .and_then(|kind| code_kind(kind))
                else {
                    continue;
                };
                let Ok(entity_id) = Id::new(id.clone()) else {
                    continue;
                };
                symbols.insert(id.clone());
                qualified.push((
                    id.clone(),
                    kind,
                    properties
                        .get("qualified_symbol")
                        .cloned()
                        .unwrap_or_default(),
                ));
                entities.push((
                    CodeEntity {
                        id: entity_id,
                        kind,
                        name: properties.get("name").cloned().unwrap_or_default(),
                        path: properties.get("file_path").cloned().unwrap_or_default(),
                        language: properties.get("language").cloned().unwrap_or_default(),
                    },
                    StructuralFacts::default(),
                ));
            }
            Some(PACKAGE_TYPE) => {
                packages.insert(id.clone());
            }
            Some(LAYER_TYPE) => {
                layers.insert(id.clone());
            }
            _ => {}
        }
    }
    // A class's methods are the method/function symbols qualified under it.
    let mut methods: HashMap<&str, Vec<String>> = HashMap::new();
    for (_, kind, name) in &qualified {
        if matches!(kind, CodeKind::Method | CodeKind::Function) {
            for separator in [".", "::"] {
                if let Some((owner, method)) = name.rsplit_once(separator) {
                    methods.entry(owner).or_default().push(method.to_string());
                }
            }
        }
    }
    for ((entity, facts), (_, _, name)) in entities.iter_mut().zip(&qualified) {
        if entity.kind == CodeKind::Class {
            facts.methods = methods.get(name.as_str()).cloned().unwrap_or_default();
        }
    }
    let mut edges = Vec::new();
    let mut calls = Vec::new();
    let mut package_layers = BTreeMap::new();
    let mut package_dependencies = BTreeSet::new();
    for row in rows {
        let Row::Edge {
            source,
            target,
            relationship,
        } = row
        else {
            continue;
        };
        if relationship == IN_LAYER && packages.contains(source) {
            package_layers.insert(source.clone(), target.clone());
            continue;
        }
        if relationship == DEPENDS_ON_PACKAGE {
            package_dependencies.insert((source.clone(), target.clone()));
            continue;
        }
        if !(symbols.contains(source) && symbols.contains(target)) {
            continue;
        }
        let Some((relation, rung)) = relation(relationship) else {
            continue;
        };
        if relation == EdgeRelation::Calls {
            calls.push((source.clone(), target.clone()));
        }
        let (Ok(from), Ok(to)) = (Id::new(source.clone()), Id::new(target.clone())) else {
            continue;
        };
        edges.push(EnrichmentEdge {
            from,
            to,
            relation,
            rung,
        });
    }
    let communities = communities(&symbols, &calls, digest)?;
    Ok(CommittedFacts {
        input: EnrichInput {
            entities,
            tests: Vec::new(),
            edges,
            communities,
        },
        packages,
        layers,
        package_layers,
        package_dependencies,
    })
}

/// A value as the attested material rule admits it.
fn attested(value: &str) -> &str {
    if medulla_protocol_types::change_envelope::admits_attested_text(value) {
        value
    } else {
        super::REDACTED_HOST_IDENTITY
    }
}

fn props(pairs: &[(&str, String)]) -> Result<Vec<u8>, String> {
    let ordered: BTreeMap<&str, &str> = pairs.iter().map(|(k, v)| (*k, attested(v))).collect();
    rmp_serde::to_vec_named(&ordered)
        .map_err(|error| format!("repository enrichment property encoding failed: {error}"))
}

fn add_node(id: String, pairs: &[(&str, String)]) -> Result<Method, String> {
    Ok(Method::AddNode {
        node_id: id,
        properties_msgpack: props(pairs)?,
    })
}

fn add_edge(source: String, target: String, relationship: &str) -> Result<Method, String> {
    Ok(Method::AddEdge {
        source_id: source,
        target_id: target,
        properties_msgpack: props(&[("relationship", relationship.to_string())])?,
    })
}

/// The number of files at one change level, 0 when the run saw none.
fn files_at(
    files: &medulla_enrich::fingerprint::FingerprintRunReport,
    level: medulla_enrich::fingerprint::ChangeLevel,
) -> String {
    files
        .files_by_level
        .get(&level)
        .copied()
        .unwrap_or(0)
        .to_string()
}

/// Lower one run's output to the methods of the enrichment envelope.
///
/// Each derived node carries the rung that produced it (`producing_rung`), and a
/// candidate whose subject already holds a fact from a strictly lower rung is
/// left out with its edges and counted as refused (MEDULLA-DECISION-ENGINE-R080.2).
/// `stored` answers the rung of the fact stored on a subject.
fn lower_output(
    item: &FollowOn,
    facts: &CommittedFacts,
    output: &EnrichOutput,
    report: &EnrichRunReport,
    files: &medulla_enrich::fingerprint::FingerprintRunReport,
    stored: &dyn Fn(&str) -> Option<ProvenanceRung>,
) -> Result<Vec<Method>, String> {
    let pattern_id_of = |pattern: medulla_enrich::code::DesignPattern| {
        let name = serde_json::to_value(pattern)
            .ok()
            .and_then(|value| value.as_str().map(str::to_string))
            .unwrap_or_default();
        (format!("design-pattern:{name}"), name)
    };
    let mut left_out = BTreeSet::new();
    for feature in &output.features {
        let id = feature.id.as_str();
        if outranked(stored(id), FEATURE_RUNG) {
            left_out.insert(id.to_string());
        }
    }
    for hit in &output.patterns {
        let (id, _) = pattern_id_of(hit.pattern);
        if outranked(stored(&id), PATTERN_RUNG) {
            left_out.insert(id);
        }
    }
    let refused = report.rung_conflicts_refused + left_out.len() as u64;
    let run_id = item.run_id();
    let mut methods = vec![add_node(
        run_id.clone(),
        &[
            ("type", RUN_TYPE.to_string()),
            ("index_envelope", item.index_envelope_id()),
            ("repository_id", item.scope.repository_id.clone()),
            ("entities", report.entities.to_string()),
            ("patterns", report.patterns.to_string()),
            ("features", report.features.to_string()),
            ("tests_flagged", report.tests_flagged.to_string()),
            ("rung_conflicts_refused", refused.to_string()),
            ("packages", facts.packages.len().to_string()),
            ("layers", facts.layers.len().to_string()),
            (
                "fingerprint_none",
                files_at(files, medulla_enrich::fingerprint::ChangeLevel::None),
            ),
            (
                "fingerprint_cosmetic",
                files_at(files, medulla_enrich::fingerprint::ChangeLevel::Cosmetic),
            ),
            (
                "fingerprint_structural",
                files_at(files, medulla_enrich::fingerprint::ChangeLevel::Structural),
            ),
        ],
    )?];
    for feature in &output.features {
        let feature_id = feature.id.as_str().to_string();
        if left_out.contains(&feature_id) {
            continue;
        }
        methods.push(add_node(
            feature_id.clone(),
            &[
                ("type", FEATURE_TYPE.to_string()),
                ("members", feature.members.len().to_string()),
                (PRODUCING_RUNG, rung_label(FEATURE_RUNG)),
            ],
        )?);
        methods.push(add_edge(
            run_id.clone(),
            feature_id.clone(),
            "producedFeature",
        )?);
        for member in &feature.members {
            methods.push(add_edge(
                member.as_str().to_string(),
                feature_id.clone(),
                "memberOfFeature",
            )?);
        }
        // A feature belongs to the layers of the packages its members are in;
        // R601+ hooks refine this. The run records the package facts read.
    }
    let mut patterns = BTreeSet::new();
    for hit in &output.patterns {
        let (pattern_id, pattern) = pattern_id_of(hit.pattern);
        if left_out.contains(&pattern_id) {
            continue;
        }
        if patterns.insert(pattern_id.clone()) {
            methods.push(add_node(
                pattern_id.clone(),
                &[
                    ("type", PATTERN_TYPE.to_string()),
                    ("name", pattern),
                    (PRODUCING_RUNG, rung_label(PATTERN_RUNG)),
                ],
            )?);
        }
        methods.push(add_edge(
            hit.entity.as_str().to_string(),
            pattern_id,
            "usesPattern",
        )?);
    }
    for package in &facts.packages {
        methods.push(add_edge(run_id.clone(), package.clone(), "readPackage")?);
    }
    Ok(methods)
}

/// Run the enrichment of one claimed follow-on work item over its committed
/// index envelope and lower the output as the `repository-enrich:<digest>`
/// write-set. R601.3 (history) and R602.3 (service links) attach their hooks
/// here; R603.3 decides which committed files the run reads. `is_stored` answers whether a row of
/// the index is still there: one that was removed since is not read. `stored` answers the
/// rung of the fact already stored on a subject, `stored_fingerprint` answers the
/// fingerprint stored under a fingerprint node id, `history` bounds the history pass.
pub fn run_after_commit(
    index: &ChangeEnvelope,
    item: &FollowOn,
    is_stored: &dyn Fn(&str) -> Result<bool, String>,
    stored: &dyn Fn(&str) -> Option<ProvenanceRung>,
    stored_fingerprint: &dyn Fn(&str) -> Option<medulla_enrich::fingerprint::StructuralFingerprint>,
    history: &HistoryConfig,
) -> Result<IndexWriteSet, String> {
    if index.envelope_id != item.index_envelope_id() {
        return Err("CONFLICT: repository enrichment read the wrong index envelope".into());
    }
    let rows = stored_rows(committed_rows(index), is_stored)?;
    let mut facts = committed_facts(&rows, &item.index_digest)?;
    // Only structurally changed files re-enter enrichment (MEDULLA-REPO-INGEST-R603.3).
    let files = fingerprint::file_fingerprints(&rows);
    let current: Vec<_> = files.iter().map(|file| file.print.clone()).collect();
    let mut stored_prints = BTreeMap::new();
    for print in &current {
        let node_id =
            fingerprint::fingerprint_node_id(&item.scope.repository_id, print.path.as_str())?;
        if let Some(stored_print) = stored_fingerprint(&node_id) {
            stored_prints.insert(print.path.clone(), stored_print);
        }
    }
    let (_, file_report) = medulla_enrich::fingerprint::plan_reindex(&stored_prints, &current, &[]);
    // The classify decision per file, one line each (MEDULLA-REPO-INGEST-R603.3).
    // The evidence gap this closes: a cosmetic edit was observed re-entering
    // enrichment as Structural with nothing in the logs saying which side
    // diverged — the stored fingerprint the comparison read, or the structure
    // hash the committed rows compute. INFO level because the runs log at INFO;
    // one bounded line per committed file per run.
    let mut reindexed: BTreeSet<&str> = BTreeSet::new();
    for file in &files {
        let fingerprint = &file.print;
        let stored_print = stored_prints.get(&fingerprint.path);
        let (level, _) = medulla_enrich::fingerprint::classify(stored_print, fingerprint);
        if level == medulla_enrich::fingerprint::ChangeLevel::Structural {
            reindexed.insert(file.unit.as_str());
        }
        tracing::info!(
            path = fingerprint.path.as_str(),
            level = ?level,
            stored = stored_print.is_some(),
            stored_content_hash = stored_print.map_or("", |print| print.content_hash.as_str()),
            stored_structure_hash = stored_print
                .and_then(|print| print.structure_hash.as_deref())
                .unwrap_or(""),
            content_hash = fingerprint.content_hash.as_str(),
            structure_hash = fingerprint.structure_hash.as_deref().unwrap_or(""),
            "repository enrichment file classification"
        );
    }
    let mut dropped: BTreeSet<Id> = BTreeSet::new();
    facts.input.entities.retain(|(entity, _)| {
        let keep = reindexed.contains(entity.path.as_str());
        if !keep {
            dropped.insert(entity.id.clone());
        }
        keep
    });
    facts
        .input
        .edges
        .retain(|edge| !dropped.contains(&edge.from) && !dropped.contains(&edge.to));
    facts
        .input
        .communities
        .retain(|id, _| !dropped.contains(id));
    let (output, report) =
        medulla_enrich::code::enrich_repository(&facts.input, &TestQualityThresholds::default())
            .map_err(|error| error.to_string())?;
    let mut methods = lower_output(item, &facts, &output, &report, &file_report, stored)?;
    // Two refs may bind one path to two blobs; a path keeps one stored fingerprint.
    let by_path: BTreeMap<&Id, _> = current.iter().map(|print| (&print.path, print)).collect();
    for print in by_path.into_values() {
        methods.push(fingerprint::fingerprint_method(
            &item.scope.repository_id,
            print,
        )?);
    }
    methods.extend(hooks::run_hooks(&rows, &item.run_id(), stored, history)?);
    IndexWriteSet::with_digest(ENVELOPE_PREFIX, &item.index_digest, methods)
}

/// The labels the enrichment envelope is sealed under.
pub const ENRICH_LABELS: super::EnvelopeLabels = super::EnvelopeLabels {
    version_type: "repository-enrich-sha256",
    policy_version: "repository-enrich",
};

/// Spawn the in-process consumer of the follow-on work items. The timeout is
/// read and bounds-checked here, so an out-of-range value refuses startup.
pub fn spawn(
    state: std::sync::Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
) -> Result<(), String> {
    let timeout_ms =
        medulla_work_types::scheduler_config::enrich_timeout_ms_from(|key| std::env::var(key).ok())
            .map_err(|error| error.to_string())?;
    let history = history_config(|key| std::env::var(key).ok())?;
    #[cfg(all(feature = "redb", not(feature = "raft")))]
    medulla_observe::lifecycle::spawn_until_stopped(worker::run(state, timeout_ms, history));
    #[cfg(not(all(feature = "redb", not(feature = "raft"))))]
    drop((state, timeout_ms, history));
    Ok(())
}

/// The history pass bounds from the `history_*` scheduler keys; an
/// out-of-range value refuses startup.
pub fn history_config(lookup: impl Fn(&str) -> Option<String>) -> Result<HistoryConfig, String> {
    let [max_commits, support_floor, confidence_floor_milli, max_files] =
        medulla_work_types::scheduler_config::history_knobs_from(lookup)
            .map_err(|error| error.to_string())?;
    Ok(HistoryConfig {
        max_commits: usize::try_from(max_commits).map_err(|error| error.to_string())?,
        support_floor,
        confidence_floor_milli,
        max_files_per_commit: usize::try_from(max_files).map_err(|error| error.to_string())?,
    })
}

#[cfg(all(feature = "redb", not(feature = "raft")))]
mod worker {
    use std::sync::Arc;
    use std::time::Duration;

    use medulla_mutation_types::mutation_scope::MutationOutboxLease;
    use medulla_protocol_types::protocol::{Method, Request};
    use medulla_protocol_value_rules::change_envelope::material::MaterialClass;
    use medulla_server_api::api::persistence::PersistenceBackend;
    use medulla_server_api::state::ServerState;
    use medulla_server_cdc::cdc::CdcStateExt;
    use medulla_server_request_identity::authority_context::VerifiedRequestContext;
    use tokio::sync::RwLock;

    use crate::repository_enrichment_retry::{exhausted, set_aside, Sweeps};

    use super::{decode_follow_on, run_after_commit, FollowOn, HistoryConfig, CONSUMER, TOPIC};

    /// Why a claimed work item did not run.
    #[derive(Debug)]
    enum Stopped {
        /// The item itself is refused, now and at every later claim.
        Refused(String),
        /// The state the item met may be another one at a later claim.
        Later(String),
    }

    impl From<String> for Stopped {
        fn from(error: String) -> Self {
            Self::Later(error)
        }
    }

    impl From<&str> for Stopped {
        fn from(error: &str) -> Self {
            Self::Later(error.to_string())
        }
    }

    const IDLE: Duration = Duration::from_millis(500);
    const LEASE_MS: u64 = 10 * 60 * 1_000;
    /// How often a write that the engine refuses as invalid is computed anew.
    const REFUSED_WRITE_ATTEMPTS: u32 = 3;

    pub async fn run(state: Arc<RwLock<ServerState>>, timeout_ms: u64, history: HistoryConfig) {
        let mut sweeps = Sweeps::new("REPOSITORY_ENRICH_SWEEP_FAILED");
        loop {
            let visited = sweeps.sweep(&state, |graph| {
                let state = Arc::clone(&state);
                async move { sweep_graph(&state, &graph, timeout_ms, history).await }
            });
            if !visited.await {
                tokio::time::sleep(IDLE).await;
            }
        }
    }

    async fn sweep_graph(
        state: &Arc<RwLock<ServerState>>,
        graph: &str,
        timeout_ms: u64,
        history: HistoryConfig,
    ) -> Result<bool, String> {
        let persistence = state
            .read()
            .await
            .persistence
            .clone()
            .ok_or("CONFLICT: repository enrichment persistence is unavailable")?;
        let fname = medulla_kernel::persist::sanitize(graph);
        persistence
            .subscribe_mutation_outbox(&fname, CONSUMER, TOPIC)
            .await?;
        let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
        let mut budget = medulla_transaction::OutboxClaimBudget::new(1, LEASE_MS, now_ms)?;
        let outcome = persistence
            .claim_mutation_outbox(&fname, CONSUMER, &mut budget)
            .await?;
        exhausted(&fname, CONSUMER, TOPIC, &outcome.dead_lettered);
        let mut progressed = !outcome.dead_lettered.is_empty();
        for lease in outcome.claims {
            // Outside a request: the item keeps its own notes of stored rows it can not read.
            let (outcome, _) = medulla_server_api::request_scope::watched(claimed(
                state,
                persistence.as_ref(),
                graph,
                &lease,
                timeout_ms,
                history,
            ))
            .await;
            match outcome {
                Ok(()) => {
                    let now = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
                    persistence.ack_mutation_outbox(&fname, &lease, now).await?;
                    // Wake `AwaitWatermark` waiters on this consumer's acknowledged version
                    // (MEDULLA-DURABLE-KERNEL-R878).
                    if let Some(hub) = state.read().await.cdc_hub() {
                        hub.notifier(graph).notify_waiters();
                    }
                    progressed = true;
                }
                Err(Stopped::Refused(error)) => {
                    set_aside(persistence.as_ref(), &fname, &lease, &error).await?;
                    progressed = true;
                }
                Err(Stopped::Later(error)) => {
                    // The item stays durable: release it for a later claim.
                    persistence.release_mutation_outbox(&fname, &lease).await?;
                    return Err(error);
                }
            }
        }
        Ok(progressed)
    }

    /// Run one claimed work item: read the committed index by digest, enrich
    /// under the timeout, and commit the second envelope.
    async fn claimed(
        state: &Arc<RwLock<ServerState>>,
        persistence: &dyn PersistenceBackend,
        graph: &str,
        lease: &MutationOutboxLease,
        timeout_ms: u64,
        history: HistoryConfig,
    ) -> Result<(), Stopped> {
        let item = decode_follow_on(&lease.record.intent).map_err(Stopped::Refused)?;
        if item.scope.graph != graph {
            return Err(Stopped::Refused(
                "CONFLICT: repository enrichment work item names another graph".into(),
            ));
        }
        let fname = medulla_kernel::persist::sanitize(graph);
        if persistence
            .read_change_envelope(&fname, &item.enrich_envelope_id())
            .await?
            .is_some()
        {
            return Ok(());
        }
        let index = persistence
            .read_change_envelope(&fname, &item.index_envelope_id())
            .await?
            .ok_or_else(|| {
                // An index and its work item are one commit.
                Stopped::Refused(
                    "REPOSITORY_ENRICH_NO_INDEX: the work item names an index that was not committed"
                        .into(),
                )
            })?
            .envelope;
        require_own_index(state, lease, &item, &index)
            .await
            .map_err(Stopped::Refused)?;
        let run_item = item.clone();
        let core = state
            .read()
            .await
            .registry
            .get(graph)
            .ok_or("CONFLICT: repository enrichment graph was retired")?
            .core
            .clone();
        let write_set = tokio::time::timeout(
            Duration::from_millis(timeout_ms),
            medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
                // The stored fact on the same subject decides each candidate.
                let stored = |id: &str| {
                    crate::ingestion_rung::stored_row_rung(&core.get_node_properties(id)?)
                };
                // The stored fingerprint of a file decides whether it re-enters enrichment.
                let stored_print = |id: &str| {
                    let bytes = core.get_node_properties(id)?;
                    let value = medulla_types::msgpack::decode_property_value(&bytes).ok()?;
                    super::fingerprint::stored_fingerprint(&value)
                };
                let is_stored = |id: &str| core.is_stored(id);
                run_after_commit(
                    &index,
                    &run_item,
                    &is_stored,
                    &stored,
                    &stored_print,
                    &history,
                )
            }),
        )
        .await
        .map_err(|_| format!("UNAVAILABLE: repository enrichment exceeded {timeout_ms} ms"))?
        .map_err(|error| format!("repository enrichment run failed: {error}"))??;
        medulla_graph_row_rules::unreadable::refuse_commit()?;
        commit(state, graph, &item, write_set)
            .await
            .map_err(|error| uncommitted(error, lease.attempt))
    }

    /// How the work item of a refused commit ends at its `attempt`.
    fn uncommitted(error: String, attempt: u32) -> Stopped {
        // The person has no right to the graph any more. An operator who gives it back rewinds to
        // the item.
        let denied = error.starts_with("ACCESS_DENIED");
        // The write itself is refused. A row that was removed while the item ran is not read again,
        // so what is refused after that stays refused, and the items behind it do not wait.
        let refused = error.starts_with("INVALID_ARGUMENT") && attempt >= REFUSED_WRITE_ATTEMPTS;
        if denied || refused {
            Stopped::Refused(error)
        } else {
            Stopped::Later(error)
        }
    }

    /// Refuse a work item that did not come with the index it names, or that names another
    /// originator than the actor who committed that index: the enrichment is written as that person
    /// (MEDULLA-INCREMENTAL-VIEWS-R018.8).
    async fn require_own_index(
        state: &Arc<RwLock<ServerState>>,
        lease: &MutationOutboxLease,
        item: &FollowOn,
        index: &medulla_protocol_types::change_envelope::ChangeEnvelope,
    ) -> Result<(), String> {
        let verified = service_context(state, item).await?;
        let originator = verified.principal_persistence_id();
        refuse_foreign_item(&lease.record.batch_id, &originator, &index.mutation)?;
        // The follow-on recorded the opaque tenant scope of the index commit, and the envelope is
        // compiled under the tenant of the context.
        let carrier =
            medulla_server_request_context::carrier::CarrierAuthority::from_verified(&verified)?;
        if carrier.tenant_scope() == item.scope.tenant {
            return Ok(());
        }
        Err(
            "REPOSITORY_ENRICH_TENANT_MISMATCH: the follow-on work item belongs to another tenant"
                .into(),
        )
    }

    fn refuse_foreign_item(
        batch_id: &str,
        originator: &str,
        index: &medulla_protocol_types::mutation_batch::MutationBatch,
    ) -> Result<(), String> {
        let actor = medulla_server_batch_compile::batch_compile::digest::batch_actor(index);
        if batch_id == index.batch_id && actor == Some(originator) {
            return Ok(());
        }
        Err(
            "REPOSITORY_ENRICH_FOREIGN_ORIGINATOR: the work item did not come with its index, or names another actor"
                .into(),
        )
    }

    async fn service_context(
        state: &Arc<RwLock<ServerState>>,
        item: &FollowOn,
    ) -> Result<VerifiedRequestContext, String> {
        let key = item.enrich_envelope_id();
        let (anonymous, registered) = {
            let state = state.read().await;
            (
                state.local_anonymous,
                state.isolation.registered_agent_ids(),
            )
        };
        if anonymous {
            // The enrichment needs no more scopes than under sign-in.
            let needed = originator_context(item)?;
            return VerifiedRequestContext::without_sign_in(
                needed.principal(),
                &registered,
                needed.tenant(),
                needed.claims().scopes.clone(),
                key,
            );
        }
        // MEDULLA-PLACEMENT-R790.3, the Repository enrich index follow-on row:
        // the follow-on commits as the originator the index commit recorded on
        // the work item, holding exactly the row's scope set — minted the way
        // the job runner mints a job's context. MEDULLA-IDENTITY-R762 removed
        // the standing service grant, so an unregistered service principal can
        // never pass the MEDULLA-IDENTITY-R765.3 chokepoint; a work item that
        // names no originator is refused with a typed code, never run as a
        // service actor.
        originator_context(item)
    }

    /// The context one follow-on's enrichment commits under: the originator the
    /// work item names, with the row's scope set, the enrichment service as the
    /// acting host and first delegation link.
    #[cfg(feature = "jobs")]
    fn originator_context(item: &FollowOn) -> Result<VerifiedRequestContext, String> {
        let authority = medulla_jobs::actor_authority::actor_authority(
            &item.originator,
            &item.scope.tenant,
            medulla_jobs::actor_authority::REPOSITORY_ENRICH_SCOPES,
        )
        .map_err(|error| {
            format!("the repository enrichment authority was not captured: {error:?}")
        })?;
        Ok(VerifiedRequestContext::acting_for_job(
            &authority,
            &format!("service:{}", super::SERVICE),
        ))
    }

    /// The fail-closed answer of a build that carries no job authority: without
    /// the `jobs` feature there is no captured originator record to mint from,
    /// and a follow-on never falls back to a service actor (MEDULLA-
    /// PLACEMENT-R790.3), so every commit is refused with a typed code.
    #[cfg(not(feature = "jobs"))]
    fn originator_context(_item: &FollowOn) -> Result<VerifiedRequestContext, String> {
        Err(
            "REPOSITORY_ENRICH_NO_JOB_AUTHORITY: this build carries no job authority (the \"jobs\" feature is off); the follow-on is refused"
                .to_string(),
        )
    }

    /// Commit the enrichment envelope through the public envelope authority,
    /// the same chokepoint every envelope apply enters.
    async fn commit(
        state: &Arc<RwLock<ServerState>>,
        graph: &str,
        item: &FollowOn,
        write_set: crate::repository_index::IndexWriteSet,
    ) -> Result<(), String> {
        let verified = service_context(state, item).await?;
        // spec: MEDULLA-DURABLE-KERNEL-R031.4 (R031.2): stamp the envelope from
        // the authoritative scope version. A background committer's maintenance
        // commit can leave the serving projection behind, and an envelope stamped
        // from the lagging projection is refused `STALE_VERSION` at the kernel —
        // every retry stamps the same stale value. The authoritative read raises
        // the projection to the durable version before anything stamps from it; a
        // build without durable persistence stamps the projection.
        let (core, persistence) = {
            let guard = state.read().await;
            let entry = guard
                .registry
                .get(graph)
                .ok_or("CONFLICT: repository enrichment graph was retired")?;
            (
                std::sync::Arc::clone(&entry.core),
                guard.persistence.clone(),
            )
        };
        // The read accounts a durable commit the projection missed, which writes the
        // projection: it takes the graph lane first, so it never lands between a writer's
        // durable commit and its publication. The lane is released before the dispatch,
        // which takes it itself.
        let graph_version = match persistence {
            Some(persistence) => {
                medulla_server_batch_compile::batch_compile::compile::locked_authoritative_graph_version(
                    &persistence,
                    graph,
                    &core,
                )
                .await
                .map_err(|error| format!("REPOSITORY_ENRICH_STAMP_FAILED: {error}"))?
            }
            None => core.version(),
        };
        let ctx = crate::repository_index::IndexCommitContext {
            request_id: 0,
            graph_name: graph,
            tenant_scope: verified.tenant(),
            verified: &verified,
            graph_version,
            placement_epoch: 0,
            fencing_token: None,
        };
        let mut envelope = crate::repository_index::build_labelled_envelope(
            &ctx,
            write_set,
            &super::ENRICH_LABELS,
        )?;
        envelope.material_class = MaterialClass::Attested;
        envelope.validate()?;
        let response = medulla_server_api::api::reentry::dispatch_verified_request(
            state,
            Request {
                id: 0,
                graph: graph.to_string(),
                auth_token: String::new(),
                agent_id: None,
                method: Method::ApplyChangeEnvelope {
                    envelope: Box::new(envelope),
                },
                trace_id: None,
            },
            verified,
        )
        .await;
        match response.refusal_text() {
            Some(refusal) => Err(refusal),
            None => Ok(()),
        }
    }

    #[cfg(all(test, feature = "ast", feature = "jobs", feature = "security"))]
    mod served_tests;

    #[cfg(test)]
    mod tests {
        use super::*;
        use medulla_server_batch_compile::batch_compile::{
            compile::{compile_methods, CompileBatch},
            digest::batch_actor,
        };

        /// The enrichment runs as the actor who committed the index, and only for the work item
        /// that came with that commit.
        // spec: MEDULLA-INCREMENTAL-VIEWS-R018.8
        #[test]
        fn a_write_that_stays_refused_is_set_aside_and_a_passing_fault_is_not() {
            let ends = |error: &str, attempt| matches!(uncommitted(error.into(), attempt), Stopped::Refused(told) if told == error);
            for (error, ended) in [
                (
                    "INVALID_ARGUMENT: AddEdge requires durable endpoints",
                    [false, false, true],
                ),
                ("ACCESS_DENIED: no grant", [true, true, true]),
                ("STALE_VERSION: another writer won", [false, false, false]),
                (
                    "STORAGE_FAULT_LATCHED: repair the storage",
                    [false, false, false],
                ),
            ] {
                assert_eq!(
                    [1, 2, 3].map(|attempt| ends(error, attempt)),
                    ended,
                    "{error}"
                );
            }
        }

        #[test]
        fn a_work_item_names_the_actor_of_its_own_index() {
            let index = compile_methods(
                CompileBatch {
                    status_writer: medulla_types::edit_machine::StatusWriter::Caller,
                    batch_id: "index",
                    request_id: 1,
                    attempt_nonce: None,
                    principal: Some("agent:indexer"),
                    tenant: "tenant-a",
                    graph: "graph-a",
                    placement_epoch: 0,
                    idempotency_key: "index",
                    expected_graph_version: Some(0),
                    fencing_token: None,
                    created_at_ms: 1,
                    default_surface: medulla_mutation_types::mutation_scope::MutationSurface::Graph,
                    authoritative_state: None,
                },
                vec![Method::RemoveNode {
                    node_id: "n".into(),
                }],
            )
            .unwrap();
            let actor = batch_actor(&index).unwrap().to_string();
            assert_eq!(refuse_foreign_item("index", &actor, &index), Ok(()));
            for (batch, originator) in [("index", "somebody-else"), ("another", actor.as_str())] {
                let refused = refuse_foreign_item(batch, originator, &index).unwrap_err();
                assert!(refused.starts_with("REPOSITORY_ENRICH_FOREIGN_ORIGINATOR"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope() -> FollowOnScope {
        FollowOnScope {
            tenant: "tenant-a".into(),
            graph: "graph-a".into(),
            repository_id: "repo".into(),
        }
    }

    /// Verifies MEDULLA-REPO-INGEST-R600.3: Wiring
    // spec: MEDULLA-REPO-INGEST-R600.3
    #[test]
    fn follow_on_carries_the_digest_scope_and_originator_and_names_one_envelope() {
        let index_id = format!("{INDEX_PREFIX}{}", "a".repeat(64));
        let intent = follow_on_intent(&index_id, scope(), "agent:indexer")
            .expect("the index commit names its originator");
        assert_eq!(intent.topic, TOPIC);
        let item = decode_follow_on(&intent).expect("decodes");
        assert_eq!(item.index_envelope_id(), index_id);
        assert_eq!(
            item.enrich_envelope_id(),
            format!("{ENVELOPE_PREFIX}{}", "a".repeat(64))
        );
        // The originator round-trips: the consumer mints under it.
        assert_eq!(item.originator, "agent:indexer");
        assert!(follow_on_intent("source-ingest:x", scope(), "agent:indexer").is_err());
        // An index commit that names no originator cannot carry a follow-on.
        assert!(follow_on_intent(&index_id, scope(), "").is_err());
        assert!(follow_on_intent(&index_id, scope(), "  ").is_err());
        let mut forged = intent.clone();
        forged.key = format!("{ENVELOPE_PREFIX}{}", "b".repeat(64));
        assert!(decode_follow_on(&forged).is_err());
    }

    /// A row written before the originator field existed decodes to no
    /// originator and is refused with the typed code — never run as a service
    /// actor (MEDULLA-PLACEMENT-R790.3).
    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn a_work_item_that_names_no_originator_is_refused_not_run_as_a_service_actor() {
        let index_id = format!("{INDEX_PREFIX}{}", "a".repeat(64));
        let mut unnamed = FollowOn {
            schema_version: FOLLOW_ON_SCHEMA,
            index_digest: digest_of(&index_id).expect("a digest").to_string(),
            scope: scope(),
            originator: String::new(),
        };
        let mut intent = follow_on_intent(&index_id, scope(), "agent:indexer")
            .expect("the named intent encodes");
        intent.payload = rmp_serde::to_vec_named(&unnamed).expect("the unnamed row encodes");
        intent.key = unnamed.enrich_envelope_id();
        let error = decode_follow_on(&intent).expect_err("the unnamed row is refused");
        assert!(
            error.starts_with("REPOSITORY_ENRICH_NO_ORIGINATOR"),
            "the refusal names the typed code, got {error}"
        );
        unnamed.originator = "agent:indexer".into();
        intent.payload = rmp_serde::to_vec_named(&unnamed).expect("the named row encodes");
        intent.key = unnamed.enrich_envelope_id();
        let decoded = decode_follow_on(&intent).expect("the named row decodes");
        assert_eq!(decoded.originator, "agent:indexer");
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[cfg(feature = "jobs")]
    #[test]
    fn the_follow_on_mints_its_originator_with_the_rows_scope_set() {
        use medulla_jobs::actor_authority::{actor_authority, REPOSITORY_ENRICH_SCOPES};
        use medulla_server_request_identity::authority_context::VerifiedRequestContext;

        // The registry set is the classification table's Repository enrich
        // index follow-on row.
        assert_eq!(
            REPOSITORY_ENRICH_SCOPES,
            &["graph:write", "ingest:write", "repository:enrich:commit"]
        );

        // The originator record is the work item's `originator` — the principal
        // that ran the index commit, bound to the work item's tenant.
        let authority = actor_authority("agent:indexer", "tenant-a", REPOSITORY_ENRICH_SCOPES)
            .expect("the originator's record captures");
        assert_eq!(authority.originator, "agent:indexer");
        assert_eq!(authority.tenant, "tenant-a");
        let mut row_scopes: Vec<String> = REPOSITORY_ENRICH_SCOPES
            .iter()
            .map(|scope| (*scope).to_string())
            .collect();
        row_scopes.sort();
        assert_eq!(
            authority.scopes, row_scopes,
            "the record holds the row's set"
        );

        // The runner's mint gives the originator its own context: principal and
        // agent id the originator, the record's tenant and scopes, the
        // enrichment service as acting host and first delegation link.
        let runner = format!("service:{SERVICE}");
        let context = VerifiedRequestContext::acting_for_job(&authority, &runner);
        assert_eq!(context.agent_id(), context.principal());
        assert_eq!(context.agent_id(), "agent:indexer");
        assert_eq!(context.tenant(), "tenant-a");
        assert_eq!(context.claims().scopes, authority.scopes);
        assert_eq!(
            context.claims().delegation,
            vec![runner.clone(), "agent:indexer".to_string()]
        );
        assert_eq!(
            context.acting_host().map(|host| host.principal.as_str()),
            Some(runner.as_str())
        );

        // An empty originator is refused, never fabricated into an actor.
        assert!(actor_authority("", "tenant-a", REPOSITORY_ENRICH_SCOPES).is_err());
        assert!(actor_authority("agent:indexer", "", REPOSITORY_ENRICH_SCOPES).is_err());
    }
}
