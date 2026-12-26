//! The always-available clauses: `MATCH`, `WHERE`, `TRAVERSE`, `RANK`, `RERANK`,
//! `AS OF`/`VALID AS OF`, `WINDOW`, `LIMIT`, `RETURN`, `FOREIGN`, `DECISIONS` and `USAGE`.

use medulla_exec_incremental::dag::JoinKind;
use medulla_query_types::wire::{CompanyCategory, Op, TimeAxis, UsageView};

use super::Parser;
use crate::diag::UqlError;
use crate::lexer::Tok;
use medulla_method_contract::contract::UqlCode;

/// `WINDOW` units → seconds, as (spellings, numerator, denominator): `secs = n * num / den`
/// (a sub-second unit DIVIDES, so `5 ms` is the correctly-rounded `0.005`).
const UNITS: &[(&[&str], f64, f64)] = &[
    (&["ns", "nanos"], 1.0, 1e9),
    (&["us", "micros"], 1.0, 1e6),
    (&["ms", "millis"], 1.0, 1e3),
    (&["s", "sec", "secs"], 1.0, 1.0),
    (&["m", "min", "mins"], 60.0, 1.0),
    (&["h", "hr", "hrs"], 3_600.0, 1.0),
    (&["d", "day", "days"], 86_400.0, 1.0),
];

/// `WINDOW` aggregate spellings → the executor's canonical names.
const AGGREGATES: &[(&[&str], &str)] = &[
    (&["mean", "avg", "average"], "mean"),
    (&["sum"], "sum"),
    (&["min", "minimum"], "min"),
    (&["max", "maximum"], "max"),
    (&["count"], "count"),
    (&["first"], "first"),
    (&["last"], "last"),
];

impl<'a> Parser<'a> {
    /// `MATCH ( [ : name ] ) [ WHERE pred ]` — `MATCH` consumed.
    pub(super) fn match_source(&mut self) -> Result<Vec<Op>, UqlError> {
        self.expect(&Tok::LParen, "`(` after MATCH")?;
        let head = if self.peek(&Tok::RParen) {
            Op::ScanAll {}
        } else {
            let _ = self.eat(&Tok::Colon);
            Op::Scan {
                label: self.name("a node label")?,
            }
        };
        self.expect(&Tok::RParen, "`)` to close the MATCH pattern")?;
        let mut ops = vec![head];
        if self.eat_kw("WHERE") {
            ops.push(Op::Filter {
                preds: self.pred_list()?,
            });
        }
        Ok(ops)
    }

    /// `DECISIONS [ WHERE pred ]` (EH-066) — the caller's visible decision log.
    pub(super) fn decisions(&mut self) -> Result<Op, UqlError> {
        let preds = if self.eat_kw("WHERE") {
            self.pred_list()?
        } else {
            Vec::new()
        };
        Ok(Op::DecisionScan { preds })
    }

    /// `EDGES [ ":" name ] [ "WHERE" pred ]` (MEDULLA-FEDERATED-QUERY-R735) — one row per
    /// visible edge.
    pub(super) fn edges(&mut self) -> Result<Op, UqlError> {
        let rel = if self.eat(&Tok::Colon) {
            Some(self.name("an edge relationship")?)
        } else {
            None
        };
        let preds = if self.eat_kw("WHERE") {
            self.pred_list()?
        } else {
            Vec::new()
        };
        Ok(Op::ScanEdges { rel, preds })
    }

    /// `USAGE ( QUERIES | ASSETS )` (MEDULLA-TYPED-PACKS-R108.8) — the caller's usage over the
    /// trailing window, ranked by use.
    pub(super) fn usage(&mut self) -> Result<Op, UqlError> {
        let view = if self.eat_kw("QUERIES") {
            UsageView::Queries
        } else if self.eat_kw("ASSETS") {
            UsageView::Assets
        } else {
            return Err(self.err_here("expected `QUERIES` or `ASSETS` after USAGE"));
        };
        Ok(Op::UsageScan { view })
    }

