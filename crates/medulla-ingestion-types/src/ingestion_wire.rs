//! Pure-data result bodies of the `ingestion` contract domain: the source-code parse
//! and repository-index graphs, the screen-observation graph, and discovery hits.
//!
//! They live here, at the bottom of the crate DAG, so the result contract
//! (`result_contract::ingestion`) can name the exact body a handler encodes; the
//! parsers and the screen enrichment (`medulla-compute`) re-export them.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use medulla_method_contract::contract::BoundedVec;

pub const MAX_INDEX_DIAGNOSTICS_PER_FILE: usize = 8;

/// Per-file disposition produced by [`IndexResult`].  It is deliberately
/// separate from `ParseResult`: an unsupported parser capability and a source
/// file containing no declarations are not the same outcome.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum IndexFileVerdict {
    Success,
    Unsupported,
    Error,
}

/// One bounded, machine-readable diagnostic for a repository-index input.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IndexDiagnostic {
    pub code: String,
    pub message: String,
}

/// The exact outcome of one input file in an `IndexRepository` batch.
///
/// Outcomes are returned one-for-one and in the same order as the submitted
/// files. Both digests use the canonical `sha256:<lowercase-hex>` spelling.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IndexFileOutcome {
    pub file_path: String,
    #[serde(rename = "status")]
    pub verdict: IndexFileVerdict,
    pub content_digest: String,
    pub parser_capability_digest: String,
    /// Bounded by the engine. The current parser emits at most one diagnostic
    /// for an input, while the vector leaves room for richer parsers without a
    /// wire-shape change.
    pub diagnostics: BoundedVec<IndexDiagnostic, MAX_INDEX_DIAGNOSTICS_PER_FILE>,
}

/// Engine-only evidence for the native ingestion rungs of one content+grammar
/// unit. This never crosses the wire: callers cannot claim that a rung ran or
/// abstained to gain access to a more expensive stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeRungEvidence {
    pub content_digest: String,
    pub parser_capability_digest: String,
    pub verdict: IndexFileVerdict,
    pub extracted_facts: usize,
    pub inferred_facts: usize,
    pub derived_facts: usize,
    pub symbol_resolution_completed: bool,
    pub statistical_completed: bool,
}

/// An extracted graph node: the shape the AST and screen enrichments share, so the
/// caller's persist path is one.
#[derive(Serialize, Deserialize, Debug)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[derive(Clone)]
// Clone is derived so a delta can rebind reused artifacts without reparsing.
pub struct ExtractedNode {
    pub node_id: String,
    pub node_type: String,
    pub properties: HashMap<String, String>,
}

/// An extracted graph edge.
#[derive(Serialize, Deserialize, Debug)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[derive(Clone)]
// Clone is derived so a delta can rebind reused artifacts without reparsing.
pub struct ExtractedEdge {
    pub source: String,
    pub target: String,
    pub edge_type: String,
    pub properties: HashMap<String, String>,
}

/// Result of `Method::ParseFile`, and one entry of `Method::ParseFiles`: the raw,
/// unresolved symbol graph of one source file.
#[derive(Serialize, Deserialize, Debug)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ParseResult {
    pub nodes: Vec<ExtractedNode>,
    pub edges: Vec<ExtractedEdge>,
    pub symbols_extracted: usize,
}

