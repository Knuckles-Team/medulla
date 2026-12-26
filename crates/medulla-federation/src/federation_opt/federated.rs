//! The federation implementation of the executor's foreign-source seam.

use medulla_query_types::wire::{ForeignSourceSpec, KeptPlanReport};

use medulla_attached_source_types::source_refusals::with_source;
use medulla_exec_incremental::budget::FederationBudget;
use medulla_exec_incremental::exec::foreign::{ForeignExecutor, ForeignFragmentReport};
use medulla_exec_incremental::exec::PlanCtx;
use medulla_exec_incremental::rowset::{RowSet, StageInput};
use medulla_federation_foreign_sources::federation::ForeignSourceRegistry;
use medulla_federation_foreign_sources::federation_opt::session::FederationSession;
use medulla_federation_foreign_sources::federation_opt::trace::{
    redacted_label, EstimateProvenance,
};
use medulla_federation_foreign_sources::inline_source::{self, InlineSourceGrant};
use medulla_query_types::wire::Op;

/// What one query binds to reach foreign sources: the owner's registry and the per-query
/// federation session (budget, LIMIT hints, fragment trace). Either may be absent.
#[derive(Clone, Copy, Default)]
pub struct FederatedExec<'a> {
    /// The owner's foreign-source registry, if any is registered.
    pub registry: Option<&'a ForeignSourceRegistry>,
    /// The per-query federation session, if one is bound.
    pub session: Option<&'a FederationSession>,
    /// The destinations an inline source may dial beyond public HTTPS, when the builder
    /// declares them; otherwise the registry's list, else none.
    pub allow: Option<&'a medulla_federation_foreign_sources::federation_ssrf::OutboundAllow>,
    /// The administrator on whose behalf a plan may carry a source written out in full, when
    /// the builder names one; otherwise the registry's, else none.
    inline_sources: Option<&'a InlineSourceGrant>,
}

impl<'a> FederatedExec<'a> {
    /// An executor over `registry` and `session`.
    pub fn new(
        registry: Option<&'a ForeignSourceRegistry>,
        session: Option<&'a FederationSession>,
    ) -> Self {
        Self {
            registry,
            session,
            allow: None,
            inline_sources: registry.and_then(ForeignSourceRegistry::inline_sources),
        }
    }

    /// This executor, run on behalf of the administrator `grant` names.
    pub fn with_inline_sources(mut self, grant: &'a InlineSourceGrant) -> Self {
        self.inline_sources = Some(grant);
        self
    }

    /// Whether this executor may read `source`: a registered name always, a source written out
    /// in full only for an administrator (MEDULLA-UNIFIED-DATA-PLANE-R942).
    fn admits(&self, source: &ForeignSourceSpec) -> bool {
        source.registered_name().is_some() || self.inline_sources.is_some()
    }

    /// This executor, whose inline sources may dial the destinations `allow` names.
    pub fn with_allow(
        mut self,
        allow: &'a medulla_federation_foreign_sources::federation_ssrf::OutboundAllow,
    ) -> Self {
        self.allow = Some(allow);
        self
    }

    /// The destinations an inline source of this executor may dial beyond public HTTPS.
    pub fn outbound_allow(
        &self,
    ) -> &'a medulla_federation_foreign_sources::federation_ssrf::OutboundAllow {
        if let Some(allow) = self.allow {
            return allow;
        }
        match self.registry {
            Some(registry) => registry.allow(),
            None => medulla_federation_foreign_sources::federation_ssrf::deny_all(),
        }
    }

    /// An executor over a registry only (each foreign op runs under a fresh default budget).
    pub fn with_registry(registry: &'a ForeignSourceRegistry) -> Self {
        Self::new(Some(registry), None)
    }

    /// An executor over a session only.
    pub fn with_session(session: &'a FederationSession) -> Self {
        Self::new(None, Some(session))
    }
}