    /// `COMPANY CONTEXT [ CATEGORY name ]` (MEDULLA-FEDERATED-QUERY-R078.7) — the governed
    /// company-context view. A category outside the closed five refuses at parse time with
    /// `UQL_E_COMPANY_CATEGORY`.
    pub(super) fn company_context(&mut self) -> Result<Op, UqlError> {
        if !self.eat_kw("CONTEXT") {
            return Err(self.err_here("expected `CONTEXT` after COMPANY"));
        }
        if !self.eat_kw("CATEGORY") {
            return Ok(Op::CompanyContextScan { category: None });
        }
        let span = self.cur_span();
        let word = self.name("a company category")?;
        let Some(category) = CompanyCategory::from_name(&word) else {
            return Err(UqlError::new(
                medulla_method_contract::contract::UqlCode::CompanyCategory,
                format!("`{word}` is not a company category"),
                span,
            )
            .expecting(
                CompanyCategory::ALL
                    .iter()
                    .map(|category| format!("`{}`", category.name()))
                    .collect(),
            ));
        };
        Ok(Op::CompanyContextScan {
            category: Some(category),
        })
    }

    pub(super) fn where_stage(&mut self) -> Result<Op, UqlError> {
        Ok(Op::Filter {
            preds: self.pred_list()?,
        })
    }

    /// `ts = @ signed_num | param`.
    pub(super) fn timestamp(&mut self) -> Result<f64, UqlError> {
        if self.eat(&Tok::At) {
            return self.number("a timestamp (unix seconds)");
        }
        if matches!(self.peek_kind(), Some(Tok::Param(_))) {
            return self.number("a timestamp (unix seconds)");
        }
        Err(self.err_here("expected `@<unix seconds>` or a `$param` timestamp"))
    }

    /// `AS OF [TX | VALID] ts`.
    pub(super) fn as_of(&mut self) -> Result<Op, UqlError> {
        self.expect_kw("OF")?;
        let axis = if self.eat_kw("TX") || self.eat_kw("TRANSACTION") {
            TimeAxis::Transaction
        } else {
            let _ = self.eat_kw("VALID");
            TimeAxis::Valid
        };
        Ok(Op::AsOf {
            ts: self.timestamp()?,
            axis,
        })
    }

    /// `VALID AS OF ts` — an alias of `AS OF VALID ts` (always available).
    pub(super) fn valid_as_of(&mut self) -> Result<Op, UqlError> {
        self.expect_kw("AS")?;
        self.expect_kw("OF")?;
        // MEDULLA-FEDERATED-QUERY-R720.9: `VALID AS OF <n> <unit>` bounds the claims by a
        // duration before now; it lowers to the same `AsOf` op at that instant.
        if matches!(self.peek_kind(), Some(Tok::Num(_))) {
            let n = self.number("a valid-time window")?;
            let Some(i) = self.lookup_word(UNITS.iter().map(|(names, _, _)| *names)) else {
                return Err(self.err_here("expected a duration unit (`s`, `m`, `h`, `d`, …)"));
            };
            let secs = n * UNITS[i].1 / UNITS[i].2;
            let Some(now) = self.now_secs else {
                return Err(self.err_at(
                    self.prev_start(),
                    "a valid-time window needs the query time; parse with `parse_statement_at`",
                ));
            };
            if !secs.is_finite() || secs < 0.0 {
                return Err(
                    self.err_at(self.prev_start(), "the valid-time window is not a duration")
                );
            }
            return Ok(Op::AsOf {
                ts: now - secs,
                axis: TimeAxis::Valid,
            });
        }
        Ok(Op::AsOf {
            ts: self.timestamp()?,
            axis: TimeAxis::Valid,
        })
    }