/// Resolved, cross-file symbol graph for a batch of files — the response shape
/// of the `IndexRepository` RPC. Unlike `ParseFiles` (one raw `ParseResult` per
/// file), this is a SINGLE merged graph whose `calls`/`inherits`/`realizes`/
/// `depends_on` edges point at real node ids.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IndexResult {
    /// Every SYMBOL node across all files — ONE row per declaration site, never
    /// deduplicated. The doc used to claim "deduplicated by node id" and
    /// `collect_result_nodes` never did it; the DOC was the wrong half. Under the
    /// old content-addressed id, deduplicating would have been a data-loss bug:
    /// byte-identical declarations shared an id but not their facts (`file_path`,
    /// `line`, byte range), so collapsing them would have thrown away every
    /// occurrence but the first. Ids are now per-occurrence
    /// (CONCEPT:MEDULLA-KG.compute.symbol-occurrence-id), so uniqueness holds by
    /// construction and there is nothing left to dedupe — provided the batch
    /// carries each file path once, which is the caller's contract (a path
    /// repeated in `files` is parsed twice and would repeat its ids). The
    /// internal `call_sites` resolution-input property is stripped before return.
    pub nodes: Vec<ExtractedNode>,
    /// `IMPLEMENTS` (file→symbol) + resolved `calls` (symbol→symbol) + `inherits`/
    /// `realizes` (class→class) + resolved `depends_on` (file→file). Raw unresolved
    /// `calls_raw`/`depends_on_raw` edges are dropped — they're superseded here.
    pub edges: Vec<ExtractedEdge>,
    pub symbols_extracted: usize,
    /// Successfully parsed inputs. This is not the submitted batch size: see
    /// `file_outcomes` for unsupported and failed inputs.
    pub files_parsed: usize,
    /// Exactly one outcome per submitted file, in input order. An unsupported
    /// extension is explicit and never represented as an empty success.
    pub file_outcomes: Vec<IndexFileOutcome>,
    #[serde(skip)]
    #[cfg_attr(feature = "contract-schema", schemars(skip))]
    pub native_rung_evidence: Vec<NativeRungEvidence>,
    /// Call sites bound to a definition (numerator of call-resolution coverage).
    pub calls_resolved: usize,
    /// Call sites seen but not bound (external/stdlib/ambiguous) — the remainder.
    pub calls_unresolved: usize,
    /// Of `calls_resolved`, those bound by receiver/class scope (CONCEPT:MEDULLA-KG.compute.type-scope-resolved-call).
    pub calls_scope_resolved: usize,
    /// Of `calls_resolved`, those disambiguated by argument-count match.
    pub calls_type_resolved: usize,
    /// Class→base `inherits` edges emitted.
    pub inherits_edges: usize,
    /// Class→interface `realizes` edges emitted.
    pub realizes_edges: usize,
    /// Model-free `similar_to` edges emitted (CONCEPT:MEDULLA-KG.compute.model-free-similar-code).
    pub similar_edges: usize,
    /// Import statements bound to an in-batch file.
    pub imports_resolved: usize,
    /// Import statements seen but not bound (external packages, unknown layout).
    pub imports_unresolved: usize,
}

/// Upper bound on refs one branch-aware `IndexRepository` batch may declare.
pub const MAX_INDEX_SCOPE_REFS: usize = 4_096;
/// Upper bound on ref memberships (or tombstones) in one branch-aware batch.
pub const MAX_INDEX_SCOPE_FILE_VERSIONS: usize = 262_144;

/// Upper bound on commits one branch-aware `IndexRepository` batch may carry.
pub const MAX_INDEX_SCOPE_COMMITS: usize = 100_000;
/// Upper bound on the file changes of one commit in an index scope.
pub const MAX_INDEX_COMMIT_CHANGES: usize = 1_024;

/// How a commit changed one file.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum IndexChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
}

/// One file a commit changed, with its line counts.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IndexCommitChange {
    pub path: String,
    pub kind: IndexChangeKind,
    pub added_lines: u32,
    pub removed_lines: u32,
}

/// One commit of the repository history (MEDULLA-REPO-INGEST-R601.3). The
/// digest is a lowercase 40- or 64-hex commit id.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IndexCommit {
    pub digest: String,
    pub author: String,
    pub timestamp_ms: u64,
    #[serde(default)]
    pub parents: Vec<String>,
    #[serde(default)]
    pub changes: BoundedVec<IndexCommitChange, MAX_INDEX_COMMIT_CHANGES>,
}

/// Whether a declared ref still exists at the indexed revision (EH-280).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum IndexRefPresence {
    /// The ref resolves to `revision_id`; its memberships ride in `file_versions`.
    Live,
    /// The ref no longer exists; `revision_id` is the last admitted revision and
    /// every prior membership arrives as a tombstone.
    Deleted,
}

