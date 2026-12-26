//! Core unified-query wire AST types.

#[cfg(feature = "query")]
use serde::{Deserialize, Serialize};

#[cfg(feature = "query")]
use super::{AttributionInput, AttributionMethod, AttributionValue};
#[cfg(feature = "query")]
use medulla_method_contract::contract::BoundedVec;

/// MEDULLA-FEDERATED-QUERY-R040.1.1: the most predicates one constraint list carries.
#[cfg(feature = "query")]
pub const MAX_RETRIEVAL_PREDICATES: usize = 64;
/// MEDULLA-FEDERATED-QUERY-R040.1.1: the most values one `IN` predicate carries.
#[cfg(feature = "query")]
pub const MAX_PREDICATE_VALUES: usize = 256;

#[cfg(feature = "stream")]
use super::CepPatternSpec;
#[cfg(feature = "federation")]
use super::ForeignSourceSpec;
#[cfg(feature = "probabilistic")]
use super::ProbQuery;
#[cfg(feature = "geo")]
use super::SpatialOpKind;
#[cfg(feature = "tensor")]
use super::TensorOpKind;
#[cfg(feature = "timeseries")]
use super::{FuseClock, FuseStream};

/// MEDULLA-FEDERATED-QUERY-R731: the latency class a `UnifiedQuery` or `Sparql` declares. An
/// `Interactive` query reads only materialized entailments within a node budget; an
/// `Analytical` query runs as a durable job and stores its result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum LatencyClass {
    #[default]
    Interactive,
    Analytical,
}

impl LatencyClass {
    /// `true` for the default class, so the wire omits it and old bodies stay byte-identical.
    pub fn is_interactive(&self) -> bool {
        matches!(self, Self::Interactive)
    }
}

/// A simple equality / range predicate over a node property, compiled to a SQL
/// `WHERE` fragment and evaluated by the DataFusion FILTER leg in `medulla-plan`.
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum Pred {
    /// `prop == value` (string compare on the JSON-stringified value).
    Eq { prop: String, value: String },
    /// `prop > n` (numeric).
    GtNum { prop: String, n: f64 },
    /// `prop < n` (numeric).
    LtNum { prop: String, n: f64 },
    /// `prop <op> value` over a TYPED scalar (UQL predicate algebra, UQL-01). The three
    /// legacy forms above stay the canonical spelling of what they express —
    /// `Cmp{Eq,Str}` ≡ `Eq`, `Cmp{Gt,Num}` ≡ `GtNum`, `Cmp{Lt,Num}` ≡ `LtNum` (the UQL
    /// parser never emits those three `Cmp` shapes; `medulla_uql::canonicalize` rewrites
    /// them) — so the wire keeps ONE encoding per meaning. A `Num` compares numerically
    /// and a `Bool` as a boolean, never as their JSON text.
    Cmp {
        prop: String,
        op: CmpOp,
        value: PredLiteral,
    },
    /// `prop IN (v, …)` — membership in a typed literal list (non-empty).
    In {
        prop: String,
        values: Vec<PredLiteral>,
    },
    /// `prop BETWEEN lo AND hi` — inclusive on both ends (SQL semantics).
    Between {
        prop: String,
        lo: PredLiteral,
        hi: PredLiteral,
    },
    /// `prop IS NULL` — the property is absent or JSON `null`. `IS NOT NULL` is
    /// `Not { IsNull }` (one encoding).
    IsNull { prop: String },
    /// Conjunction of at least two predicates (a parenthesised `AND` group). A top-level
    /// `WHERE a AND b` stays the flat `Filter.preds` list; this node exists so a
    /// conjunction can sit under `Or`/`Not`.
    And { preds: Vec<Pred> },
    /// Disjunction of at least two predicates.
    Or { preds: Vec<Pred> },
    /// Negation.
    Not { pred: Box<Pred> },
    /// DOCUMENT/JSON — keep rows whose node property document satisfies a deep
    /// JSONPath predicate (CONCEPT:MEDULLA-KG.query.json-wire-roundtrip). `path` is a JSONPath (`$.a.b`, `$.a[0]`,
    /// `$.a[*]`, wildcard) evaluated against the row's decoded JSON; `op` is the
    /// existence / equality / `@>`-containment test. This is the lowered form of the
    /// Postgres JSON operators (`->`, `->>`, `@>`, `jsonb_path_query`) and a Mongo-style
    /// `$match` — see `medulla_sql::sql::classify`. Like the spatial preds it is NOT lowered
    /// to SQL (DataFusion has no JSONPath): `medulla-plan`'s FILTER leg splits it out and
    /// applies it per-row against the stored JSON, and the planner can consult medulla-core's
    /// inverted path-index for candidate selectivity. PURE serde here (a string, a small
    /// enum, and a `serde_json::Value` literal — exactly as `CepAttrPredSpec` carries),
    /// so it is present whenever `query` is on and adds NO dependency.
    JsonPath { path: String, op: JsonPathOp },
    /// SPATIAL — keep rows whose geometry (in node property `column`, stored as WKT)
    /// is spatially WITHIN the query geometry `wkt` (CONCEPT:MEDULLA-KG.ontology.singles-concept). Evaluated by
    /// medulla-geo's planar `within` in medulla-plan (behind the `geo` feature) — NOT lowered to
    /// SQL (DataFusion has no spatial), so the FILTER leg splits spatial preds out and
    /// applies them per-row against the stored geometry. Gated by `geo` (implies
    /// `query`); pure serde here (only two strings).
    #[cfg(feature = "geo")]
    SpatialWithin { column: String, wkt: String },
    /// SPATIAL — keep rows whose geometry (node property `column`, WKT) lies within
    /// planar `distance` of the query geometry `wkt` — an `ST_DWithin` (CONCEPT:MEDULLA-KG.ontology.singles-concept).
    /// Evaluated by medulla-geo's planar `distance` in medulla-plan. Gated by `geo`.
    #[cfg(feature = "geo")]
    SpatialDWithin {
        column: String,
        wkt: String,
        distance: f64,
    },
    /// SPATIAL (DE-9IM, CONCEPT:MEDULLA-KG.ontology.de-9im-relations) — keep rows whose geometry (node property `column`,
    /// WKT) is topologically related to the query geometry `wkt` per the named DE-9IM
    /// relation. Each mirrors [`Pred::SpatialWithin`] (two strings) and is evaluated per-row
    /// by medulla-geo's `predicates` in medulla-plan — NOT lowered to SQL. Gated by `geo`.
    ///
    /// `SpatialContains` = the row geometry CONTAINS the query geometry; `SpatialCovers`
    /// its boundary-inclusive superset; `SpatialTouches` boundary-only contact;
    /// `SpatialCrosses` interiors meeting in lower dimension; `SpatialOverlaps` same-dim
    /// partial overlap; `SpatialEquals` geometric equality; `SpatialDisjoint` no shared
    /// point.
    #[cfg(feature = "geo")]
    SpatialContains { column: String, wkt: String },
    #[cfg(feature = "geo")]
    SpatialCovers { column: String, wkt: String },
    #[cfg(feature = "geo")]
    SpatialTouches { column: String, wkt: String },
    #[cfg(feature = "geo")]
    SpatialCrosses { column: String, wkt: String },
    #[cfg(feature = "geo")]
    SpatialOverlaps { column: String, wkt: String },
    #[cfg(feature = "geo")]
    SpatialEquals { column: String, wkt: String },
    #[cfg(feature = "geo")]
    SpatialDisjoint { column: String, wkt: String },
}

/// A comparison operator of [`Pred::Cmp`] (UQL-01).
#[cfg(feature = "query")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum CmpOp {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
}

/// A typed predicate literal (UQL-01): the value a [`Pred::Cmp`]/[`Pred::In`]/
/// [`Pred::Between`] compares against. Typed so a number is compared as a number and a
/// string as a string — the literal's type, not its spelling, decides the comparison.
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PredLiteral {
    Str(String),
    Num(f64),
    Bool(bool),
}

/// Which way an [`Op::Expand`] follows edges (UQL-05).
#[cfg(feature = "query")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum EdgeDir {
    /// `-[..]->` — from the current rows along outgoing edges.
    Out,
    /// `<-[..]-` — along incoming edges.
    In,
    /// `-[..]-` — either direction.
    Both,
}

/// Whether a directed relationship constraint must be present or absent for a
/// candidate. The closed enum makes an unsupported quantifier fail during wire
/// decoding instead of being silently weakened by a later planner stage.
#[cfg(feature = "query")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum RelationshipQuantifier {
    Exists,
    NotExists,
}

/// A typed entity predicate used by [`RetrievalConstraints`].
///
/// The variants intentionally encode the supported operator/value shapes. In
/// particular, `In` cannot accidentally receive a scalar and comparison
/// operators cannot receive an untyped JSON value. Property type checking is
/// performed by the planner against the pinned graph schema; this wire model
/// only guarantees that the request is structurally closed and typed.
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operator", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum EntityPredicate {
    Eq {
        property: String,
        value: PredLiteral,
    },
    Ne {
        property: String,
        value: PredLiteral,
    },
    Lt {
        property: String,
        value: PredLiteral,
    },
    Le {
        property: String,
        value: PredLiteral,
    },
    Gt {
        property: String,
        value: PredLiteral,
    },
    Ge {
        property: String,
        value: PredLiteral,
    },
    In {
        property: String,
        values: BoundedVec<PredLiteral, MAX_PREDICATE_VALUES>,
    },
}

impl EntityPredicate {
    /// Validate the structural part of an entity predicate before a planner
    /// attempts schema lookup or execution.
    #[cfg(feature = "query")]
    pub fn validate(&self) -> Result<(), String> {
        let (property, values_empty) = match self {
            Self::Eq { property, .. }
            | Self::Ne { property, .. }
            | Self::Lt { property, .. }
            | Self::Le { property, .. }
            | Self::Gt { property, .. }
            | Self::Ge { property, .. } => (property, false),
            Self::In { property, values } => (property, values.is_empty()),
        };

        if property.trim().is_empty() {
            return Err("entity predicate property must not be empty".to_string());
        }
        if values_empty {
            return Err("entity IN predicate must contain at least one value".to_string());
        }
        Ok(())
    }
}

/// A directed relationship predicate evaluated against a candidate's
/// authorized graph view. `target` is itself typed and conjunctive with the
/// other entity predicates; the execution layer remains responsible for
/// authorization and graph-revision freshness.
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RelationshipPredicate {
    pub edge_kind: String,
    pub direction: EdgeDir,
    pub target: EntityPredicate,
    pub quantifier: RelationshipQuantifier,
}

impl RelationshipPredicate {
    /// Validate the structural part of a relationship predicate before the
    /// planner resolves an authorized edge set.
    #[cfg(feature = "query")]
    pub fn validate(&self) -> Result<(), String> {
        if self.edge_kind.trim().is_empty() {
            return Err("relationship predicate edge_kind must not be empty".to_string());
        }
        self.target.validate()
    }
}

/// Hard retrieval constraints bound to one graph revision. Lists are
/// conjunctive: every entity and relationship predicate must hold before a
/// candidate can reach ranking or replenishment. This is the model-only wire
/// contract; compilation, tenant authorization, and stale-revision refusal
/// belong to the planner.
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RetrievalConstraints {
    pub graph_revision: u64,
    #[serde(default)]
    pub entity_predicates: BoundedVec<EntityPredicate, MAX_RETRIEVAL_PREDICATES>,
    #[serde(default)]
    pub relationship_predicates: BoundedVec<RelationshipPredicate, MAX_RETRIEVAL_PREDICATES>,
}