    /// `WINDOW num [unit] [agg]`.
    pub(super) fn window(&mut self) -> Result<Op, UqlError> {
        let n = self.number("a WINDOW duration")?;
        let secs = match self.lookup_word(UNITS.iter().map(|(names, _, _)| *names)) {
            Some(i) => n * UNITS[i].1 / UNITS[i].2,
            None => n,
        };
        if !secs.is_finite() {
            return Err(self.err_at(self.prev_start(), "the WINDOW duration overflows"));
        }
        match self.lookup_word(AGGREGATES.iter().map(|(names, _)| *names)) {
            Some(i) => Ok(Op::WindowAgg {
                secs,
                agg: AGGREGATES[i].1.to_string(),
            }),
            None => Ok(Op::Window { secs }),
        }
    }

    /// Consume the next word when it is one of a table row's spellings; its row index.
    fn lookup_word<'t>(&mut self, rows: impl Iterator<Item = &'t [&'t str]>) -> Option<usize> {
        let Some(Tok::Ident(word)) = self.peek_kind() else {
            return None;
        };
        let word = word.to_ascii_lowercase();
        let hit = rows
            .enumerate()
            .find(|(_, names)| names.contains(&word.as_str()))?;
        self.bump();
        Some(hit.0)
    }

    /// `LIMIT (int | param)`.
    pub(super) fn limit(&mut self) -> Result<Op, UqlError> {
        Ok(Op::Limit {
            k: self.parse_number::<usize>("a LIMIT count")?,
        })
    }

    /// `DECAY HALF_LIFE num` (MEDULLA-FEDERATED-QUERY-R720.2): the half-life in seconds, > 0.
    pub(super) fn decay(&mut self) -> Result<Op, UqlError> {
        self.expect_kw("HALF_LIFE")?;
        let half_life_secs = self.number("a DECAY half-life in seconds")?;
        if !(half_life_secs.is_finite() && half_life_secs > 0.0) {
            return Err(self.err_at(self.prev_start(), "the DECAY half-life must be > 0"));
        }
        Ok(Op::Decay { half_life_secs })
    }

    /// `SCORE AT LEAST num` (MEDULLA-CQ-XSRC-R009.1): keep the rows scoring at least `num`.
    pub(super) fn score_at_least(&mut self) -> Result<Op, UqlError> {
        self.expect_kw("AT")?;
        self.expect_kw("LEAST")?;
        let min = self.number("a SCORE AT LEAST threshold")?;
        if !min.is_finite() {
            return Err(self.err_at(
                self.prev_start(),
                "the SCORE AT LEAST threshold must be finite",
            ));
        }
        Ok(Op::ScoreAtLeast { min })
    }

    /// `CLUSTER BY EMBEDDING K int` (MEDULLA-FEDERATED-QUERY-R720.3): `k` ≥ 1 clusters.
    pub(super) fn cluster_by_embedding(&mut self) -> Result<Op, UqlError> {
        self.expect_kw("BY")?;
        self.expect_kw("EMBEDDING")?;
        self.expect_kw("K")?;
        let k = self.parse_number::<usize>("a CLUSTER count")?;
        if k == 0 {
            return Err(self.err_at(self.prev_start(), "CLUSTER BY EMBEDDING needs K >= 1"));
        }
        Ok(Op::ClusterByEmbedding { k })
    }