/// One branch/tag ref pinned to an immutable commit.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IndexRef {
    pub ref_name: String,
    /// Lowercase 40- or 64-hex Git commit id, never a mutable ref name.
    pub revision_id: String,
    #[serde(rename = "status")]
    pub presence: IndexRefPresence,
}

/// `ref_name` contains `path` bound to the blob whose content digest is
/// `blob_digest` (`sha256:<hex>`). The blob may have been submitted in this
/// batch or in an earlier one: a `:FileVersion` needs only the digest.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IndexFileVersion {
    pub ref_name: String,
    pub path: String,
    pub blob_digest: String,
}

/// Upper bound on the delta entries of one bounded incremental index job.
pub const MAX_INDEX_DELTA_PATHS: usize = 262_144;

/// One added or modified path of a bounded incremental index delta
/// (MEDULLA-REPO-INGEST-R006.4): its parse artifacts arrive fresh with the
/// delta and bind to `path`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IndexDeltaChange {
    pub path: String,
    pub blob_digest: String,
}

/// One renamed path: the artifact under `from` rebinds to the target
/// generation under `to` and reuses its parse artifact.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IndexDeltaRename {
    pub from: String,
    pub to: String,
}

/// The bounded incremental index delta of one `IndexRepository` job
/// (MEDULLA-REPO-INGEST-R006.4). `base_revision` names the base the target
/// generation chains from; a mismatch refuses with `INDEX_BASE_MISMATCH`
/// before any write. Paths in `added`, `modified`, `deleted` and `renamed`
/// are disjoint; every other path reuses its parse artifacts unchanged.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IndexDelta {
    pub base_revision: String,
    pub target_revision: String,
    #[serde(default)]
    pub added: BoundedVec<IndexDeltaChange, MAX_INDEX_DELTA_PATHS>,
    #[serde(default)]
    pub modified: BoundedVec<IndexDeltaChange, MAX_INDEX_DELTA_PATHS>,
    #[serde(default)]
    pub deleted: BoundedVec<String, MAX_INDEX_DELTA_PATHS>,
    #[serde(default)]
    pub renamed: BoundedVec<IndexDeltaRename, MAX_INDEX_DELTA_PATHS>,
}

/// `path` (bound to `prior_blob_digest`) left `ref_name` since the preceding
/// admitted revision; `successor_path` names the rename target when known.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IndexTombstone {
    pub ref_name: String,
    pub path: String,
    pub prior_blob_digest: String,
    #[serde(default)]
    pub successor_path: Option<String>,
}

/// Branch-aware, blob-deduplicated scope of one `IndexRepository` batch
/// (EH-280). With a scope, each submitted file is ONE unique blob (named by
/// one of the paths it occurs at): the engine parses it exactly once, attaches
/// its symbols to `:Blob`, and projects `:FileVersion` (path + blob) and
/// `:Branch -> :FileVersion` membership for every ref in the batch.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IndexRepositoryScope {
    pub repository_id: String,
    pub refs: BoundedVec<IndexRef, MAX_INDEX_SCOPE_REFS>,
    #[serde(default)]
    pub file_versions: BoundedVec<IndexFileVersion, MAX_INDEX_SCOPE_FILE_VERSIONS>,
    #[serde(default)]
    pub tombstones: BoundedVec<IndexTombstone, MAX_INDEX_SCOPE_FILE_VERSIONS>,
    /// Commit history to enrich. Absent means no history.
    #[serde(default)]
    pub commits: BoundedVec<IndexCommit, MAX_INDEX_SCOPE_COMMITS>,
    /// The branch of the branch registry whose changeset chain the index reads for
    /// requirement citations (MEDULLA-SDLC-R014.3). Absent means the repository's
    /// default branch, `main`. `refs` are git ref names and are not read here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// Result of `Method::ObserveScreen`: one captured frame as session/frame/UI-element
/// graph entities.
#[derive(Serialize, Deserialize, Debug)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ScreenObservationResult {
    /// The session node + the frame node + one node per UI element.
    pub nodes: Vec<ExtractedNode>,
    /// session-`hasObservation`->frame, frame-`hasElement`->element, and
    /// prevframe-`succeededBy`->frame (only when the frame actually changed).
    pub edges: Vec<ExtractedEdge>,
    pub frame_id: String,
    pub width: u32,
    pub height: u32,
    /// FNV-1a hash of the PNG bytes — the caller passes it back as `prev_hash`.
    pub hash: u64,
    /// False when the frame is byte-identical to the previous one (no visual change).
    pub changed: bool,
    pub element_count: usize,
}