impl RetrievalConstraints {
    /// Validate structural constraints before schema and graph authorization.
    #[cfg(feature = "query")]
    pub fn validate(&self) -> Result<(), String> {
        for (index, predicate) in self.entity_predicates.iter().enumerate() {
            predicate
                .validate()
                .map_err(|error| format!("entity_predicates[{index}]: {error}"))?;
        }
        for (index, predicate) in self.relationship_predicates.iter().enumerate() {
            predicate
                .validate()
                .map_err(|error| format!("relationship_predicates[{index}]: {error}"))?;
        }
        Ok(())
    }
}

/// The impact model of a [`Op::Propagate`] stage (EH-526).
#[cfg(feature = "query")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PropagateModel {
    /// Noisy-OR over the downstream cone (exact on a polytree cone, otherwise an
    /// upper bound; bounded unrolling on a cycle).
    NoisyOr,
    /// Seeded Monte Carlo of the independent-cascade (live-edge) model.
    Cascade { samples: u32, seed: u64 },
}

/// The failure-history tail of a [`Op::Propagate`] stage (MEDULLA-FEDERATED-QUERY-R032.100):
/// `RISK HISTORY '<dataset>' WINDOW <from_ms> TO <to_ms> LAYERS ('<layer>' <weight>, ...)`.
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RiskHistorySpec {
    /// The `:Observation` dataset id.
    pub dataset: String,
    /// Window start, Unix ms, inclusive.
    pub from_ms: i64,
    /// Window end, Unix ms, exclusive.
    pub to_ms: i64,
    /// The ordered layer taxonomy with one weight each.
    pub layers: Vec<LayerWeight>,
}

/// One layer of a [`RiskHistorySpec`] and its weight in `[0, 1]`.
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct LayerWeight {
    pub layer: String,
    pub weight: f64,
}

/// A typed UQL parameter value (UQL-07): what a `$name` in UQL text is bound to. Bound
/// values are substituted into the parsed plan as typed literals — never spliced into
/// the text — so a parameter can never change the query's structure.
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum UqlParam {
    Str(String),
    Num(f64),
    Bool(bool),
    /// A query vector (`RANK BY ~$v`).
    Vector(Vec<f32>),
    /// A literal list (`x IN $values`).
    List(Vec<PredLiteral>),
}

/// DOCUMENT/JSON — the test applied by [`Pred::JsonPath`] against the value(s) a
/// JSONPath resolves to (CONCEPT:MEDULLA-KG.query.json-wire-roundtrip). PURE serde (a small tag + an optional
/// `serde_json::Value` literal); the actual walk/containment lives in
/// `medulla_graph_row_rules::jsonpath` behind medulla-plan's FILTER leg — this is the wire variant.
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum JsonPathOp {
    /// The path resolves to at least one value (`jsonb_path_query` existence / `@?`).
    Exists,
    /// Some value at the path equals `value` (Postgres `->` / `->>` equality). A `->>`
    /// text compare coerces a scalar to text, so a JSON-string `value` also matches a
    /// numeric leaf whose canonical text is equal.
    Eq { value: serde_json::Value },
    /// The value at the path CONTAINS `value` per Postgres `@>` JSON containment
    /// (object ⊇ object, array ⊇ array/scalar, scalar equality).
    Contains { value: serde_json::Value },
}
/// Which timeline an [`Op::AsOf`] instant pins (bi-temporal, KG-2.250).
#[cfg(feature = "query")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum TimeAxis {
    /// Valid (event) time — "what was TRUE at the instant" (`valid_from`/`valid_until`).
    #[default]
    Valid,
    /// Transaction time — "what we BELIEVED at the instant" (`tx_from`/`tx_to`).
    Transaction,
}

/// Which rows a `VALIDATE SHAPE` stage keeps (EH-196).
#[cfg(feature = "owl-plan")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ShapeKeep {
    /// Rows whose node has no validation result against the shape.
    Conforming,
    /// Rows whose node has at least one validation result against the shape.
    Violating,
}

/// The aggregate function of one GROUP aggregate (MEDULLA-FEDERATED-QUERY-R733).
#[cfg(feature = "query")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum GroupAggFunc {
    Count,
    Sum,
    Min,
    Max,
    Avg,
}

#[cfg(feature = "query")]
impl GroupAggFunc {
    /// The UQL keyword of the function.
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Count => "COUNT",
            Self::Sum => "SUM",
            Self::Min => "MIN",
            Self::Max => "MAX",
            Self::Avg => "AVG",
        }
    }
}

/// One aggregate of the GROUP stage: `COUNT [(field)]` or `SUM|MIN|MAX|AVG (field)`,
/// optionally `AS alias` (MEDULLA-FEDERATED-QUERY-R733).
#[cfg(feature = "query")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GroupAgg {
    pub func: GroupAggFunc,
    /// The aggregated field; `None` only for a bare `COUNT`.
    #[serde(default)]
    pub field: Option<String>,
    #[serde(default)]
    pub alias: Option<String>,
}

#[cfg(feature = "query")]
impl GroupAgg {
    /// The output column name: the alias, else `count` for a bare `COUNT`, else
    /// `<func>_<field>` in lower case.
    pub fn column(&self) -> String {
        if let Some(alias) = &self.alias {
            return alias.clone();
        }
        let func = self.func.keyword().to_ascii_lowercase();
        match &self.field {
            Some(field) => format!("{func}_{field}"),
            None => func,
        }
    }
}

/// One sort key of the ORDER stage: a field and its direction
/// (MEDULLA-FEDERATED-QUERY-R734).
#[cfg(feature = "query")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct OrderKey {
    pub field: String,
    /// `DESC`; absent or false is ascending.
    #[serde(default)]
    pub descending: bool,
}

/// The category of a governed company-context row (MEDULLA-FEDERATED-QUERY-R078.7).
#[cfg(feature = "query")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum CompanyCategory {
    /// An `Organization` node.
    Organization,
    /// A `Role` node.
    Role,
    /// A `DataAsset` node.
    DataAsset,
    /// A `SecurityClearance` node.
    Permission,
    /// The latest committed point of a data asset's series.
    TimeSeries,
}

#[cfg(feature = "query")]
impl CompanyCategory {
    /// Every category, in the fixed order a node takes its first match.
    pub const ALL: [Self; 5] = [
        Self::Organization,
        Self::Role,
        Self::DataAsset,
        Self::Permission,
        Self::TimeSeries,
    ];

    /// The snake_case name `COMPANY CONTEXT CATEGORY` spells.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Organization => "organization",
            Self::Role => "role",
            Self::DataAsset => "data_asset",
            Self::Permission => "permission",
            Self::TimeSeries => "time_series",
        }
    }

    /// The category a name spells, if any.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|category| category.name() == name)
    }
}

