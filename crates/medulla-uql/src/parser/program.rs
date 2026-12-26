//! Statements (UQL-11): the `UQL <n>;` version pragma, `EXPLAIN`/`PROFILE`, named
//! sub-plans (`LET name = pipeline;`) and the `FROM name` / `JOIN a, b` heads that turn
//! a program into a DAG of the same ops a [`medulla_exec_incremental::dag::PlanDag`] carries; and the
//! statement's row annotations, `WITH PROOF` (EH-448) and `WITH KNOWLEDGE` (EH-450).
//!
//! Bindings must be defined before use (so a program can never be cyclic) and every
//! binding must be used. A program whose main pipeline and bindings use only plain heads
//! (bindings consumed by `FUSE (a, b)` inlining) stays a linear [`Plan`].
//!
//! DAG node order is the DEPTH-FIRST order in which the main pipeline first references
//! each binding — deterministic, and exactly what `print::dag_to_uql` reproduces.

use std::collections::{BTreeMap, BTreeSet};

use medulla_exec_incremental::dag::JoinKind;
use medulla_query_types::wire::{Op, Plan};

use super::Parser;
use crate::diag::{UqlError, UqlWarnCode, UqlWarning};
use crate::grammar::{role_of, Role};
use crate::lexer::Tok;
use medulla_method_contract::contract::UqlCode;

/// The only UQL language version this parser speaks.
pub const UQL_VERSION: u32 = 1;

/// What the caller asked to do with the query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Execute and return rows.
    Run,
    /// Plan and cost, do not execute.
    Explain,
    /// Execute, recording per-op cardinality and time.
    Profile,
}

/// One node of a program DAG: the op and the node ids it consumes (empty ⇒ source; two
/// or more ⇒ the multi-input intersect-join of `dag_exec`).
#[derive(Clone, Debug, PartialEq)]
pub struct DagNode {
    pub op: Op,
    pub inputs: Vec<usize>,
    /// How two or more inputs combine (`JOIN`, `LEFT JOIN`, `ANTI JOIN`); `Inner` otherwise.
    pub join: JoinKind,
    /// The binding names of the join's inputs, in `inputs` order; empty without a join.
    pub labels: Vec<String>,
    /// The `RETURN` aliases of this node's stage.
    pub aliases: Vec<CellAlias>,
}

/// One `binding.column AS name` item of a `RETURN` after a join (MEDULLA-FEDERATED-QUERY-R758.3).
#[derive(Clone, Debug, PartialEq)]
pub struct CellAlias {
    /// The join input the item names, as written.
    pub binding: String,
    /// The column of that input, as written.
    pub column: String,
    /// The source-qualified cell the item resolves to, `<source>.<column>`.
    pub source_cell: String,
    /// The column the value is copied to.
    pub name: String,
}

/// A parsed program body.
#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    /// A linear pipeline (every program without `FROM`/`JOIN`).
    Pipeline(Plan),
    /// A DAG; the sink is the last node.
    Dag(Vec<DagNode>),
}

/// Statement-level row annotations: `WITH PROOF`, `WITH KNOWLEDGE [(col, …)]`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Annotations {
    /// `WITH PROOF` (EH-448): each row carries why it is in the result.
    pub proof: bool,
    /// `WITH KNOWLEDGE [(col, …)]` (EH-450): each row carries its knowledge record,
    /// projecting the named columns; `None` when not requested.
    pub knowledge: Option<Vec<String>>,
}

impl Annotations {
    /// Whether the statement asked for any annotation.
    pub fn any(&self) -> bool {
        self.proof || self.knowledge.is_some()
    }
}

/// A parsed statement.
#[derive(Clone, Debug, PartialEq)]
pub struct Statement {
    pub version: u32,
    pub mode: Mode,
    /// Caller-requested remote work cap; execution narrows the server's cap with it.
    #[cfg(feature = "federation")]
    pub federation_budget: Option<medulla_exec_incremental::budget::FederationBudget>,
    pub body: Body,
    pub annotations: Annotations,
    pub warnings: Vec<UqlWarning>,
}

/// How a pipeline starts.
#[derive(Clone, Debug, PartialEq)]
pub enum Head {
    /// With its first stage.
    Plain,
    /// `FROM name` — continue from a binding's output.
    From(String),
    /// `[LEFT | ANTI] JOIN a, b, …` — combine several bindings' outputs into the first stage.
    Join(JoinKind, Vec<String>),
}