/// One ranked node of `Method::Discover`, hydrated with its human-readable text.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DiscoverHit {
    pub id: String,
    /// The node's `name`, or its id when it has none.
    pub name: String,
    pub description: String,
    #[serde(rename = "type")]
    pub node_type: String,
    /// Combined keyword + semantic score.
    pub score: f32,
    /// Seed-to-hit node ids when the hit was reached by neighbour expansion
    /// (MEDULLA-FEDERATED-QUERY-R090.8, R090.1); empty for a fused seed hit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hop_path: Vec<String>,
    /// The rank this hit held in each retrieval arm that returned it (R090.1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arm_ranks: Vec<ArmRank>,
    /// The recency multiplier applied to the fused score; `1.0` when none applied.
    #[serde(default = "neutral_boost")]
    pub recency_boost: f32,
    /// Source URL when the hit is a web Document (MEDULLA-FEDERATED-QUERY-R653.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Unix seconds at which the web Document was retrieved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retrieved_at: Option<i64>,
    /// The backend that produced the web Document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    /// SHA-256 of the query that found the web Document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query_digest: Option<String>,
    /// MEDULLA-FEDERATED-QUERY-R705.5: the learned feedback boost added to this hit's
    /// calibrated score; `0.0` (and omitted from the wire) when no feedback applied.
    #[serde(default, skip_serializing_if = "is_zero_boost")]
    pub boost: f32,
}

fn neutral_boost() -> f32 {
    1.0
}

fn is_zero_boost(boost: &f32) -> bool {
    *boost == 0.0
}

/// Longest `query_text` a `Discover` request may carry, in bytes (R090.1).
pub const DISCOVER_QUERY_TEXT_MAX_BYTES: usize = 2048;
/// Deepest neighbour expansion a `Discover` request may ask for (R090.1).
pub const DISCOVER_HOPS_MAX: u32 = 2;
/// Wire code of a `deep` request with no expansion provider installed (R090.4).
pub const DISCOVER_PLANNER_UNCONFIGURED: &str = "DISCOVER_PLANNER_UNCONFIGURED";
/// Wire code of a request text above [`DISCOVER_QUERY_TEXT_MAX_BYTES`] (R651.4).
pub const QUERY_TEXT_TOO_LONG: &str = "QUERY_TEXT_TOO_LONG";
/// Wire code of a request or provider answer above the expansion fan-out (R651.4).
pub const EXPANSION_FANOUT_EXCEEDED: &str = "EXPANSION_FANOUT_EXCEEDED";
/// Wire code of an expansion request with no provider installed (R651.4).
pub const EXPANSION_PROVIDER_UNCONFIGURED: &str = "EXPANSION_PROVIDER_UNCONFIGURED";
/// Wire code of a provider failure; the message carries its error text (R651.4).
pub const EXPANSION_PROVIDER_FAILED: &str = "EXPANSION_PROVIDER_FAILED";

/// Wire code of a seed that is absent or hidden from the caller; the one code for both
/// causes, so a caller cannot probe hidden ids (MEDULLA-FEDERATED-QUERY-R741.2).
pub const SEED_NOT_VISIBLE: &str = "SEED_NOT_VISIBLE";
/// Wire code of a request with more than [`DISCOVER_SEEDS_MAX`] seeds (R741.2).
pub const SEED_LIMIT_EXCEEDED: &str = "SEED_LIMIT_EXCEEDED";
/// Wire code of a hop filter with an oversized list, an empty entry or a language that is
/// not a BCP 47 tag (R741.2).
pub const HOP_FILTER_INVALID: &str = "HOP_FILTER_INVALID";
/// Most caller seeds one `Discover` request names (R741.1).
pub const DISCOVER_SEEDS_MAX: usize = 64;
/// Longest seed id or filter entry, in bytes (R741.1).
pub const DISCOVER_SEED_MAX_BYTES: usize = 512;
/// Most entries one list of a [`HopFilter`] holds (R741.1).
pub const HOP_FILTER_LIST_MAX: usize = 32;