/// Which usage an [`Op::UsageScan`] ranks (MEDULLA-TYPED-PACKS-R108.8).
#[cfg(feature = "query")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum UsageView {
    /// The questions asked, one row per question digest (`USAGE QUERIES`).
    Queries,
    /// The assets used, one row per asset or tool (`USAGE ASSETS`).
    Assets,
}
/// One cross-modal operator. A [`Plan`] is an ordered list of these — a pipeline
/// where each op `(RowSet) -> RowSet`. This increment binds SQL + graph + vector
/// (`Scan | Filter | Traverse | Rank | Limit`); reasoning/blob ops are later
/// increments. The algorithm lives in `medulla-plan`; this is the wire DTO.
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum Op {
    /// SOURCE — seed from all nodes carrying `label` (`type == label`).
    Scan { label: String },
    /// SOURCE — seed from EVERY node of the (RLS/lease-filtered) snapshot, in id order:
    /// UQL `MATCH ()` (UQL-03).
    ScanAll {},
    /// FILTER (relational) — keep rows matching ALL `preds`, via real DataFusion.
    Filter { preds: Vec<Pred> },
    /// TRAVERSE (graph) — follow `rel` edges `min..=max` hops (petgraph BFS).
    Traverse { rel: String, min: usize, max: usize },
    /// TRAVERSE, general form (UQL-05): follow edges in `dir`, restricted to relationship
    /// `rel` (`None` ⇒ any relationship, UQL `*`) and to edges whose property blob
    /// satisfies every `edge_preds` entry, `min..=max` hops. `Expand{Some(r), Out, [], ..}`
    /// is spelled [`Op::Traverse`] (one encoding; the UQL parser emits `Traverse` for it).
    Expand {
        rel: Option<String>,
        dir: EdgeDir,
        min: usize,
        max: usize,
        edge_preds: Vec<Pred>,
    },
    /// PROPAGATE (graph, EH-526) — the probability that each node is hit when the
    /// current rows are hit: seeds are the input rows (seed probability = the node's
    /// `p_seed` property when it is a number in `[0, 1]`, else 1), impact flows along
    /// edges in `dir` restricted to `rel` and `edge_preds` for at most `hops` hops,
    /// and an edge transmits with its `transmission` property (else
    /// `default_transmission`). Output: every hit node, most probable first, scored
    /// by its probability (channel `impact`).
    Propagate {
        model: PropagateModel,
        rel: Option<String>,
        dir: EdgeDir,
        edge_preds: Vec<Pred>,
        hops: usize,
        default_transmission: f64,
        /// MEDULLA-FEDERATED-QUERY-R032.100: the optional layer- and history-weighted
        /// impact tail (`RISK HISTORY ...`); absent leaves the stage exactly as before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        risk_history: Option<RiskHistorySpec>,
    },
    /// RANK (vector) — re-order by cosine similarity to `query` (SemanticStore kNN).
    Rank { query: Vec<f32> },
    /// RANK (vector-from-TEXT, CONCEPT:MEDULLA-KG.compute.no-embedder-bound-op) — like `Rank`, but the query vector is
    /// RESOLVED at exec time from the natural-language `text` by the server-side embedder
    /// bound on the `PlanCtx` (`medulla_plan::PlanCtx::with_embedder`). This closes the UQL
    /// `RANK BY ~ "text"` NL→vector seam: the front-end no longer needs the caller to
    /// pre-embed and pass a literal vector. With NO embedder bound the op is a clean typed
    /// ERROR (never a panic) — the documented unbound behavior. Base `query` (the
    /// `TextEmbedder` trait is dep-free; the kNN reuses the SAME `SemanticStore` path as
    /// `Rank`, so a build without an embedder is byte-for-byte unchanged).
    RankEmbed { text: String },
    /// RANK (graph distance, CONCEPT:MEDULLA-KG.query.uql-parser-ops) — re-order the candidate set by inverse
    /// shortest-path hop distance from `center` over the graph topology, score
    /// `1/(1+hops)` (unreachable → 0). A graph-NATIVE reranker (Graphiti's
    /// `node_distance`): proximity to a focal node, fused alongside vector/BM25. Reuses
    /// the same BFS the `Traverse` leg uses; dep-free, so it ships under base `query`.
    RankNodeDistance { center: String },
    /// RANK (provenance salience, CONCEPT:MEDULLA-KG.query.uql-parser-ops) — re-order the candidate set by how
    /// many edges MENTION each node (incoming-edge count), score normalized to the max
    /// in the set. Graphiti's `episode_mentions` salience: a node many episodes point at
    /// ranks higher. Topology-only, dep-free, base `query`.
    RankMentions {},
    /// RANK (MMR diversity, CONCEPT:AU-KG.retrieval.mmr-diversification) — re-order the candidate set by Maximal
    /// Marginal Relevance: greedily pick the next item maximizing
    /// `lambda*rel - (1-lambda)*max_sim_to_already_picked`, where rel is the item's
    /// incoming relevance score (from a prior `Rank`) and sim is cosine over stored
    /// embeddings. Reduces near-duplicate redundancy in the top-k — the diversity
    /// reranker Graphiti does NOT have. `k` caps how many to re-rank (0 ⇒ all). Reads
    /// `ctx.semantic` (always present), so base `query`.
    RankMmr { lambda: f32, k: usize },
    /// RANK (lexical, BM25) — re-order the candidate set by BM25 relevance to the
    /// natural-language `query` string over the text index (CONCEPT:AU-KG.query.text-spatial-time). A
    /// sibling of the vector `Rank`: it produces a score-per-id over the SAME RowSet
    /// currency, so the closed algebra is unchanged. Gated by `text` (the Tantivy
    /// index lives in medulla-text behind its own gate; this is just the wire variant).
    #[cfg(feature = "text")]
    RankText { query: String },
    /// FUSE (hybrid) — reciprocal-rank-fusion of N SUB-PLAN `branches` over the SAME
    /// seed into ONE ranked RowSet (CONCEPT:AU-KG.query.text-spatial-time / KG-2.253). The modern hybrid-
    /// retrieval pattern, generalized past two legs: fuse the RANKS (not the
    /// incomparable BM25/cosine/distance scores) so a doc strong across MORE branches
    /// out-ranks one strong in only one. The canonical tri-modal hybrid is
    /// `branches = [[Rank{vec}], [RankText{q}], [RankNodeDistance{c}]]`. `k` is the RRF
    /// damping constant (use `medulla_text::RRF_K` = 60 by convention; `0.0` ⇒ that default).
    #[cfg(feature = "text")]
    FuseRrf { branches: Vec<Vec<Op>>, k: f32 },
    /// SOURCE (semantic, OWL) — seed the RowSet with every individual the native OWL 2
    /// reasoner INFERS to be a member of `target_class` (CONCEPT:MEDULLA-KG.ontology.incremental-materialization/220). The
    /// reasoner classifies the graph's TBox (the OWL axioms loaded as RDF) and returns
    /// the instances of `target_class` — INCLUDING ones reached through existential
    /// restrictions / role chains for which the property-graph stored NO explicit type
    /// edge. `ontology` (Turtle) carries the axioms; an empty string ⇒ use the axioms
    /// already in the graph. The result then flows — like any RowSet — into a graph
    /// `Traverse`, a vector `Rank`, a SQL `Filter`, or a `Limit`. Gated by `owl`.
    #[cfg(feature = "owl-plan")]
    Reason {
        /// The named class whose (inferred) members seed the RowSet (canonical `<iri>`
        /// or a bare IRI string — both are accepted).
        target_class: String,
        /// OWL axioms as a Turtle document. Empty ⇒ classify the axioms already loaded
        /// into the request's graph.
        #[serde(default)]
        ontology: String,
    },
    /// SOURCE (semantic, SPARQL) — seed the RowSet with the node bindings of `var` in
    /// the result of the SPARQL `query` (a basic graph pattern, CONCEPT:MEDULLA-KG.ontology.concept-12),
    /// evaluated over the request's graph. A SPARQL-selected candidate set as a normal
    /// RowSet source: it then flows into the SAME graph/vector/SQL/time ops as any
    /// other op. Gated by `owl` (which implies `sparql`).
    #[cfg(feature = "owl-plan")]
    SparqlBgp {
        /// A SPARQL 1.1 SELECT (the basic-graph-pattern surface medulla-rdf evaluates).
        query: String,
        /// The projected variable whose (resource) bindings become the RowSet ids.
        var: String,
    },
    /// FILTER (semantic, SHACL — EH-196) — validate every row's node, as an explicit
    /// SHACL focus node, against the ONE named `shape` of the `shapes` graph over the
    /// request graph's RDF projection, and keep the rows `keep` names. The UQL
    /// `VALIDATE SHAPE <shape> USING "<turtle>" [PROJECT "<namespace>"] [KEEP CONFORMING|VIOLATING] [FAIL ON FATAL]` stage lowers
    /// here. A shape that is not declared in the shapes graph, or a row whose id is not
    /// an RDF term without an explicit projection, is an error — never a vacuous pass. Gated by `owl-plan`, like the other
    /// semantic plan ops.
    #[cfg(feature = "owl-plan")]
    ValidateShape {
        /// The shape IRI (canonical `<iri>` or bare).
        shape: String,
        /// The shapes graph as a Turtle document; empty ⇒ the queried graph's
        /// composed GraphSchema shapes (bound by the served query path).
        shapes: String,
        /// Optional caller-authorized namespace for projecting property-graph keys.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        projection_base: String,
        /// Which rows survive.
        keep: ShapeKeep,
        /// `FAIL ON FATAL` (MEDULLA-FEDERATED-QUERY-R005.701): refuse `SHAPE_FATAL_FINDING`
        /// when a kept row carries a blocking finding.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        fail_on_fatal: bool,
    },
    /// UDF (WASM) — transform the current `RowSet` through a registered, SANDBOXED
    /// WebAssembly user function (CONCEPT:MEDULLA-KG.query.rowset-execution). The executor serializes the input
    /// rows (ids + scores) to bytes, runs the wasm module `id` under fuel + memory
    /// limits with NO host capabilities, and deserializes the returned rows back into
    /// the pipeline. A pure `RowSet -> RowSet` op like every other, so a UDF composes
    /// with Scan/Filter/Traverse/Rank/Limit. Gated by `wasm-udf` (the wasmtime runtime
    /// lives in medulla-wasm behind its own gate; this is just the wire variant).
    #[cfg(feature = "wasm-udf")]
    Udf { id: String },
    /// SOURCE (federation) — read rows from an EXTERNAL source and seed the RowSet
    /// (CONCEPT:MEDULLA-KG.query.query-federation, Lane P). `source` is either a REMOTE medulla engine
    /// (queried over the same transport) or a generic HTTP/JSON API — see
    /// [`ForeignSourceSpec`]. The resulting RowSet then flows — like any other source
    /// op — into a downstream `Filter`/`Traverse`/`Rank`/`Limit`, so a federated query
    /// JOINS a foreign source with the LOCAL graph in ONE plan. A `ForeignScan` placed
    /// AFTER a local source op replaces the input (it is a source, not a transform),
    /// exactly like `Scan`/`Reason`/`SparqlBgp`. Gated by `federation` (the HTTP client
    /// is rustls/pure-Rust and kept OUT of the Pi tier — the Pi contract).
    ///
    /// `ForeignScan` is the RESOLVED federation EXECUTOR (it carries a fully-specified
    /// [`ForeignSourceSpec`] and actually fetches+joins). The UQL `FOREIGN "<name>"`
    /// clause (CONCEPT:MEDULLA-KG.query.sparql-completeness) instead lowers to the lighter [`Op::Foreign`] name
    /// MARKER below — the parser only has a name, and resolving that name to a concrete
    /// `ForeignSourceSpec` goes through the server-side `foreign_sources` map, which the
    /// served query handler turns into medulla-plan's own `ForeignSourceRegistry` and binds
    /// onto the `PlanCtx` (CONCEPT:MEDULLA-KG.query.closure-backed-source). The two are
    /// complementary: `Foreign`
    /// is the named-reference surface, `ForeignScan` is the resolved executor a
    /// server/planner constructs.
    #[cfg(feature = "federation")]
    ForeignScan {
        source: Box<ForeignSourceSpec>,
        /// When this `ForeignScan` is NOT the first op, intersect its rows with the
        /// current candidate set (a foreign∩local JOIN keyed on id) instead of
        /// replacing the input. The default (false) makes it a pure source. The
        /// preceding rows' ORDER is preserved on an intersect.
        #[serde(default)]
        join: bool,
    },
    /// TIME (`AS OF [TX] @<ts>`, CONCEPT:MEDULLA-KG.query.sparql-completeness / KG-2.250) — pin the RowSet to a
    /// point-in-time `ts` (unix seconds) and DROP rows not live at that instant. A
    /// RowSet-narrowing temporal filter executed in `medulla-plan` (dep-free blob scan, no
    /// DataFusion — Pi-safe). `axis` selects the timeline: `Valid` = "what was TRUE at
    /// ts" (`valid_from`/`valid_until`); `Transaction` = "what we BELIEVED at ts"
    /// (`tx_from`/`tx_to`). The axis is explicit in the current plan contract.
    AsOf { ts: f64, axis: TimeAxis },
    /// TIME (`WINDOW <dur>`, CONCEPT:MEDULLA-KG.query.sparql-completeness) — declare a trailing time window of
    /// `secs` seconds for the windowed time-series aggregate. A RowSet-preserving
    /// CONTEXT op paired with `AsOf`; passes the rows through unchanged today (the
    /// windowed aggregate is the medulla-tsdb seam) but lets the `WINDOW <dur>` UQL clause
    /// lower to ONE plan AST. Always available under `query`.
    ///
    /// As of CONCEPT:MEDULLA-KG.compute.tsscan-series-window-60s the executor no longer merely passes the rows through: an
    /// `Op::Window` over a RowSet of `(ts, value)` rows (e.g. from `Op::TsScan`, or any
    /// scored row) now emits a REAL tumbling windowed aggregate (MEAN, via medulla-tsdb's
    /// `time_bucket`) — one row per non-empty bucket (`id` = the aligned bucket start,
    /// `score` = the aggregate) — composing downstream into `Rank`/`Limit`. Under a
    /// non-`timeseries` build the op keeps its RowSet-preserving passthrough behavior.
    Window { secs: f64 },
    /// TIME (`WINDOW <dur> <agg>`, CONCEPT:MEDULLA-KG.compute.trailing-aggregate-selector-lowers) — the SELECTABLE-aggregate form of
    /// `Op::Window`: a real tumbling windowed aggregate over `(ts, value)` rows whose
    /// aggregate function `agg` (one of `mean`/`avg`, `sum`, `min`, `max`, `count`,
    /// `first`, `last`; unknown ⇒ `mean`) is resolved to an `medulla_tsdb::query::Agg`. Emits
    /// one row per non-empty bucket (`id` = aligned bucket start, `score` = the aggregate),
    /// composing downstream exactly like `Window`. Base `query` (the medulla-tsdb aggregate is
    /// only wired under `timeseries`; a non-`timeseries` build passes the rows through, as
    /// `Window` does).
    WindowAgg { secs: f64, agg: String },
    /// FEDERATION (`FOREIGN "<name>"`, CONCEPT:MEDULLA-KG.query.sparql-completeness) — replace the seed with rows from
    /// the registered foreign source `name`. The plan fails when no registry/source is
    /// bound; foreign intent is never ignored. Always available under `query`, while
    /// execution requires the `federation` feature. The inline-spec counterpart is the
    /// `federation`-gated [`Op::ForeignScan`] above.
    Foreign { name: String },
    /// TRANSFORM (MEDULLA-FEDERATED-QUERY-R733, UQL `GROUP BY k {, k} AGGREGATE agg {, agg}`)
    /// — one row per distinct key tuple. A key or an aggregated field is read from the
    /// row's typed cells, else from its node's properties (`label` reads the node label).
    /// The result's columns are the keys then the aggregates, written to the one typed
    /// tabular channel (MEDULLA-FEDERATED-QUERY-R737): keys as text, `COUNT` as int and
    /// the other aggregates as float. The row id is the key tuple joined by `|`. More
    /// groups than the knob `uql.group.max_groups` refuse `UQL_GROUP_LIMIT`; a key or
    /// field no input row carries refuses `UQL_UNKNOWN_FIELD`.
    Group {
        keys: Vec<String>,
        aggs: Vec<GroupAgg>,
    },
    /// TRANSFORM (MEDULLA-FEDERATED-QUERY-R734, UQL `ORDER BY k [DESC] {, k [DESC]}`) — a
    /// stable sort of the rows by the named fields, the row id the last key, so a page is
    /// repeatable. A key is read like a `GROUP` key (typed cell, else node property, `label`
    /// the node type); a row without it sorts last. A key no row carries refuses
    /// `UQL_UNKNOWN_FIELD`.
    Order { keys: Vec<OrderKey> },
    /// TRANSFORM (MEDULLA-FEDERATED-QUERY-R734, UQL `SKIP n`) — drop the first `n` rows;
    /// `SKIP n |> LIMIT k` is the page. An `n` above 100000 refuses `UQL_SKIP_LIMIT`.
    Skip { n: u64 },
    /// TRANSFORM (MEDULLA-FEDERATED-QUERY-R720.7, UQL `REQUIRE NONEMPTY 'CODE'`) — refuse the
    /// whole program with the caller-named `code` when the input has zero rows; otherwise the
    /// rows pass through. `code` matches `^[A-Z][A-Z0-9_]{2,63}$`.
    RequireNonEmpty { code: String },
    /// SOURCE (spatial, CONCEPT:MEDULLA-KG.ontology.singles-concept) — seed the RowSet with every node in the spatial
    /// `layer` (a node label / `type`) whose geometry's bounding box intersects `bbox`
    /// (`[minx, miny, maxx, maxy]`). The executor builds medulla-geo's packed Hilbert R-tree
    /// over the layer's geometries and runs `query_bbox`, so the returned candidate set
    /// then flows — like any source op — into a downstream spatial `Filter`
    /// (`SpatialWithin`/`SpatialDWithin`) / `Traverse` / `Rank` / `Limit`, composing a
    /// spatial filter with graph + vector in ONE plan. Gated by `geo` (the geometry model
    /// + R-tree live in medulla-geo behind medulla-plan's own `geo` gate; this is the wire variant).
    #[cfg(feature = "geo")]
    SpatialScan { layer: String, bbox: [f64; 4] },
    /// TRANSFORM (spatial CRS, CONCEPT:MEDULLA-KG.domains.coordinate-reference-system) — reproject each row's stored geometry into
    /// the target CRS `to_epsg`. The SOURCE CRS is the row geometry's EWKT `SRID=…;` tag
    /// when present, else the explicit `from_epsg` override. Rows with no/invalid geometry,
    /// no resolvable source CRS, or an unsupported EPSG code are DROPPED (order-preserving,
    /// exactly as the tensor/spatial legs narrow their input) — the derived geometry
    /// validates the transform per row. The pure-Rust reprojection math (WGS84 / Web-Mercator
    /// / UTM, NO PROJ C dep) lives in medulla-geo behind medulla-plan's `geo` gate; this is the
    /// CRS-carrying wire variant. Gated by `geo`.
    #[cfg(feature = "geo")]
    Reproject {
        to_epsg: u32,
        #[serde(default)]
        from_epsg: Option<u32>,
    },
    /// TRANSFORM (constructive geometry, CONCEPT:MEDULLA-KG.ontology.concept-9) — apply the constructive op `kind`
    /// (buffer / convex-hull / simplify / centroid / union / intersection / difference) to
    /// each row's stored geometry, producing a DERIVED geometry per row. Rows whose geometry
    /// is missing/invalid or where the op yields nothing (e.g. an empty intersection) are
    /// DROPPED — order- and score-preserving, exactly as the tensor `TensorOp` leg. The
    /// pure-Rust algebra lives in medulla-geo behind medulla-plan's `geo` gate; this is the wire
    /// variant. Gated by `geo`.
    #[cfg(feature = "geo")]
    SpatialOp { kind: SpatialOpKind },
    /// SOURCE (tensor, CONCEPT:MEDULLA-KG.storage.content-addressed-dedup) — seed the RowSet with every node in the `layer`
    /// (a node label / `type`) that carries a stored tensor (a dense N-D array in the
    /// conventional `tensor` node property). The returned candidate set then flows —
    /// like any source op — into a downstream `TensorOp` (slice/reduce/elementwise) /
    /// `Traverse` / `Rank` / `Limit`, composing an array modality with graph + vector in
    /// ONE plan. Gated by `tensor` (the N-D array model + ops live in medulla-tensor behind
    /// medulla-plan's own `tensor` gate; this is the wire variant). The persisted tensors are
    /// content-addressed in the blob CAS per the concept row (`ChunkStore` + MEDULLA-071).
    #[cfg(feature = "tensor")]
    TensorScan { layer: String },
    /// TRANSFORM (tensor, CONCEPT:MEDULLA-KG.storage.content-addressed-dedup) — apply the medulla-tensor op `kind`
    /// (slice/reduce/elementwise) to each row's stored tensor. Rows whose tensor is
    /// missing/invalid or where the op fails are dropped (order-preserving), exactly as
    /// the spatial `Filter` leg drops rows with no geometry. Gated by `tensor`; the
    /// N-D array math lives in medulla-tensor behind medulla-plan's `tensor` gate.
    #[cfg(feature = "tensor")]
    TensorOp { kind: TensorOpKind },
    /// TRANSFORM (stream, CONCEPT:MEDULLA-KG.query.pipelined-execution) — run the bounded NFA CEP engine (medulla-stream)
    /// over the input RowSet interpreted as a time-ordered event stream: each row's node
    /// blob carries `ts`/`key`/`attrs`, and the op keeps the rows that participate in a
    /// detected match (order-preserving, exactly as the spatial/tensor legs narrow their
    /// input). `pattern` carries the pattern tree (sequence/within/absence) + the
    /// sliding/tumbling `window`. Gated by `stream` (the NFA lives in medulla-stream behind
    /// medulla-plan's own `stream` gate; this is the wire variant). MEDULLA-067 `Op::Window` is the
    /// windowing primitive; a live standing CEP query fed by the MEDULLA-064 CDC
    /// `ChangeNotifier` bus is a documented follow-up — the batch `Op::Cep` over a RowSet
    /// is what lands.
    #[cfg(feature = "stream")]
    Cep { pattern: CepPatternSpec },
    /// FUSE (multimodal sensor fusion, CONCEPT:MEDULLA-KG.query.multi-rate-sensor-stream) — time-align N heterogeneous sensor
    /// `streams` to ONE common clock and emit fused multi-channel rows. Each named stream is
    /// a node layer (label / `type`) whose nodes carry a `valid_from` event time and either a
    /// scalar `value` OR an opaque tensor-blob reference (an MEDULLA-085 camera/LiDAR frame). The
    /// executor resolves the streams off the snapshot, calls medulla-tsdb's `sensor_fuse` — which
    /// reuses the medulla-tsdb ASOF backward-join to carry each stream's latest sample at-or-before
    /// each reference instant, within `tolerance_ns` — and emits one fused row per instant
    /// (id = the aligned ts, score = the count of present, non-gap channels) so a downstream
    /// `Limit`/`Rank` composes over the fused series. `tolerance_ns` is the max staleness (ns)
    /// a channel may carry forward; `0` ⇒ exact-instant matches only. Gated behind
    /// `timeseries`; the variant only exists when medulla-types/timeseries is on (pulled by
    /// medulla-plan/timeseries), so a non-timeseries build has neither the variant nor its executor
    /// arm (the tensor/stream gating precedent). Composes MEDULLA-085 + MEDULLA-088 + medulla-tsdb ASOF
    /// (MEDULLA-067); the alignment math lives in medulla-tsdb behind medulla-plan's `timeseries` gate — this
    /// is the pure-serde wire variant.
    #[cfg(feature = "timeseries")]
    SensorFuse {
        streams: Vec<String>,
        tolerance_ns: u64,
    },
    /// FUSE (multimodal sensor fusion on a DECLARED clock, CONCEPT:MEDULLA-KG.query.multi-rate-sensor-stream) —
    /// the fixed-grid / tumbling-window sibling of `Op::SensorFuse`. Where `SensorFuse` fuses
    /// onto the UNION clock of the samples (data-driven instants, ASOF/tolerance only), this
    /// op resamples every stream onto the time base the caller DECLARES in `clock`
    /// ([`FuseClock::Uniform`] grid or [`FuseClock::Tumbling`] MEDULLA-067 windows), each stream
    /// under its OWN [`FuseInterp`] mode (`Nearest` / `Linear` / `AsofHold`) — so the output
    /// instants, and the values at them, are independent of when the sensors happened to fire.
    /// That is a different semantics, not a different spelling: a `Linear` channel yields a
    /// genuinely INTERPOLATED reading at a grid instant no sample sits on, which ASOF cannot
    /// produce.
    ///
    /// A SOURCE op: it resolves its streams off the snapshot and REPLACES the input, exactly
    /// like `SensorFuse` / `TensorScan` / `SpatialScan`. The executor stacks the aligned
    /// channels into a `[timesteps × channels]` medulla-tensor frame + validity mask
    /// (`medulla_tensor::fusion`) and projects ONE row per clock instant: `id` = the instant (or
    /// window start), `score` = the PRIMARY channel's (stream 0) fused reading — the
    /// `Op::TsScan` "field 0" projection lifted onto the fused frame — or `None` where that
    /// channel gapped. An instant at which EVERY channel is a gap emits NO row, so the
    /// validity mask is what decides emission.
    ///
    /// `tolerance_ns` bounds per-channel staleness (`None` = unbounded): a `Nearest`/
    /// `AsofHold` match farther away than it, or a `Linear` bracket wider than it, is a GAP.
    ///
    /// Gated behind `timeseries` (the SensorFuse gating precedent); the alignment math lives
    /// in `medulla_tsdb::fusion` and the tensor stacking in `medulla_tensor::fusion`, both behind
    /// medulla-plan's `timeseries` gate — this is the pure-serde wire variant.
    #[cfg(feature = "timeseries")]
    SensorAlign {
        streams: Vec<FuseStream>,
        clock: FuseClock,
        tolerance_ns: Option<u64>,
    },
    /// SOURCE (time-series, CONCEPT:MEDULLA-KG.query.native-time-series) — seed the RowSet from native TSDB series.
    /// Scans each series in `series` for points in the `[from, to)` timestamp window and
    /// emits them as rows so a downstream `Rank`/`Limit`/`Filter` composes the tsdb leg
    /// with the graph/vector/relational legs in ONE plan (tsdb-in-plan fusion). Bounds
    /// are `f64` seconds (uniform with the other numeric plan ops); the executor lowers
    /// them to the medulla-tsdb `SeriesStore` ns range internally. Gated behind `timeseries`;
    /// the variant only exists when medulla-types/timeseries is on (pulled by
    /// medulla-plan/timeseries), so a non-timeseries build has neither the variant nor its
    /// executor arm (the `SensorFuse` gating precedent). The scan implementation lives in
    /// medulla-plan behind its `timeseries` gate; this is the pure-serde wire variant.
    #[cfg(feature = "timeseries")]
    TsScan {
        series: Vec<String>,
        from: f64,
        to: f64,
    },
    /// TRANSFORM (series, EH-522, UQL `DERIVE expr AS name {, expr AS name}`) — evaluate each
    /// column's [`crate::series_expr::SeriesExpr`] over every series of the input in timestamp
    /// order (a row belongs to the series its `series@ts` id names) and write the result
    /// under the column's name as an exact value channel a later `DERIVE` or `RETURN` reads.
    /// Rows, their order and their scores pass through unchanged; a row with no value yet
    /// (warm-up, a skipped input) simply has no channel. The kernels are `medulla_numeric::series`,
    /// the same ones the SQL `eg_*` window functions and a materialised derived series run.
    #[cfg(feature = "timeseries")]
    Derive {
        columns: Vec<crate::series_expr::DeriveColumn>,
    },
    /// REPORT (series, EH-522 FeatureSkill, UQL `SKILL f AGAINST y HORIZONS [..] WINDOW w
    /// [BOOTSTRAP n SEED s]`) — the predictive skill of value channel `feature` for the
    /// later value channel `outcome`, per series: the rolling Spearman IC of `feature[t]`
    /// against `outcome[t + h]` for each horizon, summarised (mean, deviation, ICIR, a
    /// seeded moving-block bootstrap interval), with the breadth across horizons.
    /// Replaces the rows with one row per series and horizon, id `<series>:skill@<h>`,
    /// score the mean IC and channels `mean_ic ic_std icir ic_lo ic_hi n n_eff ir`
    /// (`medulla_numeric::evaluation::skill::feature_skill`).
    #[cfg(feature = "timeseries")]
    Skill { spec: crate::series_expr::SkillOp },
    /// REPORT (series, MEDULLA-FEDERATED-QUERY-R726, UQL `EVALUATE kernel OF c [AGAINST c2]
    /// [key value ...]`) — one numeric evaluation kernel of
    /// `crate::series_expr::EVALUATE_KERNELS` over the named value channels of each
    /// series, a report stage after `Skill`. Kernel names and parameter keys are the ones
    /// of MEDULLA-FINANCE-PRIMITIVES-R002.2.3.15.
    #[cfg(feature = "timeseries")]
    Evaluate {
        spec: crate::series_expr::EvaluateOp,
    },
    /// REPORT (business rules, MEDULLA-BUSINESS-OPS-R002.7, UQL `EVALUATE RULE <id> [ASOF <ms>]
    /// [COUNT <n>] [TEXT <string> [LOCALE <string>]]`) — evaluate one stored `:RuleSpec` node
    /// over the rows it is given and answer one row per evaluation: the rule kind, its digest,
    /// the input nodes with their revisions, the steps taken and the canonical JSON result.
    /// Takes an explicit as-of time, never reads a clock and writes nothing. Not feature
    /// gated on the wire; a build without `numeric` refuses the stage at execution.
    EvaluateRule {
        spec: crate::rule_expr::EvaluateRuleOp,
    },
    /// REPORT (series, EH-529 motif / discord search, UQL `MOTIF [OF c] LIKE shape [TOP k]`,
    /// `MOTIF [OF c] LENGTH m [TOP k] [SEED s]`, `DISCORD [OF c] LENGTH m [TOP k] [SEED s]`)
    /// — per series, over value channel `c` in timestamp order: the `k` non-overlapping
    /// windows z-normalised-closest to `shape` (MASS query-by-example), the `k` closest
    /// window pairs, or the `k` windows farthest from all others (the SCRIMP++ matrix
    /// profile, anytime under the plan's series-work budget). Replaces the rows with one
    /// row per hit, id `<series>#motif@<start ts>` / `<series>#discord@<start ts>` (shape
    /// events a later `CEP` matches by key `motif` / `discord`), score the distance and
    /// channels `distance start end neighbor approximate` (`medulla_numeric::series`).
    #[cfg(feature = "timeseries")]
    Motif { spec: crate::series_expr::MotifOp },
    /// TRANSFORM (series, EH-529 shape events, UQL `EVENTS c {, c}`) — every series row
    /// whose value channel `c` is non-zero (a `DERIVE` shape predicate such as
    /// `gt(ret(v0, 1), 0)`) becomes an event row `<series>#<c>@<ts>` carrying the row's
    /// value channels, which a later `CEP` stage matches by key `c` — the existing NFA, no
    /// new pattern language. Rows that are not series rows are dropped.
    #[cfg(feature = "timeseries")]
    Events { channels: Vec<String> },
    /// TRANSFORM (probabilistic, CONCEPT:MEDULLA-KG.compute.uncertainty-values) — run the probabilistic query `query`
    /// against each row's stored `Distribution` VALUE (the conventional `distribution`
    /// node property, the tagged serde form of `medulla_types::Distribution`) and SCORE the
    /// row with the closed-form result — expectation / marginal probability / conditional
    /// posterior mean / deterministic seeded sample — re-ordering the RowSet by that score
    /// DESCENDING, exactly as `Rank` produces a scored order a downstream `Limit` respects.
    /// Rows whose `distribution` is missing/invalid, or where the query does not apply
    /// (e.g. a `Conditional` with an unsupported conjugate pair), are DROPPED — mirroring
    /// how the tensor/spatial legs narrow their input. Gated by `probabilistic` (the
    /// distribution + Bayesian math lives in medulla-types/medulla-compute behind medulla-plan's own
    /// `probabilistic` gate; this is the pure-serde wire variant — no RNG-from-clock, so a
    /// seeded `Sample` is reproducible). Mirrors the `tensor`/`stream` gating precedent.
    #[cfg(feature = "probabilistic")]
    Probabilistic { query: ProbQuery },
    /// SOURCE/FILTER (epistemic, CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate, E2) — the evidence
    /// FOR `claim_id`: nodes linked to it by an INCOMING `SUPPORTS`/`SUPPORTS_BELIEF`/
    /// `HAS_EVIDENCE`/`CORROBORATES` edge (classified by `medulla_epistemic::classify_relationship`).
    /// As a SOURCE (empty input) it seeds the RowSet with the supporting ids; mid-pipeline it
    /// narrows the candidate set to the ones that ALSO support `claim_id` — the same
    /// seed-or-filter shape as `Op::AsOf`. Gated by `epistemic` (the belief-substrate model
    /// lives in medulla-epistemic behind medulla-plan's own `epistemic` gate; this is the wire variant).
    #[cfg(feature = "epistemic")]
    EvidenceFor { claim_id: String },
    /// TRANSFORM (epistemic, MEDULLA-CQ-XSRC-R009.6) — for each input row, in input
    /// order, the nodes with an INCOMING `SUPPORTS` edge into that row, each id
    /// emitted once. An empty input gives an empty output (no seed form). The claim
    /// an evidence row supports is not carried. Serde form: the string
    /// `"EvidenceForEach"`. UQL: `EVIDENCE EACH`. Gated by `epistemic`.
    #[cfg(feature = "epistemic")]
    EvidenceForEach,
    /// FILTER/SOURCE (epistemic, CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate, E2) — evidence
    /// AGAINST `node_id`: nodes linked to it by an INCOMING `CONTRADICTS`/`CONTRADICTS_BELIEF`/
    /// `REFUTES` OR `ATTACKS`/`DEFEATS`/`UNDERCUTS` edge (an attack is a stronger contradiction,
    /// so both count). Same seed-or-filter shape as `EvidenceFor`. Gated by `epistemic`.
    #[cfg(feature = "epistemic")]
    Contradicts { node_id: String },
    /// TRANSFORM (epistemic, MEDULLA-CQ-XSRC-R009.3) — for each input row, in input
    /// order, the nodes with an INCOMING `CONTRADICTS` or `ATTACKS` edge into that row, each
    /// id emitted once: the per-row reading of `Contradicts`, the way `EvidenceForEach` is
    /// the per-row reading of `EvidenceFor`. An empty input gives an empty output (no seed
    /// form). Serde form: the string `"ContradictsEach"`. UQL: `CONTRADICTS EACH`. Gated by
    /// `epistemic`.
    #[cfg(feature = "epistemic")]
    ContradictsEach,
    /// FILTER/SOURCE (epistemic, CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate, E2) — the claims
    /// `node_id` itself supports: nodes reached by an OUTGOING `SUPPORTS`/`SUPPORTS_BELIEF`/
    /// `HAS_EVIDENCE`/`CORROBORATES` edge FROM `node_id` — the mirror direction of
    /// `EvidenceFor`. Same seed-or-filter shape. Gated by `epistemic`.
    #[cfg(feature = "epistemic")]
    SupportedBy { node_id: String },
    /// TIME+TRANSFORM (epistemic, CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate, E2) — pin the
    /// candidate set to what the engine BELIEVED at transaction-time `ts` (composes the
    /// existing `Op::AsOf { ts, axis: Transaction }` bi-temporal filter) and then RE-SCORE
    /// each surviving row by its propagated belief confidence at that instant
    /// (`medulla_epistemic::propagate_confidence`). The UQL sibling `VALID AS OF <ts>` is a pure
    /// ALIAS for `Op::AsOf { axis: Valid }` (no belief propagation) — this op is the one that
    /// actually walks the support/contradiction/attack graph. Gated by `epistemic`.
    #[cfg(feature = "epistemic")]
    BeliefAsOf { ts: f64 },
    /// TRANSFORM (epistemic, CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate, E2) — re-weight every
    /// row currently in the RowSet by the propagated reliability (belief confidence) of the
    /// named `source_id` node, via `medulla_epistemic::propagate_confidence`. Represents "discount
    /// this candidate set by how much I trust source X" — a uniform scalar multiplier over
    /// existing scores (unscored rows are treated as score `1.0`). Gated by `epistemic`.
    #[cfg(feature = "epistemic")]
    SourceReliability { source_id: String },
    /// TRANSFORM (epistemic, CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate, E2) — re-score EACH
    /// row in the current RowSet by ITS OWN propagated belief confidence
    /// (`medulla_epistemic::propagate_confidence` walking that row's own support/contradiction/
    /// attack neighbourhood), re-ordering descending — the `CONFIDENCE` UQL keyword with no
    /// argument. Mirrors `Op::Probabilistic`'s "score-then-rank" shape but over the belief
    /// graph instead of a stored `Distribution`. With `threshold` (`CONFIDENCE 0.6`,
    /// MEDULLA-FEDERATED-QUERY-R720.2, amendment 2026-12-14) rows whose OWN stored
    /// confidence (`BeliefGraph::priors` for the row's id, `1.0` when the row carries no
    /// stored prior) is below it are dropped — the threshold judges the row's own stored
    /// confidence while the score column stays the propagated posterior. Gated by
    /// `epistemic`.
    #[cfg(feature = "epistemic")]
    ConfidenceOp {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        threshold: Option<f64>,
    },
    /// TRANSFORM (epistemic, CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate, E2) — the answer to
    /// `EXPLAIN BELIEF <node_id>`: build the recursive justification tree
    /// (`medulla_epistemic::explain_belief`) rooted at `node_id`, flatten it (pre-order, deduped) to
    /// `(claim_id, confidence)` pairs, and either SEED the RowSet with them (empty input) or
    /// narrow+re-score the current candidate set to the ones that appear in the tree (mirrors
    /// the `EvidenceFor`/`Contradicts` seed-or-filter shape). The FULL nested proof tree
    /// (rule names, premise structure) is NOT representable in the flat `RowSet` currency —
    /// this plan-Op surface is the queryable (composes-with-`Traverse`/`Rank`/`Limit`)
    /// projection of it; a standalone `Method::ExplainBelief` returning the tree verbatim
    /// (mirroring `Method::OwlExplain`'s `ProofNodeWire`) is a documented follow-up, not
    /// built here (E2 scope is the wire+UQL plan surface). Gated by `epistemic`.
    #[cfg(feature = "epistemic")]
    ExplainBelief { node_id: String },
    /// TRANSFORM (MEDULLA-FEDERATED-QUERY-R720.2, UQL `DECAY HALF_LIFE <seconds>`) — multiply
    /// each row's score by `0.5^(age / half_life_secs)`, where age is now minus the row's
    /// valid time in seconds. An unscored row takes score `1.0` before the decay. A row
    /// with no valid time refuses the whole program with `UQL_E_DECAY_NO_TIME`.
    Decay { half_life_secs: f64 },
    /// FILTER (MEDULLA-CQ-XSRC-R009.1, UQL `SCORE AT LEAST <num>`) — keep the rows whose
    /// current score is at least `min`, in input order, scores unchanged. An unscored row
    /// takes score `1.0`, as it does for `Decay`. After `RANK BY ~…` the score is the cosine
    /// similarity, so the stage is the similarity floor of a vector branch.
    ScoreAtLeast { min: f64 },
    /// TRANSFORM (MEDULLA-FEDERATED-QUERY-R720.3, UQL `CLUSTER BY EMBEDDING K <n>`) — partition
    /// the rows into `k` clusters by cosine distance over their stored embeddings, seed 0,
    /// so results repeat. Each row gains the `cluster_id` and `centroid_distance` value
    /// channels. A row with no vector refuses the whole program with
    /// `UQL_E_CLUSTER_NO_VECTOR`.
    ClusterByEmbedding { k: usize },
    /// TRANSFORM (EH-523, UQL `ATTRIBUTE <agg> OF <input> <method>`) — contribution
    /// attribution over the incoming rows as players: each row's value is `input`, a
    /// coalition's value is the `value` aggregate of its members (`v(∅) = 0`), and every
    /// row is re-scored with its contribution under `method` (linear split, exact or
    /// sampled Shapley, Owen), ordered descending. Contributions sum to `v(all rows)`.
    /// The executor is medulla-numeric's attribution kernel (medulla-plan `numeric`); a build
    /// without it refuses the stage.
    Attribute {
        input: AttributionInput,
        value: AttributionValue,
        method: AttributionMethod,
    },
    /// SOURCE (EH-066, UQL `DECISIONS [WHERE pred]`) — the record ids of the caller's
    /// VISIBLE decision log (the same rows the SQL `decisions` relation holds), kept when
    /// every relational predicate holds over the record's columns (`question_id`,
    /// `outcome`, `option_id`, `source`, `safety`, `committed_at_ms`, …). Unscored, in
    /// record-id order. The served path binds the caller's log; unbound it is a typed
    /// error, never an empty set.
    DecisionScan { preds: Vec<Pred> },
    /// SOURCE (MEDULLA-FEDERATED-QUERY-R735, UQL `EDGES [:rel] [WHERE pred]`) — one row per
    /// edge the caller's snapshot holds, optionally only those whose `relationship` is `rel`,
    /// kept when every relational predicate holds over the edge's properties and the
    /// `source`, `target` and `rel` columns. The row id is `source|target|ord`. Unscored, in
    /// `(source, target, ord)` order.
    ScanEdges {
        rel: Option<String>,
        preds: Vec<Pred>,
    },
    /// SOURCE (MEDULLA-TYPED-PACKS-R108.8, UQL `USAGE QUERIES` / `USAGE ASSETS`) — the
    /// caller's usage over the trailing window `knob catalog.top_queries_window_days`, ranked
    /// by use. `Queries` ranks question digests from the server's own query provenance;
    /// `Assets` ranks assets by reads plus the `ToolCall` nodes of the graph (each run of a
    /// tool is a use of that tool). Rows carry the `uses`, `last_used`, `users` and `runs`
    /// value channels and never a result row. The served path binds the usage of the
    /// caller's tenant and graph; unbound it is a typed error, never an empty set.
    UsageScan { view: UsageView },
    /// SOURCE (MEDULLA-FEDERATED-QUERY-R078.7, UQL `COMPANY CONTEXT [CATEGORY name]`) — the
    /// governed company-context view: one source-bound reference per organization, role,
    /// data asset and permission node of the caller's pinned snapshot, and per time-series
    /// data asset its latest committed point. Rows carry their provenance as text columns
    /// and never a copied value. A row whose clearance exceeds the scope's is dropped.
    CompanyContextScan {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<CompanyCategory>,
    },
    /// LIMIT — top-k, respecting the current order.
    Limit { k: usize },
    /// PROJECT (UQL `RETURN`, UQL-08) — name the score CHANNELS the result carries per
    /// row, alongside `id` and the current `score`. Every scoring op records its score
    /// under a fixed channel name (`similarity`, `text`, `belief`, `window`, …; see
    /// `medulla_plan::channels`) so results of several scoring stages coexist instead of the
    /// last one overwriting the others. Rows pass through unchanged; a channel no op
    /// produced for a row is `None`.
    Project { channels: Vec<String> },
}

