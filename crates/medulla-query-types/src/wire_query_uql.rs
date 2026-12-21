//! UQL PRINTER (UQL-06) — `Plan` → canonical UQL text.
//!
//! The inverse of `medulla_uql::parse`: for every plan the printer accepts,
//! `parse(print(plan)) == canonicalize(plan)` (proved by medulla-plan's round-trip property
//! test and its every-variant walk). It lives HERE, beside the wire types, rather than in
//! medulla-plan, because only this crate sees the exact feature set each `Op`/`Pred` variant is
//! compiled under: every match below is exhaustive with no catch-all, so adding a wire
//! variant is a compile error until it has a UQL spelling.
//!
//! The printer refuses — with a named [`UqlPrintCode`], never a lossy spelling — the few
//! values UQL deliberately cannot carry: non-finite numbers, credential-bearing foreign
//! specs (a secret or DSN must never be written into query text, which is logged, cached
//! and model-generated), an unknown window aggregate, and empty connectives.

use super::*;

/// Why a plan has no canonical UQL spelling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UqlPrintCode {
    /// NaN or ±∞ — UQL numbers are finite.
    NonFiniteNumber,
    /// `And`/`Or` with fewer than two members, an empty `IN` list, or a `Filter` with
    /// no predicates — shapes whose only spelling would re-parse to something else.
    DegenerateShape,
    /// A `ForeignScan` spec carrying a secret, signed context or DSN. Register the
    /// source (`RegisterForeignSource`) and use `FOREIGN SCAN '<name>'`.
    CredentialBearingSpec,
    /// A `WindowAgg` aggregate outside the closed set the executor recognizes.
    UnknownAggregate,
}

impl UqlPrintCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NonFiniteNumber => "UQL_PRINT_NON_FINITE_NUMBER",
            Self::DegenerateShape => "UQL_PRINT_DEGENERATE_SHAPE",
            Self::CredentialBearingSpec => "UQL_PRINT_CREDENTIAL_BEARING_SPEC",
            Self::UnknownAggregate => "UQL_PRINT_UNKNOWN_AGGREGATE",
        }
    }
}

/// A printer refusal: the code plus what was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UqlPrintError {
    pub code: UqlPrintCode,
    pub detail: String,
}

impl std::fmt::Display for UqlPrintError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.detail)
    }
}

pub(super) type Printed = Result<String, UqlPrintError>;

pub(super) fn refuse(code: UqlPrintCode, detail: impl Into<String>) -> UqlPrintError {
    UqlPrintError {
        code,
        detail: detail.into(),
    }
}