/// A per-hop restriction of the neighbour walk (MEDULLA-FEDERATED-QUERY-R741.1). Each axis
/// only narrows what row-level security already allows; an empty list or an absent value
/// restricts nothing on that axis.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct HopFilter {
    /// Node labels (the node `type`) a neighbour may carry.
    #[serde(default)]
    pub node_labels: Vec<String>,
    /// Edge labels (the edge `relationship`) a hop may follow.
    #[serde(default)]
    pub edge_labels: Vec<String>,
    /// The named graph a neighbour must belong to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph: Option<String>,
    /// The BCP 47 language tag a literal neighbour must carry; a literal with no tag stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// Whether `tag` is a well-formed BCP 47 language tag: one to eight alphanumeric characters
/// per hyphen-separated subtag, the first subtag two to eight letters.
pub fn is_bcp47_tag(tag: &str) -> bool {
    let mut subtags = tag.split('-');
    let Some(primary) = subtags.next() else {
        return false;
    };
    if !(2..=8).contains(&primary.len()) || !primary.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    subtags.all(|subtag| {
        (1..=8).contains(&subtag.len()) && subtag.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

impl HopFilter {
    /// Whether the filter restricts no axis.
    pub fn is_empty(&self) -> bool {
        self.node_labels.is_empty()
            && self.edge_labels.is_empty()
            && self.graph.is_none()
            && self.language.is_none()
    }

    /// Check every bound of the filter; the error is the detail of `HOP_FILTER_INVALID`.
    pub fn validate(&self) -> Result<(), String> {
        for (axis, list) in [
            ("node_labels", &self.node_labels),
            ("edge_labels", &self.edge_labels),
        ] {
            if list.len() > HOP_FILTER_LIST_MAX {
                return Err(format!(
                    "{axis} holds {} entries; the limit is {HOP_FILTER_LIST_MAX}",
                    list.len()
                ));
            }
            if list
                .iter()
                .any(|entry| entry.is_empty() || entry.len() > DISCOVER_SEED_MAX_BYTES)
            {
                return Err(format!(
                    "{axis} holds an empty entry or one above {DISCOVER_SEED_MAX_BYTES} bytes"
                ));
            }
        }
        if self
            .graph
            .as_ref()
            .is_some_and(|graph| graph.is_empty() || graph.len() > DISCOVER_SEED_MAX_BYTES)
        {
            return Err("graph is empty or above the entry limit".into());
        }
        if self
            .language
            .as_deref()
            .is_some_and(|language| !is_bcp47_tag(language))
        {
            return Err("language is not a BCP 47 tag".into());
        }
        Ok(())
    }
}

/// How a `Discover` request plans its arms (R090.1).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DiscoverMode {
    /// One weighted blend of the semantic and keyword signals.
    #[default]
    Standard,
    /// Expansions from the one expansion port, one semantic arm each, fused by rank.
    Deep,
}

/// The retrieval arm a rank belongs to.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DiscoverArm {
    Semantic,
    Keyword,
    Expansion,
}

/// A hit's 1-based rank in one arm.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ArmRank {
    pub arm: DiscoverArm,
    pub rank: u32,
}

/// What produced one expansion: its text digest and the provider identity (R090.5).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ExpansionEvidence {
    /// SHA-256 of the expansion text, 64 lowercase hex characters.
    pub digest: String,
    /// `hypothetical`, `sub_query` or `perspective`.
    pub kind: String,
    pub provider_id: String,
    pub provider_revision: String,
    /// Digest of the scoped adapter that re-aimed this expansion's vector
    /// (MEDULLA-FEDERATED-QUERY-R090.7); `None` when no adapter is active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter_digest: Option<String>,
}

/// Why a `deep` plan answered as `standard`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DiscoverDegraded {
    /// The provider failed; `message` is its error text.
    ProviderFailed { message: String },
}