/// A logical plan: an ordered list of [`Op`]s over one `RowSet`. The serializable
/// wire payload of `Method::UnifiedQuery` (CONCEPT:AU-KG.compute.vector).
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct Plan {
    pub ops: Vec<Op>,
    /// The caller scope every scan leaf enforces, injected by the served Uql
    /// path after planning (MEDULLA-FEDERATED-QUERY-R078.2/.3); `None` for a
    /// plan that never passed scope injection. The scope is server-owned: the
    /// served path overwrites any client-supplied value, and a statement whose
    /// scope cannot bind is refused before execution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<PlanScope>,
    /// MEDULLA-FEDERATED-QUERY-R039: answer a served `UnifiedQuery` as `RankedRows`
    /// (the rows plus the typed `Shortfall` of a top-`k` rank that could not return
    /// `k`) instead of the bare row list. Read only by the served handler; its answer
    /// is not cached.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub report_shortfall: bool,
}

/// The scan-leaf classes a plan-level scope predicate rides on
/// (MEDULLA-FEDERATED-QUERY-R078.2). Closed: a plan op is scorable only when
/// it is one of these; the executor's feature-gated source leaves (foreign,
/// spatial, tsdb, tensor, OWL) scope under their own requirements.
#[cfg(feature = "query")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PlanScopeLeaf {
    /// A graph node-scan leaf (`Op::Scan`, `Op::ScanAll`).
    Graph,
    /// A graph edge-scan leaf (`Op::Traverse`, `Op::Expand`).
    Edge,
    /// A vector-scan leaf (`Op::Rank`, `Op::RankEmbed`).
    Vector,
}