/// Every word the UQL grammar gives meaning to. An identifier that equals one of these
/// (case-insensitively) is printed back-quoted so it can never be read as the keyword.
/// medulla-plan's grammar test asserts its keyword set is a subset of this list.
pub const UQL_RESERVED_WORDS: &[&str] = &[
    "ABSENCE",
    "ADD",
    "AGAINST",
    "AGENT",
    "AGGREGATE",
    "ALIGN",
    "AND",
    "ANTI",
    "AS",
    "ASOF",
    "ASOF_HOLD",
    "ASSEMBLE",
    "ASSETS",
    "AT",
    "ATTRIBUTE",
    "AVG",
    "AXIS",
    "BBOX",
    "BELIEF",
    "BERNOULLI",
    "BETWEEN",
    "BOOTSTRAP",
    "BUDGET",
    "BUFFER",
    "BY",
    "CALL",
    "CASCADE",
    "CATEGORY",
    "CENTROID",
    "CEP",
    "CLOCK",
    "CLUSTER",
    "COMPANY",
    "CONDITIONAL",
    "CONFIDENCE",
    "CONFORMING",
    "CONTAINS",
    "CONTEXT",
    "CONTRADICTS",
    "CONVEX_HULL",
    "COUNT",
    "COVERS",
    "CROSSES",
    "DECAY",
    "DECIDE",
    "DESC",
    "DECISIONS",
    "DEFAULT",
    "DERIVE",
    "DIFFERENCE",
    "DISCORD",
    "DISJOINT",
    "DIV",
    "DWITHIN",
    "EACH",
    "EDGES",
    "EMBEDDING",
    "ENGINE",
    "EQUALS",
    "EVALUATE",
    "EVENTS",
    "EVIDENCE",
    "EXISTS",
    "EXPECTATION",
    "EXPLAIN",
    "FALSE",
    "FEDERATION",
    "FOR",
    "FOREIGN",
    "FROM",
    "FUSE",
    "GAUSSIAN",
    "GROUP",
    "HALF_LIFE",
    "HISTORY",
    "HOPS",
    "HORIZONS",
    "HTTP",
    "ID",
    "IN",
    "INTERSECTION",
    "IS",
    "JOIN",
    "JSON",
    "JSONPATH",
    "K",
    "KEEP",
    "KEY",
    "KNOWLEDGE",
    "LABEL",
    "LAYERS",
    "LEAST",
    "LEFT",
    "LENGTH",
    "LET",
    "LIKE",
    "LIMIT",
    "LINEAR",
    "LOCALE",
    "MARGINAL",
    "MATCH",
    "MAX",
    "MEAN",
    "MENTIONS",
    "MIN",
    "MMR",
    "MOTIF",
    "MUL",
    "NEAREST",
    "NODE_DISTANCE",
    "NOISY_OR",
    "NONEMPTY",
    "NOT",
    "NULL",
    "OF",
    "ONTOLOGY",
    "OR",
    "ORDER",
    "OVERLAPS",
    "OWEN",
    "PATH",
    "PROB",
    "PROFILE",
    "PROOF",
    "PROPAGATE",
    "QUERIES",
    "RANK",
    "REASON",
    "REDUCE",
    "RELIABILITY",
    "REQUIRE",
    "REPROJECT",
    "RERANK",
    "RETURN",
    "RISK",
    "RULE",
    "SAMPLE",
    "SAMPLES",
    "SCAN",
    "SCORE",
    "SEED",
    "SENSOR",
    "SEQ",
    "SHAPE",
    "SHAPLEY",
    "SIMPLIFY",
    "SKILL",
    "SKIP",
    "SLICE",
    "SLIDING",
    "SOURCE",
    "SPARQL",
    "SPATIAL",
    "SQL",
    "STEP",
    "STORED",
    "SUB",
    "SUM",
    "SUPPORTED",
    "TENSOR",
    "TEXT",
    "THEN",
    "TO",
    "TOLERANCE",
    "TOP",
    "TOUCHES",
    "TRAVERSE",
    "TRUE",
    "TSSCAN",
    "TUMBLING",
    "TX",
    "UDF",
    "UNIFORM",
    "UNION",
    "UQL",
    "USAGE",
    "USING",
    "VALID",
    "VALIDATE",
    "VAR",
    "VARIANCE",
    "VIOLATING",
    "WHERE",
    "WIDTH",
    "WINDOW",
    "WITH",
    "WITHIN",
];

/// The aggregates `WindowAgg` accepts (the executor's closed set, canonical names).
pub const UQL_WINDOW_AGGREGATES: &[&str] = &["mean", "sum", "min", "max", "count", "first", "last"];

// ── lexical helpers ─────────────────────────────────────────────────────────────

/// A single-quoted UQL string literal; `'` doubles. Total over every `&str`.
pub fn uql_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// An identifier: bare when it is a plain ASCII word that is not reserved, back-quoted
/// (`` ` `` doubles) otherwise. Total over every `&str`.
pub fn uql_ident(s: &str) -> String {
    let plain = s
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let reserved = UQL_RESERVED_WORDS.iter().any(|w| w.eq_ignore_ascii_case(s));
    if plain && !reserved {
        s.to_string()
    } else {
        format!("`{}`", s.replace('`', "``"))
    }
}

/// A finite `f64` in the shortest text that parses back to the identical value.
pub fn uql_num(n: f64) -> Printed {
    if n.is_finite() {
        Ok(format!("{n}"))
    } else {
        Err(refuse(UqlPrintCode::NonFiniteNumber, format!("{n}")))
    }
}

/// A finite `f32`, printed in `f32`'s own shortest round-trip form (never widened).
pub fn uql_num32(n: f32) -> Printed {
    if n.is_finite() {
        Ok(format!("{n}"))
    } else {
        Err(refuse(UqlPrintCode::NonFiniteNumber, format!("{n}")))
    }
}

/// `KEYWORD 'quoted'` — the shape of every single-string clause.
pub(super) fn keyword_quoted(keyword: &str, value: &str) -> Printed {
    Ok(format!("{keyword} {}", uql_quote(value)))
}

pub(super) fn list<T>(items: &[T], each: impl Fn(&T) -> Printed) -> Printed {
    let parts = items.iter().map(each).collect::<Result<Vec<_>, _>>()?;
    Ok(format!("[{}]", parts.join(", ")))
}