/// Structured filters lifted out of a query text: `key:value` tokens with keys `type`,
/// `source`, `tag`, `after` and `before` (MEDULLA-FEDERATED-QUERY-R651.1, R651.5).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct QueryFilters {
    pub types: Vec<String>,
    pub sources: Vec<String>,
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
}

/// A subject-relation-object reading of a query (MEDULLA-FEDERATED-QUERY-R651.1, R651.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RelationalIntent {
    pub subject: String,
    pub relation: String,
    pub object: String,
}

/// What the model-free analysis read out of a `deep` request's text (R651.5).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DiscoverAnalysis {
    pub filters: QueryFilters,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<RelationalIntent>,
}

/// The plan a `Discover` answer was produced by (R090.1, R090.4, R090.5).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DiscoverPlan {
    #[serde(default)]
    pub expansions: Vec<ExpansionEvidence>,
    /// Set when a `deep` request degraded to `standard` (`provider_failed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub degraded: Option<DiscoverDegraded>,
    /// The parsed filters and relational intent of a `deep` request's text (R651.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<DiscoverAnalysis>,
    /// Candidates dropped because their source declares `access_mode: checked_at_read`
    /// (MEDULLA-FEDERATED-QUERY-R703.7). `Discover` makes no remote call; callers who
    /// need those records use `ContextCompile`.
    #[serde(default, skip_serializing_if = "is_zero_count")]
    pub unchecked_excluded: u64,
}

fn is_zero_count(count: &u64) -> bool {
    *count == 0
}

/// The planner fields of a `Discover` request, checked as one unit (R090.1, R090.4).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoverPlanRequest {
    pub query_text: Option<String>,
    pub mode: DiscoverMode,
    pub as_of: Option<i64>,
    pub hops: u32,
    /// Caller seeds that replace arm retrieval (MEDULLA-FEDERATED-QUERY-R741.1).
    pub seed_ids: Vec<String>,
    /// The per-hop restriction of the neighbour walk (R741.1).
    pub hop_filter: Option<HopFilter>,
}

/// A planner field outside its bound; the wire code names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoverRefusal {
    /// `INVALID_ARGUMENT`: `hops` above [`DISCOVER_HOPS_MAX`] or `as_of` before the epoch.
    InvalidArgument { detail: String },
    /// `QUERY_TEXT_TOO_LONG`: `query_text` above [`DISCOVER_QUERY_TEXT_MAX_BYTES`].
    QueryTextTooLong { bytes: usize },
    /// `SEED_LIMIT_EXCEEDED`: more than [`DISCOVER_SEEDS_MAX`] seeds (R741.2).
    SeedLimitExceeded { count: usize },
    /// `HOP_FILTER_INVALID`: an oversized list, an empty entry or a language that is not a
    /// BCP 47 tag (R741.2).
    HopFilterInvalid { detail: String },
}

impl DiscoverRefusal {
    /// The wire code of this refusal.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidArgument { .. } => "INVALID_ARGUMENT",
            Self::QueryTextTooLong { .. } => QUERY_TEXT_TOO_LONG,
            Self::SeedLimitExceeded { .. } => SEED_LIMIT_EXCEEDED,
            Self::HopFilterInvalid { .. } => HOP_FILTER_INVALID,
        }
    }
}

impl std::fmt::Display for DiscoverRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidArgument { detail } => write!(f, "{detail}"),
            Self::QueryTextTooLong { bytes } => write!(
                f,
                "query_text is {bytes} bytes; the limit is {DISCOVER_QUERY_TEXT_MAX_BYTES}"
            ),
            Self::SeedLimitExceeded { count } => {
                write!(f, "{count} seeds; the limit is {DISCOVER_SEEDS_MAX}")
            }
            Self::HopFilterInvalid { detail } => write!(f, "{detail}"),
        }
    }
}