impl ForeignExecutor for FederatedExec<'_> {
    fn prepare(&self, _ctx: &PlanCtx, ops: &[Op]) {
        if let Some(session) = self.session {
            session.prepare(ops);
        }
    }

    fn claim_filters(&self, ops: Vec<Op>) -> Vec<Op> {
        match self.session {
            Some(session) => super::filter::claim(ops, self.registry, session),
            None => ops,
        }
    }

    fn foreign_scan(
        &self,
        op: &Op,
        input: StageInput,
        source: &ForeignSourceSpec,
        join: bool,
        _ctx: &PlanCtx,
    ) -> Result<RowSet, String> {
        if !self.admits(source) {
            return Err(inline_source::refusal());
        }
        let (input, join) = match input {
            StageInput::NoneYet => (RowSet::new(), false),
            StageInput::Rows(rows) if join && rows.is_empty() => return Ok(rows),
            StageInput::Rows(rows) => (rows, join),
        };
        super::run::foreign_scan(
            op,
            input,
            source,
            join,
            self.registry,
            self.session,
            self.outbound_allow(),
        )
        .map_err(|error| match source {
            ForeignSourceSpec::Named { name } => with_source(name, error),
            _ => error,
        })
    }

    fn foreign_named(&self, op: &Op, name: &str, _ctx: &PlanCtx) -> Result<RowSet, String> {
        super::run::foreign_named(op, name, self.registry, self.session)
            .map_err(|error| with_source(name, error))
    }

    fn narrow_budget(&self, budget: FederationBudget) -> bool {
        match self.session {
            Some(session) => {
                session.narrow_budget(budget);
                true
            }
            None => false,
        }
    }

    fn kept_plans(&self, ops: &[Op]) -> Vec<KeptPlanReport> {
        let Some(scope) = self.session.and_then(FederationSession::cache_scope) else {
            return Vec::new();
        };
        if !super::enabled() {
            return Vec::new();
        }
        ops.iter()
            .filter_map(|op| {
                // Resolve exactly as `foreign_scan` and `foreign_named` do, so the shape
                // digest is the key `kept_for` reads at run time.
                let remote = match op {
                    Op::ForeignScan { source, .. } if self.admits(source) => {
                        super::remote::resolve(source, self.registry, self.outbound_allow())
                    }
                    Op::Foreign { name } => self
                        .registry
                        .and_then(|registry| super::remote::resolve_named(name, registry)),
                    _ => None,
                }?;
                let label = remote.label();
                let kept = super::plan_evolution::kept_plan(
                    scope.plan_owner(),
                    &super::plan_evolution::shape_digest_of(&label),
                )?;
                Some(KeptPlanReport {
                    source: redacted_label(&label),
                    plan_digest: kept.plan_digest,
                    receipt_job_id: kept.receipt_job_id,
                    baseline_digest: kept.evidence.baseline_digest,
                    replays: kept.evidence.replays,
                    p50_before_us: kept.evidence.p50_before_us,
                    p50_after_us: kept.evidence.p50_after_us,
                    bytes_before: kept.evidence.bytes_before,
                    bytes_after: kept.evidence.bytes_after,
                })
            })
            .collect()
    }

    fn baseline_digest(&self, ops: &[Op]) -> Option<String> {
        let scope = self.session.and_then(FederationSession::cache_scope)?;
        if !super::enabled() {
            return None;
        }
        // The first source the plan reads that this tenant has observed: the plan in force
        // while none is kept (MEDULLA-CQ-ORCH-R011.3).
        ops.iter().find_map(|op| {
            let remote = match op {
                Op::ForeignScan { source, .. } if self.admits(source) => {
                    super::remote::resolve(source, self.registry, self.outbound_allow())
                }
                Op::Foreign { name } => self
                    .registry
                    .and_then(|registry| super::remote::resolve_named(name, registry)),
                _ => None,
            }?;
            super::plan_evolution::baseline_plan_of(
                scope.plan_owner(),
                &super::plan_evolution::shape_digest_of(&remote.label()),
            )
        })
    }

    fn fragment_reports(&self) -> Vec<ForeignFragmentReport> {
        let Some(session) = self.session else {
            return Vec::new();
        };
        session
            .trace()
            .iter()
            .map(|fragment| {
                let source = redacted_label(&fragment.source);
                let estimate = match fragment.estimate {
                    EstimateProvenance::NotNeeded => "not-needed".to_string(),
                    EstimateProvenance::Default => "default".to_string(),
                    EstimateProvenance::Learned { samples, rows } => {
                        format!("learned(samples={samples}, rows={rows:.2})")
                    }
                };
                ForeignFragmentReport {
                    label: format!(
                        "REMOTE {source} strategy={:?} keys={} limit={:?}{} requests={} fetched={} kept={} estimate={estimate} mode={}{}",
                        fragment.strategy, fragment.keys_pushed, fragment.limit_pushed,
                        if fragment.filter_pushed.is_empty() {
                            String::new()
                        } else {
                            format!(" filter={}", fragment.filter_pushed.join(","))
                        },
                        fragment.requests, fragment.rows_fetched, fragment.rows_kept,
                        medulla_federation_foreign_sources::federation_opt::trace::mode_word(fragment.mode),
                        // MEDULLA-FEDERATED-QUERY-R091.3: the digest of a kept plan that
                        // changed this fragment's choice.
                        fragment
                            .kept_plan
                            .as_deref()
                            .map_or_else(String::new, |digest| format!(" kept_plan={digest}")),
                    ),
                    estimated_rows: match fragment.estimate {
                        EstimateProvenance::Learned { rows, .. } => rows,
                        _ => 0.0,
                    },
                    rows: fragment.rows_kept as u64,
                    micros: fragment.elapsed_ms.saturating_mul(1000),
                }
            })
            .collect()
    }
}