/// The caller scope a plan carries into execution (MEDULLA-FEDERATED-QUERY-R078.2):
/// the closed tenant and clearance predicate set every scoped scan leaf enforces.
/// The validated owner is `medulla_table_scope::plan_scope::PlanScope`; this wire
/// form is what `inject_scope` stamps onto the plan so the statement that reaches
/// execution carries the predicate.
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PlanScope {
    /// The tenant whose rows may be read.
    pub tenant: String,
    /// Clearance labels available to the caller.
    #[serde(default)]
    pub clearance_labels: Vec<String>,
    /// Whether the tenant and labels came from verified authority.
    #[serde(default)]
    pub verified: bool,
    /// The closed leaf classes the predicate rides on — the default rule
    /// `scan_all_leaves` names all three.
    #[serde(default)]
    pub leaves: Vec<PlanScopeLeaf>,
    /// The canonical scopes of the other tenants the reader may read (its sharing ancestors),
    /// resolved once per request from the stored tenant tree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tenant_reach: Vec<String>,
}

#[cfg(feature = "query")]
impl PlanScope {
    /// The closed predicate set this scope stamps, rendered one text per
    /// predicate (MEDULLA-FEDERATED-QUERY-R078.5): the tenant equality, then the
    /// clearance-label set. `EXPLAIN` and the executed-plan trace print these.
    pub fn predicate_texts(&self) -> Vec<String> {
        vec![
            format!("tenant = {}", self.tenant),
            format!("clearance subset of [{}]", self.clearance_labels.join(", ")),
        ]
    }
}