    /// `ORDER BY name [DESC] {, name [DESC]}` (MEDULLA-FEDERATED-QUERY-R734).
    pub(super) fn order_by(&mut self) -> Result<Op, UqlError> {
        use medulla_query_types::wire::OrderKey;
        self.expect_kw("BY")?;
        let mut keys = Vec::new();
        loop {
            let field = self.name("an ORDER key")?;
            let descending = self.eat_kw("DESC");
            keys.push(OrderKey { field, descending });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        Ok(Op::Order { keys })
    }

    /// `REQUIRE NONEMPTY 'CODE'` (MEDULLA-FEDERATED-QUERY-R720.7). A code outside
    /// `^[A-Z][A-Z0-9_]{2,63}$` refuses at parse time with `UQL_E_REQUIRE_CODE_INVALID`.
    pub(super) fn require_nonempty(&mut self) -> Result<Op, UqlError> {
        self.expect_kw("NONEMPTY")?;
        let span = self.cur_span();
        let code = self.string("a refusal code")?;
        let mut chars = code.chars();
        let valid = (3..=64).contains(&code.len())
            && chars.next().is_some_and(|c| c.is_ascii_uppercase())
            && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !valid {
            return Err(UqlError::new(
                medulla_method_contract::contract::UqlCode::RequireCodeInvalid,
                format!("`{code}` is not a refusal code"),
                span,
            )
            .expecting(vec!["`^[A-Z][A-Z0-9_]{2,63}$`".to_string()]));
        }
        Ok(Op::RequireNonEmpty { code })
    }

    /// `SKIP ( int | $param )` (MEDULLA-FEDERATED-QUERY-R734).
    pub(super) fn skip_rows(&mut self) -> Result<Op, UqlError> {
        Ok(Op::Skip {
            n: self.parse_number::<u64>("a SKIP count")?,
        })
    }

    /// `GROUP BY name {, name} AGGREGATE agg {, agg}` with
    /// `agg = ( COUNT [ "(" name ")" ] | ( SUM | MIN | MAX | AVG ) "(" name ")" ) [ AS name ]`
    /// (MEDULLA-FEDERATED-QUERY-R733).
    pub(super) fn group(&mut self) -> Result<Op, UqlError> {
        use medulla_query_types::wire::{GroupAgg, GroupAggFunc};
        self.expect_kw("BY")?;
        let mut keys = vec![self.name("a GROUP key")?];
        while self.eat(&Tok::Comma) {
            keys.push(self.name("a GROUP key")?);
        }
        self.expect_kw("AGGREGATE")?;
        let mut aggs = Vec::new();
        loop {
            let at = self.cur_span().0;
            let word = self.name("an aggregate (COUNT, SUM, MIN, MAX or AVG)")?;
            let func = match word.to_ascii_uppercase().as_str() {
                "COUNT" => GroupAggFunc::Count,
                "SUM" => GroupAggFunc::Sum,
                "MIN" => GroupAggFunc::Min,
                "MAX" => GroupAggFunc::Max,
                "AVG" => GroupAggFunc::Avg,
                _ => {
                    return Err(
                        self.err_at(at, "expected COUNT, SUM, MIN, MAX or AVG after AGGREGATE")
                    )
                }
            };
            let field = if self.eat(&Tok::LParen) {
                let field = self.name("an aggregated field")?;
                self.expect(&Tok::RParen, "`)` after the aggregated field")?;
                Some(field)
            } else if func == GroupAggFunc::Count {
                None
            } else {
                return Err(self.err_at(at, "SUM, MIN, MAX and AVG need a `(field)`"));
            };
            let alias = if self.eat_kw("AS") {
                Some(self.name("an aggregate alias")?)
            } else {
                None
            };
            let agg = GroupAgg { func, field, alias };
            // A later `RETURN` may name the aggregate's output column.
            self.derived.insert(agg.column());
            aggs.push(agg);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        Ok(Op::Group { keys, aggs })
    }

    /// `RETURN item {, item}` — each item a score channel this build produces, a series value
    /// channel `v0..vk` (EH-521), a `DERIVE … AS name` alias declared earlier, or after a `JOIN`
    /// a `binding.column AS name` cell alias (MEDULLA-FEDERATED-QUERY-R758.3).
    pub(super) fn return_stage(&mut self) -> Result<Op, UqlError> {
        let mut channels = Vec::new();
        loop {
            if self.names_a_cell() {
                self.alias_item()?;
            } else {
                channels.push(self.channel()?);
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        Ok(Op::Project { channels })
    }

    /// Does a `binding.column` item start here (a name, then `.`)?
    fn names_a_cell(&self) -> bool {
        matches!(self.toks.get(self.pos + 1).map(|t| &t.kind), Some(Tok::Dot))
    }

    /// `binding "." column "AS" name`: copy the cell the join input `binding` read from its
    /// source under `column` to the column `name`.
    fn alias_item(&mut self) -> Result<(), UqlError> {
        let span = self.cur_span();
        let binding = self.name("a join binding")?;
        self.expect(&Tok::Dot, "`.` after the binding name")?;
        let column = self.name("a column name")?;
        if !self.eat_kw("AS") {
            return Err(self
                .err_here("expected `AS` and the column name the value is copied to")
                .expecting(vec!["`AS`".to_string()]));
        }
        let name = self.name("a column alias")?;
        let Some((kind, sides)) = self.chain_join().cloned() else {
            return Err(UqlError::new(
                UqlCode::UnknownBinding,
                format!("`{binding}.{column}` needs the pipeline to start with a JOIN"),
                span,
            ));
        };
        let Some(position) = sides.iter().position(|side| *side == binding) else {
            return Err(UqlError::new(
                UqlCode::UnknownBinding,
                format!("`{binding}` is not an input of the JOIN this pipeline starts with"),
                span,
            ));
        };
        // After a LEFT JOIN, `x.present` is the presence column of the input `x`; after an
        // ANTI JOIN, `x.missing` is its absence column. Every other column is a cell the
        // source of `x` supplied.
        let derived = match (kind, column.as_str()) {
            (JoinKind::Left, "present") => Some(format!("present_{binding}")),
            (JoinKind::Anti, "missing") => Some(format!("missing_{binding}")),
            _ => None,
        };
        let source_cell = match derived {
            Some(_) if position == 0 => {
                return Err(UqlError::new(
                    UqlCode::UnknownBinding,
                    format!(
                        "`{binding}` is the first input of the JOIN; it has no `{column}` column"
                    ),
                    span,
                ));
            }
            Some(cell) => cell,
            None => {
                let Some(source) = self.alias_source(&binding) else {
                    return Err(UqlError::new(
                        UqlCode::UnknownBinding,
                        format!(
                            "`{binding}` does not scan one registered source \
                             (`FOREIGN SCAN '<name>'`), so `{binding}.{column}` names no cell"
                        ),
                        span,
                    ));
                };
                format!("{source}.{column}")
            }
        };
        self.push_alias(super::program::CellAlias {
            source_cell,
            binding,
            column,
            name,
        });
        Ok(())
    }

    fn channel(&mut self) -> Result<String, UqlError> {
        let span = self.cur_span();
        let name = self.name("a score channel")?;
        let known = medulla_query_types::wire::OpKind::score_channels();
        if known.contains(&name.as_str()) || self.is_value_channel(&name) {
            return Ok(name);
        }
        // A MATCH-headed pipeline scans nodes: a bare name is a node-property column
        // of the answer rows (MEDULLA-TYPED-PACKS-R802.8), read the way ORDER BY
        // reads a field.
        if self.scan_head {
            return Ok(name);
        }
        Err(UqlError::new(
            UqlCode::UnknownChannel,
            format!("`{name}` is not a score channel in this build"),
            span,
        )
        .expecting(known.iter().map(|c| format!("`{c}`")).collect()))
    }

    /// `FOREIGN id` | `FOREIGN SCAN …` | `FOREIGN HTTP …` (federation).
    pub(super) fn foreign(&mut self) -> Result<Op, UqlError> {
        if self.peek_kw("SCAN") || self.peek_kw("HTTP") {
            return self.foreign_scan();
        }
        if self.peek_kw("ENGINE") || self.peek_kw("SQL") {
            return Err(self
                .error(
                    UqlCode::CredentialBearingSpec,
                    "an inline remote-engine / SQL foreign source carries credentials and \
                     cannot be written in query text",
                )
                .with_help(
                    "register it with RegisterForeignSource, then `FOREIGN SCAN '<name>'`",
                ));
        }
        Ok(Op::Foreign {
            name: self.id("a FOREIGN source name")?,
        })
    }
}