/// A JSON literal: scalars in UQL scalar syntax, containers as `JSON '<text>'`.
pub fn uql_json(value: &serde_json::Value) -> Printed {
    Ok(match value {
        serde_json::Value::Null => "NULL".into(),
        serde_json::Value::Bool(b) => uql_bool(*b).into(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => uql_quote(s),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            format!("JSON {}", uql_quote(&value.to_string()))
        }
    })
}

pub(super) fn uql_bool(b: bool) -> &'static str {
    if b {
        "TRUE"
    } else {
        "FALSE"
    }
}

// ── plans ───────────────────────────────────────────────────────────────────────

impl Plan {
    /// Canonical UQL for this plan (one `|>`-separated pipeline). See the module docs
    /// for the round-trip contract and the refusals.
    pub fn to_uql(&self) -> Printed {
        let stages = self.ops.iter().map(uql_op).collect::<Result<Vec<_>, _>>()?;
        Ok(stages.join("\n  |> "))
    }
}

/// One op's canonical UQL clause.
pub fn uql_op(op: &Op) -> Printed {
    match op {
        Op::Scan { label } => scan(label),
        Op::ScanAll {} => fixed("MATCH ()"),
        Op::Filter { preds } => filter(preds),
        Op::Traverse { rel, min, max } => traverse(rel, *min, *max),
        Op::Expand {
            rel,
            dir,
            min,
            max,
            edge_preds,
        } => expand(rel.as_deref(), *dir, (*min, *max), edge_preds),
        Op::Propagate {
            model,
            rel,
            dir,
            edge_preds,
            hops,
            default_transmission,
            risk_history,
        } => propagate(
            *model,
            &edge_pattern(rel.as_deref(), *dir, edge_preds)?,
            *hops,
            *default_transmission,
            risk_history.as_ref(),
        ),
        Op::Rank { query } => rank(query),
        Op::RankEmbed { text } => keyword_quoted("RANK BY ~", text),
        Op::RankNodeDistance { center } => keyword_quoted("RERANK NODE_DISTANCE FROM", center),
        Op::RankMentions {} => fixed("RERANK MENTIONS"),
        Op::RankMmr { lambda, k } => rank_mmr(*lambda, *k),
        #[cfg(feature = "text")]
        Op::RankText { query } => keyword_quoted("TEXT", query),
        #[cfg(feature = "text")]
        Op::FuseRrf { branches, k } => fuse(branches, *k),
        #[cfg(feature = "owl-plan")]
        Op::Reason {
            target_class,
            ontology,
        } => super::wire_query_uql_modal::reason(target_class, ontology),
        #[cfg(feature = "owl-plan")]
        Op::SparqlBgp { query, var } => super::wire_query_uql_modal::sparql(query, var),
        #[cfg(feature = "owl-plan")]
        Op::ValidateShape {
            shape,
            shapes,
            projection_base,
            keep,
            fail_on_fatal,
        } => super::wire_query_uql_modal::validate_shape(
            shape,
            shapes,
            projection_base,
            *keep,
            *fail_on_fatal,
        ),
        #[cfg(feature = "wasm-udf")]
        Op::Udf { id } => keyword_quoted("UDF", id),
        #[cfg(feature = "federation")]
        Op::ForeignScan { source, join } => {
            super::wire_query_uql_modal::foreign_scan(source, *join)
        }
        Op::AsOf { ts, axis } => as_of(*ts, *axis),
        Op::Window { secs } => window(*secs),
        Op::WindowAgg { secs, agg } => window_agg(*secs, agg),
        Op::Foreign { name } => keyword_quoted("FOREIGN", name),
        Op::Group { keys, aggs } => group(keys, aggs),
        Op::Order { keys } => order(keys),
        Op::Skip { n } => Ok(format!("SKIP {n}")),
        Op::RequireNonEmpty { code } => keyword_quoted("REQUIRE NONEMPTY", code),
        #[cfg(feature = "geo")]
        Op::SpatialScan { layer, bbox } => super::wire_query_uql_modal::spatial_scan(layer, bbox),
        #[cfg(feature = "geo")]
        Op::Reproject { to_epsg, from_epsg } => {
            super::wire_query_uql_modal::reproject(*to_epsg, *from_epsg)
        }
        #[cfg(feature = "geo")]
        Op::SpatialOp { kind } => super::wire_query_uql_modal::spatial_op(kind),
        #[cfg(feature = "tensor")]
        Op::TensorScan { layer } => keyword_quoted("TENSOR SCAN", layer),
        #[cfg(feature = "tensor")]
        Op::TensorOp { kind } => super::wire_query_uql_modal::tensor_op(kind),
        #[cfg(feature = "stream")]
        Op::Cep { pattern } => super::wire_query_uql_modal::cep(pattern),
        #[cfg(feature = "timeseries")]
        Op::SensorFuse {
            streams,
            tolerance_ns,
        } => super::wire_query_uql_modal::sensor_fuse(streams, *tolerance_ns),
        #[cfg(feature = "timeseries")]
        Op::SensorAlign {
            streams,
            clock,
            tolerance_ns,
        } => super::wire_query_uql_modal::sensor_align(streams, clock, *tolerance_ns),
        #[cfg(feature = "timeseries")]
        Op::TsScan { series, from, to } => super::wire_query_uql_modal::ts_scan(series, *from, *to),
        #[cfg(feature = "timeseries")]
        Op::Derive { columns } => super::wire_query_uql_modal::derive(columns),
        #[cfg(feature = "timeseries")]
        Op::Skill { spec } => super::wire_query_uql_modal::skill(spec),
        Op::EvaluateRule { spec } => evaluate_rule(spec),
        #[cfg(feature = "timeseries")]
        Op::Evaluate { spec } => super::wire_query_uql_modal::evaluate(spec),
        #[cfg(feature = "timeseries")]
        Op::Motif { spec } => super::wire_query_uql_modal::motif(spec),
        #[cfg(feature = "timeseries")]
        Op::Events { channels } => super::wire_query_uql_modal::events(channels),
        #[cfg(feature = "probabilistic")]
        Op::Probabilistic { query } => super::wire_query_uql_modal::probabilistic(query),
        #[cfg(feature = "epistemic")]
        Op::EvidenceFor { claim_id } => keyword_quoted("EVIDENCE FOR", claim_id),
        #[cfg(feature = "epistemic")]
        Op::EvidenceForEach => fixed("EVIDENCE EACH"),
        #[cfg(feature = "epistemic")]
        Op::Contradicts { node_id } => keyword_quoted("CONTRADICTS", node_id),
        #[cfg(feature = "epistemic")]
        Op::ContradictsEach => fixed("CONTRADICTS EACH"),
        #[cfg(feature = "epistemic")]
        Op::SupportedBy { node_id } => keyword_quoted("SUPPORTED BY", node_id),
        #[cfg(feature = "epistemic")]
        Op::BeliefAsOf { ts } => prefixed_num("BELIEF AS OF @", *ts),
        #[cfg(feature = "epistemic")]
        Op::SourceReliability { source_id } => keyword_quoted("SOURCE RELIABILITY", source_id),
        #[cfg(feature = "epistemic")]
        Op::ConfidenceOp { threshold: None } => fixed("CONFIDENCE"),
        #[cfg(feature = "epistemic")]
        Op::ConfidenceOp { threshold: Some(t) } => Ok(format!("CONFIDENCE {}", uql_num(*t)?)),
        #[cfg(feature = "epistemic")]
        Op::ExplainBelief { node_id } => keyword_quoted("EXPLAIN BELIEF", node_id),
        Op::Attribute {
            input,
            value,
            method,
        } => super::wire_query_attribution::attribute(input, *value, method),
        Op::Decay { half_life_secs } => {
            Ok(format!("DECAY HALF_LIFE {}", uql_num(*half_life_secs)?))
        }
        Op::ScoreAtLeast { min } => Ok(format!("SCORE AT LEAST {}", uql_num(*min)?)),
        Op::ClusterByEmbedding { k } => Ok(format!("CLUSTER BY EMBEDDING K {k}")),
        Op::DecisionScan { preds } => decision_scan(preds),
        Op::UsageScan { view } => Ok(usage_scan(*view).to_string()),
        Op::CompanyContextScan { category } => Ok(match category {
            Some(category) => format!("COMPANY CONTEXT CATEGORY {}", category.name()),
            None => "COMPANY CONTEXT".to_string(),
        }),
        Op::ScanEdges { rel, preds } => scan_edges(rel.as_deref(), preds),
        Op::Limit { k } => Ok(format!("LIMIT {k}")),
        Op::Project { channels } => project(channels),
    }
}