#[cfg(feature = "query")]
impl Plan {
    pub fn new(ops: Vec<Op>) -> Self {
        Self {
            ops,
            scope: None,
            report_shortfall: false,
        }
    }
}

/// Which kind of policy an [`AppliedPolicy`] record names
/// (MEDULLA-FEDERATED-QUERY-R706.5).
#[cfg(feature = "query")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PolicyKind {
    /// A column mask.
    Mask,
    /// A row filter.
    RowFilter,
    /// A shape policy (MEDULLA-FEDERATED-QUERY-R706.8); the record's `tag` is the policy id
    /// and its `column` is the policy effect, `filter` or `refuse`.
    Shape,
}

/// One applied policy: the `EXPLAIN` evidence record (MEDULLA-FEDERATED-QUERY-R706.5).
/// It names the tag, the kind and the column and carries NO masked value.
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AppliedPolicy {
    pub tag: String,
    pub kind: PolicyKind,
    /// The column the mask covers (Mask), as the caller named it, or the effect (Shape). Empty for a
    /// RowFilter: its condition can name the row it hides.
    pub column: String,
}

/// A plan a plan-evolution run kept for a foreign source the statement reads, with the
/// measurements that kept it (MEDULLA-FEDERATED-QUERY-R091.5).
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct KeptPlanReport {
    /// The redacted label of the source.
    pub source: String,
    /// The digest of the kept plan.
    pub plan_digest: String,
    /// The downtime job whose receipt kept the plan.
    pub receipt_job_id: String,
    /// The digest of the plan the kept plan replaced.
    pub baseline_digest: String,
    /// How many times the kept plan was replayed.
    pub replays: u32,
    pub p50_before_us: u64,
    pub p50_after_us: u64,
    pub bytes_before: u64,
    pub bytes_after: u64,
}

/// One result row of a UQL statement (UQL-08): `id`, the final `score`, and the value of
/// each requested channel (aligned to [`UqlResult`]'s `columns`; `None` where no stage
/// produced that channel for the row). Channels are `f64` (EH-521): a series value channel
/// (`TSSCAN`'s `v0..vk`, a `DERIVE` alias) is exact; a score channel is its `f32` widened.
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct UqlRow {
    pub id: String,
    pub score: Option<f32>,
    pub channels: Vec<Option<f64>>,
    /// `WITH KNOWLEDGE` (EH-450): the row's knowledge record; `None` without it.
    #[serde(default)]
    pub knowledge: Option<UqlKnowledge>,
    /// `WITH PROOF` (EH-448): why the row is in the result; `None` without it.
    #[serde(default)]
    pub proof: Option<UqlRowProof>,
    /// A source row's answer provenance (MEDULLA-FEDERATED-QUERY-R722.5): the named text
    /// channels a non-materialised source attached to the row (connector, contract IRI,
    /// mapping IRI, fetch time). Empty, and omitted on the wire, for a stored row.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub provenance: std::collections::BTreeMap<String, String>,
}

/// One foreign source's part in a served statement (MEDULLA-CQ-CONN-R090).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct UqlSourceCoverage {
    /// The source name the statement used.
    pub source: String,
    /// Whether the source was read for this caller.
    pub used: bool,
    /// Why an unused source was not read: the snake_case form of the
    /// source-authority `NotUsedReason` (`unconnected` for a source absent from the
    /// caller's owner-scoped catalog, which is also how a source another owner holds
    /// appears, so the entry never confirms that it exists). `None` when used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A row's knowledge-frame state on the wire (EH-450 row contract,