/// A parsed pipeline before materialization.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    pub head: Head,
    pub ops: Vec<Op>,
    /// The `RETURN` aliases of each op, by op index.
    pub aliases: BTreeMap<usize, Vec<CellAlias>>,
}

/// The statement annotation subgrammar shares the cursor and diagnostics with
/// the program parser, while keeping annotation parsing in one focused owner.
struct AnnotationParser<'p, 'a> {
    parser: &'p mut Parser<'a>,
}

impl AnnotationParser<'_, '_> {
    /// `annotations = WITH annotation { , annotation }`; none without `WITH`.
    fn parse(&mut self) -> Result<Annotations, UqlError> {
        let mut out = Annotations::default();
        if !self.parser.eat_kw("WITH") {
            return Ok(out);
        }
        self.annotation(&mut out)?;
        while self.parser.eat(&Tok::Comma) {
            self.annotation(&mut out)?;
        }
        Ok(out)
    }

    /// `annotation = PROOF | KNOWLEDGE [ ( name { , name } ) ]`; each at most once.
    fn annotation(&mut self, out: &mut Annotations) -> Result<(), UqlError> {
        let span = self.parser.cur_span();
        let repeated = if self.parser.eat_kw("PROOF") {
            std::mem::replace(&mut out.proof, true)
        } else if self.parser.eat_kw("KNOWLEDGE") {
            let columns = self.knowledge_columns()?;
            out.knowledge.replace(columns).is_some()
        } else {
            return Err(self
                .parser
                .err_here("expected `PROOF` or `KNOWLEDGE` after `WITH`")
                .expecting(vec!["`PROOF`".into(), "`KNOWLEDGE`".into()]));
        };
        if repeated {
            return Err(UqlError::new(
                UqlCode::UnexpectedToken,
                "this annotation is already given",
                span,
            ));
        }
        Ok(())
    }

    /// The optional `( name { , name } )` column list of `WITH KNOWLEDGE`.
    fn knowledge_columns(&mut self) -> Result<Vec<String>, UqlError> {
        if !self.parser.eat(&Tok::LParen) {
            return Ok(Vec::new());
        }
        let mut columns = vec![self.parser.name("a column name")?];
        while self.parser.eat(&Tok::Comma) {
            columns.push(self.parser.name("a column name")?);
        }
        self.parser
            .expect(&Tok::RParen, "`)` to close the KNOWLEDGE columns")?;
        Ok(columns)
    }
}

impl<'a> Parser<'a> {
    /// `statement = [ UQL int ; ] [ EXPLAIN | PROFILE ] [ FEDERATION BUDGET (...) ] { binding } pipeline [ annotations ]`.
    pub fn statement(&mut self) -> Result<Statement, UqlError> {
        let version = self.version_pragma()?;
        let mode = self.mode();
        #[cfg(feature = "federation")]
        let federation_budget = self.federation_budget()?;
        #[cfg(not(feature = "federation"))]
        self.reject_unbuilt_federation_budget()?;
        while self.eat_kw("LET") {
            self.binding()?;
        }
        let main = self.chain()?;
        let annotations = AnnotationParser { parser: self }.parse()?;
        if !self.at_end() {
            return Err(self
                .error(
                    UqlCode::TrailingTokens,
                    "unexpected trailing tokens after the query",
                )
                .with_help("separate pipeline stages with `|>`"));
        }
        let body = self.materialize(main)?;
        self.check_params_used()?;
        Ok(Statement {
            version,
            mode,
            #[cfg(feature = "federation")]
            federation_budget,
            body,
            annotations,
            warnings: self.take_warnings(),
        })
    }

    #[cfg(not(feature = "federation"))]
    fn reject_unbuilt_federation_budget(&self) -> Result<(), UqlError> {
        if self.peek_kw("FEDERATION") {
            return Err(self.not_built("federation"));
        }
        Ok(())
    }