impl DiscoverPlanRequest {
    /// Refuse a planner field outside its bound before any retrieval runs.
    pub fn validate(&self) -> Result<(), DiscoverRefusal> {
        if self.hops > DISCOVER_HOPS_MAX {
            return Err(DiscoverRefusal::InvalidArgument {
                detail: format!("hops {} is above {DISCOVER_HOPS_MAX}", self.hops),
            });
        }
        if self.as_of.is_some_and(|t| t < 0) {
            return Err(DiscoverRefusal::InvalidArgument {
                detail: "as_of is before the unix epoch".into(),
            });
        }
        if let Some(text) = &self.query_text {
            if text.len() > DISCOVER_QUERY_TEXT_MAX_BYTES {
                return Err(DiscoverRefusal::QueryTextTooLong { bytes: text.len() });
            }
        }
        if self.seed_ids.len() > DISCOVER_SEEDS_MAX {
            return Err(DiscoverRefusal::SeedLimitExceeded {
                count: self.seed_ids.len(),
            });
        }
        if let Some(filter) = &self.hop_filter {
            filter
                .validate()
                .map_err(|detail| DiscoverRefusal::HopFilterInvalid { detail })?;
        }
        Ok(())
    }
}

/// One class of an [`InstanceProfile`]: its IRI and how many instances the sample held.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProfileClass {
    pub iri: String,
    pub instances: u64,
}

/// A datatype property of an [`InstanceProfile`]: its class, its XSD datatype and the share of the
/// class's instances that carry it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProfileDatatypeProperty {
    pub iri: String,
    pub class: String,
    pub datatype: String,
    /// In `[0, 1]`; a value outside it is clamped.
    pub presence: f64,
}

/// An object property of an [`InstanceProfile`]: its domain class, its range class and how many
/// times the sample used it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProfileObjectProperty {
    pub iri: String,
    pub domain: String,
    pub range: String,
    pub usage: u64,
}

/// What an SDK worker measured over sample solutions of a source (MEDULLA-INGEST-WORKER-R002.8).
/// `draft_from_profile` turns it into a draft ontology proposal.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct InstanceProfile {
    #[serde(default)]
    pub classes: Vec<ProfileClass>,
    #[serde(default)]
    pub datatype_properties: Vec<ProfileDatatypeProperty>,
    #[serde(default)]
    pub object_properties: Vec<ProfileObjectProperty>,
}

/// Longest `unit_text` of an [`OntologySliceRequest`], in bytes (MEDULLA-INGEST-WORKER-R913.1).
pub const ONTOLOGY_SLICE_UNIT_MAX_BYTES: usize = 65_536;
/// Classes a slice returns when the request names no `max_classes`.
pub const ONTOLOGY_SLICE_DEFAULT_CLASSES: u32 = 32;
/// Most classes one slice may ask for.
pub const ONTOLOGY_SLICE_MAX_CLASSES: u32 = 256;
/// Most floats one `unit_embedding` may hold.
pub const ONTOLOGY_SLICE_EMBEDDING_MAX_DIMENSIONS: usize = 8_192;

fn default_slice_classes() -> u32 {
    ONTOLOGY_SLICE_DEFAULT_CLASSES
}

/// What the SDK worker sends for one text unit of an extraction run
/// (MEDULLA-INGEST-WORKER-R913.1): the unit, its embedding when the worker holds one, and the most
/// classes it wants back.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct OntologySliceRequest {
    /// The text the classes are scored against: 1 to [`ONTOLOGY_SLICE_UNIT_MAX_BYTES`] bytes.
    pub unit_text: String,
    /// The unit's vector in the space of the engine's text embedder. Absent: lexical scoring only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit_embedding: Option<Vec<f32>>,
    /// 1 to [`ONTOLOGY_SLICE_MAX_CLASSES`]; default [`ONTOLOGY_SLICE_DEFAULT_CLASSES`].
    #[serde(default = "default_slice_classes")]
    pub max_classes: u32,
    /// A held ontology proposal to slice instead of the tenant ontology, so a sample extraction
    /// uses the proposal (MEDULLA-INGEST-WORKER-R913.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal_id: Option<String>,
}