/// MEDULLA-FEDERATED-QUERY-R028.1): the wire form of
/// `medulla_retrieval::knowledge::FrameState`. `resolved` is the only servable
/// state — the row's provenance and policy frames came from the SAME pinned
/// graph snapshot; `missing` is a typed absence (never an empty success);
/// `stale` came from a different snapshot.
#[cfg(feature = "query")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum UqlFrameState {
    /// The frame's refs all came from one pinned graph snapshot.
    Resolved,
    /// The frame was omitted — no snapshot binding. Not an empty success.
    #[default]
    Missing,
    /// The frame came from a different snapshot than the pinned one.
    Stale,
}

/// A row's knowledge record (EH-450, UQL `WITH KNOWLEDGE [(col, …)]`) — the wire form of
/// medulla-plan's `KnowledgeRow`, re-materialized from the SAME snapshot the query ran over.
/// Times are the node's own bitemporal window; the list fields are the epistemic
/// neighbourhood (empty, never fabricated, when the row has none or `epistemic_resolved`
/// is false because the build has no epistemic layer).
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct UqlKnowledge {
    pub kind: String,
    pub confidence: f64,
    pub valid_from: Option<u64>,
    pub valid_until: Option<u64>,
    pub tx_from: Option<u64>,
    pub tx_until: Option<u64>,
    /// The requested columns present on the row, as one JSON object; `None` when the
    /// statement named no columns.
    pub projection: Option<serde_json::Value>,
    pub epistemic_resolved: bool,
    pub source_refs: Vec<String>,
    /// Ids of the row's committed evidence loci.
    pub evidence_refs: Vec<String>,
    pub policy_labels: Vec<String>,
    /// Per-row provenance/policy frame states (MEDULLA-FEDERATED-QUERY-R028.1);
    /// only `resolved` frames are served, refused otherwise.
    pub provenance_frame: UqlFrameState,
    pub policy_frame: UqlFrameState,
    pub contradiction_ids: Vec<String>,
    pub proof_ids: Vec<String>,
    pub transformation_ids: Vec<String>,
    pub alternative_ids: Vec<String>,
}

/// Whether a `WITH PROOF` row proof certifies the row (EH-448).
#[cfg(feature = "query")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum UqlProofCoverage {
    /// Every stage that admitted rows is proof-carrying and each of its proofs is
    /// complete; the remaining stages only order, score or cut rows.
    Complete,
    /// Some admitting stage carries no proof (see its `Unproved` step), or a
    /// proof-carrying stage's own proof is partial.
    Partial,
}

/// One stage's contribution to a row proof (EH-448). `clause` is the admitting stage in
/// canonical UQL. The variant names the kind of step; the field is the clause text, not a
/// lifecycle position (MEDULLA-FEDERATED-QUERY-R739.3).
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum UqlProofStep {
    /// A `SPARQL … VAR v` source: the witness of a solution binding `v` to the row — the
    /// ground triples instantiating the query's patterns (EH-197).
    #[cfg(feature = "owl")]
    Sparql {
        clause: String,
        proof: crate::rdf_report::SparqlRowProof,
    },
    /// A `REASON` stage: the OWL proof that the row is a member of the target class — an
    /// asserted type fact plus the TBox subsumption chain (EH-197's OWL side).
    #[cfg(feature = "owl")]
    Reason {
        clause: String,
        proof: crate::rdf_report::ProofNodeWire,
    },
    /// A stage that admitted or produced rows without carrying a proof.
    Unproved { clause: String },
}

/// Why a row is in a `WITH PROOF` result (EH-448): one step per admitting stage, in
/// pipeline order, and whether together they certify the row.
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct UqlRowProof {
    pub coverage: UqlProofCoverage,
    pub steps: Vec<UqlProofStep>,
}

/// MEDULLA-FEDERATED-QUERY-R738.17: the state of one stage report, the closed state set of
/// `UqlMachine`. `Planned` is the initial state (an `EXPLAIN` estimate); `Measured` is the
/// terminal state reached when `PROFILE` attaches the actual rows and time. The only
/// transition function is `UqlStage::apply` (`uql_machine.rs`).
#[cfg(feature = "query")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum UqlStage {
    /// The report carries the cost model's estimate only.
    Planned,
    /// The report carries the measured rows and time as well.
    Measured,
}

/// MEDULLA-FEDERATED-QUERY-R720.6: the modality one UQL stage runs in. UQL has no stage keyword
/// called SQL: a source read through the federation is the SQL-engine path, and its modality is
/// named `foreign`.
#[cfg(feature = "query")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum UqlModality {
    Graph,
    Vector,
    Text,
    Sparql,
    Foreign,
    Epistemic,
    Spatial,
    Tensor,
    Stream,
    Timeseries,
    Probabilistic,
    Udf,
}

/// One pipeline stage in an `EXPLAIN` / `PROFILE` report (UQL-09).
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct UqlStageReport {
    /// The stage in canonical UQL.
    pub clause: String,
    /// The modality the stage runs in (MEDULLA-FEDERATED-QUERY-R720.6).
    pub modality: UqlModality,
    /// The lifecycle state of this report; `rows` and `micros` are present exactly when it
    /// is `Measured`, and only `UqlStageReport::measured` writes them.
    pub stage: UqlStage,
    /// The cost model's estimated output rows.
    pub estimated_rows: f64,
    /// Actual output rows (`PROFILE` only).
    pub rows: Option<u64>,
    /// Wall time in microseconds (`PROFILE` only).
    pub micros: Option<u64>,
}

/// The result of a `Method::Uql` statement (UQL-07/08/09).
#[cfg(feature = "query")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum UqlResult {
    /// Executed rows; `columns` are the `RETURN`ed score channels.
    Rows {
        columns: Vec<String>,
        rows: Vec<UqlRow>,
        warnings: Vec<String>,
        /// MEDULLA-FEDERATED-QUERY-R088.1: the graph snapshot revision the rows were
        /// read from. No hidden-row count is carried: it would leak row existence
        /// across visibility.
        #[serde(default)]
        snapshot_revision: u64,
        /// MEDULLA-FEDERATED-QUERY-R088.1: the epistemic layer revision of the same
        /// snapshot; 0 when the build has no epistemic layer.
        #[serde(default)]
        knowledge_revision: u64,
        /// MEDULLA-CQ-CONN-R090: one entry per foreign source the statement names, in
        /// plan order, when it ran against host-driven foreign reads. A source the
        /// caller cannot read adds no rows and is listed here as not used. Empty (and
        /// omitted on the wire) for a statement that names no foreign source.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        source_coverage: Vec<UqlSourceCoverage>,
        /// MEDULLA-FEDERATED-QUERY-R032.100: one entry per input seed row of a
        /// `PROPAGATE ... RISK HISTORY` stage; empty (and omitted) otherwise.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        historical_risk: Vec<crate::impact_risk::HistoricalRisk>,
        /// MEDULLA-DECISION-ENGINE-R144.8: the budget the statement ran under and what it
        /// spent, present exactly when the request carried a budget. `applied_budget` is the
        /// caller budget clamped field-wise to the tenant ceiling.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cost: Option<Box<crate::indexless_cost::CostReport>>,
    },
    /// `EXPLAIN`: the canonical and the optimized plan, per-stage estimates, and
    /// whether the plan is incrementally maintainable (with the reason when not).
    Explain {
        /// Server-computed SHA-256 of the exact named-MessagePack plan used for
        /// this statement.  The standalone planner leaves this absent; the
        /// authenticated server fills it before returning an EXPLAIN so a
        /// foreign-read host never has to reproduce planner serialization.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan_digest: Option<medulla_method_contract::contract::Digest256>,
        /// Server-computed digest of the exact UQL text and typed parameter map.
        /// A host must use this value when opening the correlated foreign read;
        /// it must not locally reconstruct the MessagePack/framing convention.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        query_digest: Option<medulla_method_contract::contract::Digest256>,
        canonical: String,
        optimized: String,
        stages: Vec<UqlStageReport>,
        incremental: bool,
        incremental_note: String,
        warnings: Vec<String>,
        /// MEDULLA-FEDERATED-QUERY-R720.8: how many nodes the plan DAG holds. A linear
        /// pipeline holds one node per stage.
        #[serde(default)]
        plan_node_count: u32,
        /// MEDULLA-FEDERATED-QUERY-R720.8: how many roots (nodes no other node consumes)
        /// the plan DAG has. One program compiles to one plan with one root.
        #[serde(default)]
        plan_root_count: u32,
        /// MEDULLA-FEDERATED-QUERY-R720.4: how many distinct plan ids the program ran under.
        /// The authenticated server fills it from the one plan digest `handle_uql` computes
        /// over the whole bound program, so a served program reports 1; the standalone
        /// planner leaves it 0.
        #[serde(default)]
        plan_id_count: u32,
        /// MEDULLA-FEDERATED-QUERY-R078.5: the tenant the executed plan was scoped to;
        /// absent when the plan carries no scope (a standalone planner run).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan_scope_tenant: Option<String>,
        /// MEDULLA-FEDERATED-QUERY-R078.5: the closed predicate set the scope stamped
        /// onto the plan, one text per predicate.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        plan_scope_predicates: Vec<String>,
        /// MEDULLA-FEDERATED-QUERY-R706.5: each tag-based mask and row filter the
        /// executed plan is rewritten under, in the order `apply_policies` applied
        /// them. No masked value rides on a record.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        applied_policies: Vec<AppliedPolicy>,
        /// MEDULLA-FEDERATED-QUERY-R091.5: the kept plan of each foreign source the
        /// statement reads that has one, in plan order, with its measured evidence.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        kept_plans: Vec<KeptPlanReport>,
        /// MEDULLA-CQ-ORCH-R011.3: the digest of the baseline plan in force for the first
        /// observed foreign source the statement reads; set only when `kept_plans` is empty.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        baseline_digest: Option<String>,
    },
    /// `PROFILE`: the rows plus per-stage actual rows and time.
    Profile {
        columns: Vec<String>,
        rows: Vec<UqlRow>,
        stages: Vec<UqlStageReport>,
        warnings: Vec<String>,
        /// MEDULLA-FEDERATED-QUERY-R088.1: the graph snapshot revision the rows were
        /// read from. No hidden-row count is carried: it would leak row existence
        /// across visibility.
        #[serde(default)]
        snapshot_revision: u64,
        /// MEDULLA-FEDERATED-QUERY-R088.1: the epistemic layer revision of the same
        /// snapshot; 0 when the build has no epistemic layer.
        #[serde(default)]
        knowledge_revision: u64,
        /// MEDULLA-FEDERATED-QUERY-R078.5: the tenant the executed plan was scoped to;
        /// absent when the plan carries no scope (a standalone planner run).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan_scope_tenant: Option<String>,
        /// MEDULLA-FEDERATED-QUERY-R078.5: the closed predicate set the scope stamped
        /// onto the plan, one text per predicate.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        plan_scope_predicates: Vec<String>,
    },
}

#[cfg(all(test, feature = "query"))]
mod tests {
    use super::*;

    fn bounded<T, const N: usize>(values: Vec<T>) -> BoundedVec<T, N> {
        BoundedVec::new(values).unwrap()
    }