    /// A bounded per-request hint, accepting each dimension at most once. Missing
    /// dimensions use MAX so they cannot accidentally tighten unrelated limits.
    #[cfg(feature = "federation")]
    fn federation_budget(
        &mut self,
    ) -> Result<Option<medulla_exec_incremental::budget::FederationBudget>, UqlError> {
        if !self.eat_kw("FEDERATION") {
            return Ok(None);
        }
        self.expect_kw("BUDGET")?;
        self.expect(&Tok::LParen, "`(` after FEDERATION BUDGET")?;
        let mut budget = medulla_exec_incremental::budget::FederationBudget {
            max_requests: u32::MAX,
            max_rows: usize::MAX,
            max_bind_keys: usize::MAX,
            max_wall_ms: u64::MAX,
            max_scan_bytes: u64::MAX,
        };
        let mut seen = BTreeSet::new();
        loop {
            let span = self.cur_span();
            let key = self
                .name("a federation budget dimension")?
                .to_ascii_uppercase();
            if !seen.insert(key.clone()) {
                return Err(UqlError::new(
                    UqlCode::UnexpectedToken,
                    format!("federation budget dimension `{key}` is repeated"),
                    span,
                ));
            }
            self.expect(&Tok::Eq, "`=` after federation budget dimension")?;
            match key.as_str() {
                "REQUESTS" => budget.max_requests = self.parse_number("request limit")?,
                "ROWS" => budget.max_rows = self.parse_number("row limit")?,
                "BIND_KEYS" => budget.max_bind_keys = self.parse_number("bind-key limit")?,
                "WALL_MS" => budget.max_wall_ms = self.parse_number("wall-time limit")?,
                "SCAN_BYTES" => budget.max_scan_bytes = self.parse_number("scan-byte limit")?,
                _ => {
                    return Err(UqlError::new(
                        UqlCode::UnexpectedToken,
                        format!("unknown federation budget dimension `{key}`"),
                        span,
                    ))
                }
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&Tok::RParen, "`)` after federation budget")?;
        Ok(Some(budget))
    }

    fn version_pragma(&mut self) -> Result<u32, UqlError> {
        if !self.eat_kw("UQL") {
            return Ok(UQL_VERSION);
        }
        let span = self.cur_span();
        let version = self.parse_number::<u32>("a UQL version")?;
        self.expect(&Tok::Semi, "`;` after the version pragma")?;
        if version != UQL_VERSION {
            return Err(UqlError::new(
                UqlCode::UnsupportedVersion,
                format!(
                    "UQL version {version} is not supported (this engine speaks UQL {UQL_VERSION})"
                ),
                span,
            ));
        }
        Ok(version)
    }

    /// `EXPLAIN` / `PROFILE` prefix. `EXPLAIN BELIEF` is the epistemic stage, not a mode.
    fn mode(&mut self) -> Mode {
        if self.peek_kw("PROFILE") {
            self.bump();
            return Mode::Profile;
        }
        if self.peek_kw("EXPLAIN") && !self.peek_kw_at(1, "BELIEF") {
            self.bump();
            return Mode::Explain;
        }
        Mode::Run
    }

    /// `LET name = pipeline ;` (`LET` consumed).
    fn binding(&mut self) -> Result<(), UqlError> {
        let span = self.cur_span();
        let name = self.name("a binding name")?;
        if self.bindings.contains_key(&name) {
            return Err(UqlError::new(
                UqlCode::DuplicateBinding,
                format!("`{name}` is already bound"),
                span,
            ));
        }
        self.expect(&Tok::Eq, "`=` after the binding name")?;
        let chain = self.chain()?;
        self.expect(&Tok::Semi, "`;` to end the LET binding")?;
        self.bindings.insert(name, chain);
        Ok(())
    }

    /// `head { |> stage }`.
    fn chain(&mut self) -> Result<Chain, UqlError> {
        let mut ops = Vec::new();
        let mut aliases = BTreeMap::new();
        let head = if self.eat_kw("FROM") {
            let name = self.bound_name()?;
            self.referenced.insert(name.clone());
            Head::From(name)
        } else if let Some(kind) = self.join_kind()? {
            let names = self.join_sides()?;
            self.referenced.extend(names.iter().cloned());
            self.chain_join = Some((kind, names.clone()));
            Head::Join(kind, names)
        } else {
            self.head_stage(&mut ops)?;
            Head::Plain
        };
        let needs_stage = matches!(head, Head::Join(..));
        if needs_stage {
            self.expect(&Tok::Pipe, "`|>` and the stage the JOIN feeds")?;
            self.stage_with_aliases(&mut ops, &mut aliases)?;
        }
        while self.eat(&Tok::Pipe) {
            self.stage_with_aliases(&mut ops, &mut aliases)?;
        }
        self.chain_join = None;
        Ok(Chain { head, ops, aliases })
    }

    /// One stage, and the `RETURN` aliases it parsed filed under its op index.
    fn stage_with_aliases(
        &mut self,
        ops: &mut Vec<Op>,
        aliases: &mut BTreeMap<usize, Vec<CellAlias>>,
    ) -> Result<(), UqlError> {
        self.stage(ops)?;
        if !self.pending_aliases.is_empty() {
            aliases.insert(
                ops.len().saturating_sub(1),
                std::mem::take(&mut self.pending_aliases),
            );
        }
        Ok(())
    }

    /// The `JOIN` keyword with its optional `LEFT` / `ANTI` kind; `None` when no join starts here.
    fn join_kind(&mut self) -> Result<Option<JoinKind>, UqlError> {
        if self.eat_kw("JOIN") {
            return Ok(Some(JoinKind::Inner));
        }
        let kind = if self.eat_kw("LEFT") {
            JoinKind::Left
        } else if self.eat_kw("ANTI") {
            JoinKind::Anti
        } else {
            return Ok(None);
        };
        self.expect_kw("JOIN")?;
        Ok(Some(kind))
    }

    fn join_sides(&mut self) -> Result<Vec<String>, UqlError> {
        let mut names = vec![self.bound_name()?];
        self.expect(&Tok::Comma, "`,` — a JOIN takes at least two bindings")?;
        names.push(self.bound_name()?);
        while self.eat(&Tok::Comma) {
            names.push(self.bound_name()?);
        }
        Ok(names)
    }

    /// The registered source a `RETURN` alias names: the binding's first op is one
    /// `FOREIGN SCAN '<source>'`.
    pub(super) fn alias_source(&self, binding: &str) -> Option<String> {
        #[cfg(feature = "federation")]
        {
            match self.bindings.get(binding)?.ops.first()? {
                Op::ForeignScan { source, .. } => match source.as_ref() {
                    medulla_query_types::wire::ForeignSourceSpec::Named { name } => {
                        Some(name.clone())
                    }
                    _ => None,
                },
                _ => None,
            }
        }
        #[cfg(not(feature = "federation"))]
        {
            let _ = binding;
            None
        }
    }

    /// The kind and the sides of the join head of the chain being parsed.
    pub(super) fn chain_join(&self) -> Option<&(JoinKind, Vec<String>)> {
        self.chain_join.as_ref()
    }

    pub(super) fn push_alias(&mut self, alias: CellAlias) {
        self.pending_aliases.push(alias);
    }

    /// A reference to an already-defined binding.
    fn bound_name(&mut self) -> Result<String, UqlError> {
        let span = self.cur_span();
        let name = self.name("a binding name")?;
        if !self.bindings.contains_key(&name) {
            return Err(UqlError::new(
                UqlCode::UnknownBinding,
                format!("`{name}` is not bound (bindings must be defined with LET before use)"),
                span,
            ));
        }
        Ok(name)
    }

    /// The first stage of a plain pipeline, warning when it is a transform.
    fn head_stage(&mut self, ops: &mut Vec<Op>) -> Result<(), UqlError> {
        let span = self.cur_span();
        let keyword = match self.peek_kind() {
            Some(Tok::Ident(w)) => w.to_ascii_uppercase(),
            _ => String::new(),
        };
        self.stage(ops)?;
        if role_of(&keyword) == Some(Role::Stage) {
            self.warn(UqlWarning {
                code: UqlWarnCode::HeadTransformYieldsEmpty,
                msg: format!(
                    "`{keyword}` transforms its input, and at the head of a pipeline that \
                     input is empty — start with a source such as `MATCH ()`"
                ),
                at: span.0,
                end: span.1,
            });
        }
        Ok(())
    }

    /// `FUSE (name, …)`: the binding's ops, inlined as one branch.
    #[cfg(feature = "text")]
    pub(super) fn inline_binding(&mut self) -> Result<Vec<Op>, UqlError> {
        let span = self.cur_span();
        let name = self.bound_name()?;
        let chain = &self.bindings[&name];
        if chain.head != Head::Plain {
            return Err(UqlError::new(
                UqlCode::UnexpectedToken,
                format!("`{name}` starts with FROM/JOIN; a FUSE branch must be a plain pipeline"),
                span,
            ));
        }
        let ops = chain.ops.clone();
        self.inlined.insert(name);
        Ok(ops)
    }

    fn check_params_used(&self) -> Result<(), UqlError> {
        let unused: Vec<&String> = self
            .params
            .keys()
            .filter(|k| !self.used_params.contains(*k))
            .collect();
        if unused.is_empty() {
            return Ok(());
        }
        Err(UqlError::new(
            UqlCode::UnusedParameter,
            format!("bound parameter(s) never referenced: {unused:?}"),
            (0, 0),
        )
        .with_help("remove them, or reference them as `$name` (a typo?)"))
    }

    fn materialize(&mut self, main: Chain) -> Result<Body, UqlError> {
        let flat = main.head == Head::Plain && self.referenced.is_empty();
        let mut dag = Materializer::default();
        let body = if flat {
            Body::Pipeline(Plan::new(main.ops))
        } else {
            dag.chain(&main, &self.bindings);
            Body::Dag(dag.nodes)
        };
        let used: BTreeSet<&String> = dag.memo.keys().chain(self.inlined.iter()).collect();
        if let Some(unused) = self.bindings.keys().find(|k| !used.contains(k)) {
            return Err(UqlError::new(
                UqlCode::UnusedBinding,
                format!("`{unused}` is bound but never used"),
                (0, 0),
            ));
        }
        Ok(body)
    }
}

/// Lazily materializes bindings into DAG nodes in first-reference order.
#[derive(Default)]
struct Materializer {
    nodes: Vec<DagNode>,
    memo: BTreeMap<String, usize>,
}

impl Materializer {
    /// Append `chain`'s nodes; the id of its last node (its output).
    fn chain(&mut self, chain: &Chain, bindings: &BTreeMap<String, Chain>) -> usize {
        let mut inputs: Vec<usize> = match &chain.head {
            Head::Plain => Vec::new(),
            Head::From(name) => vec![self.binding(name, bindings)],
            Head::Join(_, names) => names.iter().map(|n| self.binding(n, bindings)).collect(),
        };
        let (join, labels) = match &chain.head {
            Head::Join(kind, names) => (*kind, names.clone()),
            _ => (JoinKind::Inner, Vec::new()),
        };
        let mut last = inputs.first().copied().unwrap_or(0);
        for (index, op) in chain.ops.iter().enumerate() {
            self.nodes.push(DagNode {
                op: op.clone(),
                inputs: std::mem::take(&mut inputs),
                join: if index == 0 { join } else { JoinKind::Inner },
                labels: if index == 0 {
                    labels.clone()
                } else {
                    Vec::new()
                },
                aliases: chain.aliases.get(&index).cloned().unwrap_or_default(),
            });
            last = self.nodes.len() - 1;
            inputs = vec![last];
        }
        last
    }

    fn binding(&mut self, name: &str, bindings: &BTreeMap<String, Chain>) -> usize {
        if let Some(&id) = self.memo.get(name) {
            return id;
        }
        let id = self.chain(&bindings[name], bindings);
        self.memo.insert(name.to_string(), id);
        id
    }
}

/// The DAG as the executor's [`medulla_exec_incremental::dag::PlanDag`].
#[cfg(feature = "query")]
pub fn to_plan_dag(nodes: &[DagNode]) -> medulla_exec_incremental::dag::PlanDag {
    medulla_exec_incremental::dag::PlanDag::new(nodes.iter().map(plan_node).collect())
}

/// One DAG node as the executor's [`medulla_exec_incremental::dag::PlanNode`].
#[cfg(feature = "query")]
fn plan_node(node: &DagNode) -> medulla_exec_incremental::dag::PlanNode {
    let mut out =
        medulla_exec_incremental::dag::PlanNode::new(node.op.clone(), node.inputs.clone());
    out.join = node.join;
    out.labels = node.labels.clone();
    out.aliases = node
        .aliases
        .iter()
        .map(|alias| (alias.source_cell.clone(), alias.name.clone()))
        .collect();
    out
}