impl OntologySliceRequest {
    /// The refusal detail of an argument outside its bound (wire code `INVALID_ARGUMENT`,
    /// MEDULLA-INGEST-WORKER-R913.2). Checked before the ontology is read.
    pub fn validate(&self) -> Result<(), String> {
        if self.unit_text.trim().is_empty() {
            return Err("unit_text must not be empty".to_string());
        }
        if self.unit_text.len() > ONTOLOGY_SLICE_UNIT_MAX_BYTES {
            return Err(format!(
                "unit_text is {} bytes; the limit is {ONTOLOGY_SLICE_UNIT_MAX_BYTES}",
                self.unit_text.len()
            ));
        }
        if !(1..=ONTOLOGY_SLICE_MAX_CLASSES).contains(&self.max_classes) {
            return Err(format!(
                "max_classes {} is outside 1 to {ONTOLOGY_SLICE_MAX_CLASSES}",
                self.max_classes
            ));
        }
        if let Some(embedding) = &self.unit_embedding {
            if embedding.is_empty() || embedding.len() > ONTOLOGY_SLICE_EMBEDDING_MAX_DIMENSIONS {
                return Err(format!(
                    "unit_embedding must hold 1 to {ONTOLOGY_SLICE_EMBEDDING_MAX_DIMENSIONS} values"
                ));
            }
            if embedding.iter().any(|value| !value.is_finite()) {
                return Err("unit_embedding must hold finite values".to_string());
            }
        }
        Ok(())
    }
}

/// One class of an [`OntologySlice`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SliceClass {
    pub iri: String,
    /// The `rdfs:label`, or the local name when the class has none.
    pub label: String,
    /// The `rdfs:comment`, or empty.
    pub description: String,
    /// The `rdfs:label` and `skos:altLabel` values, at most 8 (MEDULLA-INGEST-WORKER-R913.5).
    #[serde(default)]
    pub labels: Vec<String>,
    /// The `rdfs:comment`, at most 1,024 bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// One property of an [`OntologySlice`], with the classes it connects.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SliceProperty {
    pub iri: String,
    pub label: String,
    /// The `rdfs:domain` classes, sorted.
    pub domains: Vec<String>,
    /// The `rdfs:range` classes or datatypes, sorted.
    pub ranges: Vec<String>,
    /// The `rdfs:comment`, at most 1,024 bytes (MEDULLA-INGEST-WORKER-R913.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// An XSD IRI from `rdfs:range` or `sh:datatype`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datatype: Option<String>,
    /// The stricter `sh:minCount` of the shapes targeting the property's classes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_count: Option<u32>,
    /// The stricter `sh:maxCount`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_count: Option<u32>,
    /// The `sh:in` values, at most 64.
    #[serde(default)]
    pub allowed_values: Vec<String>,
}

/// The classes and properties of the tenant ontology that one text unit needs
/// (MEDULLA-INGEST-WORKER-R913.1).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct OntologySlice {
    /// At most `max_classes` classes, best match first; every class of the ontology, in IRI order,
    /// when `bypassed`.
    pub classes: Vec<SliceClass>,
    /// Every property whose domain or range is a returned class or a superclass of one, in IRI order.
    pub properties: Vec<SliceProperty>,
    /// True when the ontology holds `max_classes` classes or fewer, so the slice is all of it.
    pub bypassed: bool,
    /// SHA-256 hex of the canonical JSON of the slice without this field
    /// (MEDULLA-INGEST-WORKER-R913.5).
    #[serde(default)]
    pub slice_digest: String,
}

/// Branch-aware `IndexRepository` fixtures shared by medulla-compute's projection
/// tests and the root crate's durable repository-index test (EH-280). Enabled by
/// the `test-support` feature, because `cfg(test)` does not cross a crate boundary.
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures {
    use super::{IndexFileVersion, IndexRef, IndexRefPresence};

    /// A live ref whose revision id is `revision` repeated to a 40-hex git id.
    pub fn live_ref(name: &str, revision: char) -> IndexRef {
        IndexRef {
            ref_name: name.to_string(),
            revision_id: revision.to_string().repeat(40),
            presence: IndexRefPresence::Live,
        }
    }

    /// One file version on `ref_name` at `path`, pinned to `blob_digest`.
    pub fn file_version(ref_name: &str, path: &str, blob_digest: String) -> IndexFileVersion {
        IndexFileVersion {
            ref_name: ref_name.to_string(),
            path: path.to_string(),
            blob_digest,
        }
    }
}