    // spec: MEDULLA-FEDERATED-QUERY-R040.1.1
    #[test]
    fn retrieval_constraints_round_trip_and_refuse_unknown_operator() {
        let constraints = RetrievalConstraints {
            graph_revision: 9,
            entity_predicates: bounded(vec![
                EntityPredicate::Eq {
                    property: "kind".into(),
                    value: PredLiteral::Str("person".into()),
                },
                EntityPredicate::Ge {
                    property: "age".into(),
                    value: PredLiteral::Num(18.0),
                },
                EntityPredicate::Ne {
                    property: "active".into(),
                    value: PredLiteral::Bool(false),
                },
                EntityPredicate::In {
                    property: "city".into(),
                    values: bounded(vec![
                        PredLiteral::Str("oslo".into()),
                        PredLiteral::Str("rome".into()),
                    ]),
                },
            ]),
            relationship_predicates: bounded(vec![
                RelationshipPredicate {
                    edge_kind: "works_for".into(),
                    direction: EdgeDir::Out,
                    target: EntityPredicate::Eq {
                        property: "kind".into(),
                        value: PredLiteral::Str("company".into()),
                    },
                    quantifier: RelationshipQuantifier::Exists,
                },
                RelationshipPredicate {
                    edge_kind: "blocked_by".into(),
                    direction: EdgeDir::In,
                    target: EntityPredicate::Gt {
                        property: "risk".into(),
                        value: PredLiteral::Num(0.5),
                    },
                    quantifier: RelationshipQuantifier::NotExists,
                },
            ]),
        };
        constraints.validate().unwrap();
        let wire = serde_json::to_string(&constraints).unwrap();
        let back: RetrievalConstraints = serde_json::from_str(&wire).unwrap();
        assert_eq!(back, constraints);
        // Both quantifiers survive the round trip.
        assert!(wire.contains("\"exists\"") && wire.contains("\"not_exists\""));

        // An unknown operator, quantifier or field never decodes.
        let unknown_operator = r#"{"graph_revision":1,"entity_predicates":[
            {"operator":"like","property":"name","value":{"Str":"a%"}}]}"#;
        assert!(serde_json::from_str::<RetrievalConstraints>(unknown_operator).is_err());
        let unknown_quantifier = r#"{"graph_revision":1,"relationship_predicates":[
            {"edge_kind":"e","direction":"Out","quantifier":"maybe",
             "target":{"operator":"eq","property":"p","value":{"Str":"v"}}}]}"#;
        assert!(serde_json::from_str::<RetrievalConstraints>(unknown_quantifier).is_err());
        let unknown_field = r#"{"graph_revision":1,"extra":true}"#;
        assert!(serde_json::from_str::<RetrievalConstraints>(unknown_field).is_err());

        // Structural validation: empty property, empty IN, empty edge kind.
        let empty_property = RetrievalConstraints {
            graph_revision: 1,
            entity_predicates: bounded(vec![EntityPredicate::Eq {
                property: " ".into(),
                value: PredLiteral::Bool(true),
            }]),
            relationship_predicates: BoundedVec::default(),
        };
        assert!(empty_property.validate().is_err());
        let empty_in = EntityPredicate::In {
            property: "p".into(),
            values: BoundedVec::default(),
        };
        assert!(empty_in.validate().is_err());
        let empty_edge = RelationshipPredicate {
            edge_kind: String::new(),
            direction: EdgeDir::Both,
            target: EntityPredicate::Eq {
                property: "p".into(),
                value: PredLiteral::Bool(true),
            },
            quantifier: RelationshipQuantifier::Exists,
        };
        assert!(empty_edge.validate().is_err());

        // Every list is bounded: one more than the bound is refused at decode.
        let too_many = format!(
            r#"{{"graph_revision":1,"entity_predicates":[{}]}}"#,
            vec![
                r#"{"operator":"eq","property":"p","value":{"Str":"v"}}"#;
                MAX_RETRIEVAL_PREDICATES + 1
            ]
            .join(",")
        );
        assert!(serde_json::from_str::<RetrievalConstraints>(&too_many).is_err());
    }

    // spec: MEDULLA-FEDERATED-QUERY-R088.1
    #[test]
    fn uql_header_round_trips_with_defaults() {
        for result in [
            UqlResult::Rows {
                columns: vec!["score".into()],
                rows: vec![],
                warnings: vec![],
                snapshot_revision: 7,
                knowledge_revision: 3,
                source_coverage: vec![
                    UqlSourceCoverage {
                        source: "a".into(),
                        used: true,
                        reason: None,
                    },
                    UqlSourceCoverage {
                        source: "b".into(),
                        used: false,
                        reason: Some("unconnected".into()),
                    },
                ],
                historical_risk: vec![],
                cost: None,
            },
            UqlResult::Profile {
                columns: vec![],
                rows: vec![],
                stages: vec![],
                warnings: vec!["w".into()],
                snapshot_revision: 9,
                knowledge_revision: 0,
                plan_scope_tenant: Some("tenant-a".into()),
                plan_scope_predicates: vec!["tenant = tenant-a".into()],
            },
        ] {
            let bytes = rmp_serde::to_vec_named(&result).unwrap();
            let back: UqlResult = rmp_serde::from_slice(&bytes).unwrap();
            assert_eq!(back, result);
        }
        // A header-less payload (the pre-header row shape) decodes with both
        // revisions defaulted to 0.
        let legacy = serde_json::json!({
            "Rows": {"columns": [], "rows": [], "warnings": []}
        });
        let back: UqlResult = serde_json::from_value(legacy).unwrap();
        assert_eq!(
            back,
            UqlResult::Rows {
                columns: vec![],
                rows: vec![],
                warnings: vec![],
                snapshot_revision: 0,
                knowledge_revision: 0,
                source_coverage: vec![],
                historical_risk: vec![],
                cost: None,
            }
        );
    }
}

#[cfg(all(test, feature = "query"))]
mod retrieval_constraints_tests {
    use super::*;

    fn sample_constraints() -> RetrievalConstraints {
        RetrievalConstraints {
            graph_revision: 17,
            entity_predicates: BoundedVec::new(vec![
                EntityPredicate::Eq {
                    property: "kind".to_string(),
                    value: PredLiteral::Str("Document".to_string()),
                },
                EntityPredicate::In {
                    property: "priority".to_string(),
                    values: BoundedVec::new(vec![PredLiteral::Num(1.0), PredLiteral::Num(2.0)])
                        .expect("two values are inside the bound"),
                },
            ])
            .expect("two predicates are inside the bound"),
            relationship_predicates: BoundedVec::new(vec![
                RelationshipPredicate {
                    edge_kind: "supports".to_string(),
                    direction: EdgeDir::Out,
                    target: EntityPredicate::Eq {
                        property: "id".to_string(),
                        value: PredLiteral::Str("doc-2".to_string()),
                    },
                    quantifier: RelationshipQuantifier::Exists,
                },
                RelationshipPredicate {
                    edge_kind: "contradicts".to_string(),
                    direction: EdgeDir::In,
                    target: EntityPredicate::Eq {
                        property: "kind".to_string(),
                        value: PredLiteral::Str("Draft".to_string()),
                    },
                    quantifier: RelationshipQuantifier::NotExists,
                },
            ])
            .expect("two predicates are inside the bound"),
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R040.1.1
    #[test]
    fn constraints_round_trip_typed_conjunction_and_relationship_quantifiers() {
        let constraints = sample_constraints();
        assert!(constraints.validate().is_ok());

        let bytes = rmp_serde::to_vec_named(&constraints).expect("constraints serialize");
        let decoded: RetrievalConstraints =
            rmp_serde::from_slice(&bytes).expect("constraints deserialize");
        assert_eq!(decoded, constraints);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R040.1.1
    #[test]
    fn malformed_constraint_shapes_fail_before_planner_binding() {
        let mut constraints = sample_constraints();
        let mut entity = constraints.entity_predicates.as_slice().to_vec();
        entity[0] = EntityPredicate::In {
            property: "priority".to_string(),
            values: BoundedVec::default(),
        };
        constraints.entity_predicates = BoundedVec::new(entity).expect("inside the bound");
        assert_eq!(
            constraints.validate(),
            Err(
                "entity_predicates[0]: entity IN predicate must contain at least one value"
                    .to_string()
            )
        );

        constraints = sample_constraints();
        let mut relationship = constraints.relationship_predicates.as_slice().to_vec();
        relationship[0].edge_kind.clear();
        constraints.relationship_predicates =
            BoundedVec::new(relationship).expect("inside the bound");
        assert_eq!(
            constraints.validate(),
            Err(
                "relationship_predicates[0]: relationship predicate edge_kind must not be empty"
                    .to_string()
            )
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R040.1.1
    #[test]
    fn unknown_operator_and_fields_are_rejected() {
        let mut unknown_operator = serde_json::to_value(EntityPredicate::Eq {
            property: "kind".to_string(),
            value: PredLiteral::Str("Document".to_string()),
        })
        .expect("predicate serializes");
        unknown_operator["operator"] = serde_json::Value::String("contains".to_string());
        assert!(serde_json::from_value::<EntityPredicate>(unknown_operator).is_err());

        let mut unknown_field = serde_json::to_value(sample_constraints()).expect("serializes");
        unknown_field["unexpected"] = serde_json::Value::Bool(true);
        assert!(serde_json::from_value::<RetrievalConstraints>(unknown_field).is_err());
    }
}

/// MEDULLA-FEDERATED-QUERY-R002: a query/validation rejection reason is reported
/// through the caller's log, metric, or domain-specific error channel --
/// never added as a field on the core kernel row ([`UqlRow`]) schema, which
/// stays format-neutral regardless of what any given rejection says.
#[cfg(all(test, feature = "query"))]
mod kernel_row_rejection_reason_contract {
    use super::super::wire_query_uql::{UqlPrintCode, UqlPrintError};
    use super::UqlRow;

    /// A contract test: the kernel row schema's field set is exactly the
    /// row-shape fields, with no rejection/error field among them. Keyed off
    /// the type's own `serde_json::Value::Object` keys, so a field added
    /// later (reason, error, rejected_because, ...) fails this test instead
    /// of silently riding onto every row.
    // spec: MEDULLA-FEDERATED-QUERY-R002
    #[test]
    fn kernel_row_schema_carries_no_rejection_reason_field() {
        let row = UqlRow {
            id: "n1".to_string(),
            score: None,
            channels: Vec::new(),
            knowledge: None,
            proof: None,
            provenance: Default::default(),
        };
        let value = serde_json::to_value(&row).expect("UqlRow must serialize");
        let obj = value
            .as_object()
            .expect("UqlRow serializes to a JSON object");
        let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["channels", "id", "knowledge", "proof", "score"],
            "UqlRow gained/lost a field -- MEDULLA-FEDERATED-QUERY-R002 requires no \
             rejection-reason field ever rides on the kernel row schema"
        );
        for forbidden in ["reason", "rejection_reason", "error", "rejected_because"] {
            assert!(
                !obj.contains_key(forbidden),
                "kernel row schema must never carry a {forbidden:?} field"
            );
        }
    }

    /// Negative test: a rejection reason IS observable -- just through the
    /// domain-specific error channel ([`UqlPrintError`]), not the row.
    // spec: MEDULLA-FEDERATED-QUERY-R002
    #[test]
    fn rejection_reason_is_observable_through_the_domain_error_channel() {
        let err = UqlPrintError {
            code: UqlPrintCode::NonFiniteNumber,
            detail: "channel value was NaN".to_string(),
        };
        assert!(err.to_string().contains("channel value was NaN"));
        assert_eq!(err.detail, "channel value was NaN");
    }
}