/// `DECISIONS [WHERE pred]` (EH-066).
fn decision_scan(preds: &[Pred]) -> Printed {
    if preds.is_empty() {
        return fixed("DECISIONS");
    }
    Ok(format!("DECISIONS WHERE {}", conjunction(preds)?))
}

/// `EDGES[ :rel][ WHERE <preds>]` (MEDULLA-FEDERATED-QUERY-R735).
fn scan_edges(rel: Option<&str>, preds: &[Pred]) -> Printed {
    let mut text = String::from("EDGES");
    if let Some(rel) = rel {
        text.push_str(&format!(" :{}", uql_ident(rel)));
    }
    if !preds.is_empty() {
        text.push_str(&format!(" WHERE {}", conjunction(preds)?));
    }
    Ok(text)
}

/// `USAGE QUERIES` / `USAGE ASSETS` (MEDULLA-TYPED-PACKS-R108.8).
fn usage_scan(view: UsageView) -> &'static str {
    match view {
        UsageView::Queries => "USAGE QUERIES",
        UsageView::Assets => "USAGE ASSETS",
    }
}

/// A clause with no arguments.
/// `EVALUATE RULE 'id' [ASOF ms] [COUNT n] [TEXT 'text' [LOCALE 'locale']]`
/// (MEDULLA-BUSINESS-OPS-R002.7). A `LOCALE` with no `TEXT` has no spelling.
fn evaluate_rule(spec: &crate::rule_expr::EvaluateRuleOp) -> Printed {
    let mut out = format!("EVALUATE RULE {}", uql_quote(&spec.rule));
    if let Some(as_of_ms) = spec.as_of_ms {
        out.push_str(&format!(" ASOF {as_of_ms}"));
    }
    if let Some(count) = spec.count {
        out.push_str(&format!(" COUNT {count}"));
    }
    match (&spec.text, &spec.locale) {
        (Some(text), locale) => {
            out.push_str(&format!(" TEXT {}", uql_quote(text)));
            if let Some(locale) = locale {
                out.push_str(&format!(" LOCALE {}", uql_quote(locale)));
            }
        }
        (None, Some(_)) => {
            return Err(refuse(
                UqlPrintCode::DegenerateShape,
                "EVALUATE RULE LOCALE needs a TEXT",
            ));
        }
        (None, None) => {}
    }
    Ok(out)
}

fn fixed(text: &str) -> Printed {
    Ok(text.to_string())
}

/// `PREFIX<number>` (only `BELIEF AS OF`, an epistemic clause, prints one).
#[cfg(feature = "epistemic")]
fn prefixed_num(prefix: &str, n: f64) -> Printed {
    Ok(format!("{prefix}{}", uql_num(n)?))
}

fn scan(label: &str) -> Printed {
    Ok(format!("MATCH (:{})", uql_ident(label)))
}

fn traverse(rel: &str, min: usize, max: usize) -> Printed {
    Ok(format!("TRAVERSE -[:{}]->{{{min},{max}}}", uql_ident(rel)))
}

fn rank(query: &[f32]) -> Printed {
    Ok(format!("RANK BY ~{}", list(query, |v| uql_num32(*v))?))
}

fn rank_mmr(lambda: f32, k: usize) -> Printed {
    Ok(format!("RERANK MMR {} {k}", uql_num32(lambda)?))
}

fn window(secs: f64) -> Printed {
    Ok(format!("WINDOW {} s", uql_num(secs)?))
}

fn filter(preds: &[Pred]) -> Printed {
    if preds.is_empty() {
        return Err(refuse(
            UqlPrintCode::DegenerateShape,
            "Filter with no predicates",
        ));
    }
    Ok(format!("WHERE {}", conjunction(preds)?))
}

/// `ORDER BY k [DESC] {, k [DESC]}` (MEDULLA-FEDERATED-QUERY-R734).
fn order(keys: &[OrderKey]) -> Printed {
    if keys.is_empty() {
        return Err(refuse(
            UqlPrintCode::DegenerateShape,
            "ORDER needs at least one key",
        ));
    }
    let keys: Vec<String> = keys
        .iter()
        .map(|k| {
            let name = uql_ident(&k.field);
            if k.descending {
                format!("{name} DESC")
            } else {
                name
            }
        })
        .collect();
    Ok(format!("ORDER BY {}", keys.join(", ")))
}

/// `GROUP BY k {, k} AGGREGATE agg {, agg}` (MEDULLA-FEDERATED-QUERY-R733).
fn group(keys: &[String], aggs: &[GroupAgg]) -> Printed {
    if keys.is_empty() || aggs.is_empty() {
        return Err(refuse(
            UqlPrintCode::DegenerateShape,
            "GROUP needs at least one key and one aggregate",
        ));
    }
    let keys: Vec<String> = keys.iter().map(|k| uql_ident(k)).collect();
    let aggs: Vec<String> = aggs
        .iter()
        .map(|agg| {
            let mut text = agg.func.keyword().to_string();
            if let Some(field) = &agg.field {
                text.push_str(&format!("({})", uql_ident(field)));
            }
            if let Some(alias) = &agg.alias {
                text.push_str(&format!(" AS {}", uql_ident(alias)));
            }
            text
        })
        .collect();
    Ok(format!(
        "GROUP BY {} AGGREGATE {}",
        keys.join(", "),
        aggs.join(", ")
    ))
}

fn project(channels: &[String]) -> Printed {
    if channels.is_empty() {
        return Err(refuse(
            UqlPrintCode::DegenerateShape,
            "RETURN with no channels",
        ));
    }
    let names: Vec<String> = channels.iter().map(|c| uql_ident(c)).collect();
    Ok(format!("RETURN {}", names.join(", ")))
}

/// `-[rel WHERE …]->` / `<-[…]-` / `-[…]-`.
fn edge_pattern(rel: Option<&str>, dir: EdgeDir, edge_preds: &[Pred]) -> Printed {
    let rel = rel.map_or_else(|| "*".to_string(), |r| format!(":{}", uql_ident(r)));
    let cond = if edge_preds.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", conjunction(edge_preds)?)
    };
    let (open, close) = match dir {
        EdgeDir::Out => ("-[", "]->"),
        EdgeDir::In => ("<-[", "]-"),
        EdgeDir::Both => ("-[", "]-"),
    };
    Ok(format!("{open}{rel}{cond}{close}"))
}

fn expand(rel: Option<&str>, dir: EdgeDir, hops: (usize, usize), edge_preds: &[Pred]) -> Printed {
    let edge = edge_pattern(rel, dir, edge_preds)?;
    Ok(format!("TRAVERSE {edge}{{{},{}}}", hops.0, hops.1))
}

/// `PROPAGATE NOISY_OR | CASCADE SAMPLES n SEED s <edge> HOPS h DEFAULT p` (EH-526).
fn propagate(
    model: PropagateModel,
    edge: &str,
    hops: usize,
    default: f64,
    risk_history: Option<&RiskHistorySpec>,
) -> Printed {
    let model = match model {
        PropagateModel::NoisyOr => "NOISY_OR".to_string(),
        PropagateModel::Cascade { samples, seed } => {
            format!("CASCADE SAMPLES {samples} SEED {seed}")
        }
    };
    let mut text = format!(
        "PROPAGATE {model} {edge} HOPS {hops} DEFAULT {}",
        uql_num(default)?
    );
    if let Some(history) = risk_history {
        let layers = history
            .layers
            .iter()
            .map(|layer| {
                Ok(format!(
                    "{} {}",
                    uql_quote(&layer.layer),
                    uql_num(layer.weight)?
                ))
            })
            .collect::<Result<Vec<_>, UqlPrintError>>()?
            .join(", ");
        text.push_str(&format!(
            " RISK HISTORY {} WINDOW {} TO {} LAYERS ({layers})",
            uql_quote(&history.dataset),
            history.from_ms,
            history.to_ms
        ));
    }
    Ok(text)
}

fn as_of(ts: f64, axis: TimeAxis) -> Printed {
    let ts = uql_num(ts)?;
    Ok(match axis {
        TimeAxis::Valid => format!("AS OF @{ts}"),
        TimeAxis::Transaction => format!("AS OF TX @{ts}"),
    })
}

fn window_agg(secs: f64, agg: &str) -> Printed {
    if !UQL_WINDOW_AGGREGATES.contains(&agg) {
        return Err(refuse(UqlPrintCode::UnknownAggregate, agg));
    }
    Ok(format!(
        "WINDOW {} s {}",
        uql_num(secs)?,
        agg.to_ascii_uppercase()
    ))
}

#[cfg(feature = "text")]
fn fuse(branches: &[Vec<Op>], k: f32) -> Printed {
    if branches.is_empty() {
        return Err(refuse(UqlPrintCode::DegenerateShape, "FUSE with no branch"));
    }
    let mut out = String::from("FUSE");
    if k != 0.0 {
        out.push_str(&format!(" K {}", uql_num32(k)?));
    }
    for branch in branches {
        let stages = branch.iter().map(uql_op).collect::<Result<Vec<_>, _>>()?;
        out.push_str(&format!(" [{}]", stages.join(" |> ")));
    }
    Ok(out)
}
