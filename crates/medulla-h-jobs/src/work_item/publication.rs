//! The plan and the checkpoints of a run, written by who holds its lease
//! (MEDULLA-IDENTITY-R760.41).
//!
//! The holder is the submitter itself or the process that claimed the run for it. The row stays
//! the submitter's. A process writes only while the delegation of the run stands, which is asked
//! once more where the write commits.

use std::future::Future;

use medulla_persistence::redb_backend::{PublicationAudit, RedbBackend};
use medulla_persistence::AsRedb;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::batch_compile::principal_fingerprint;
use medulla_work_types_orchestration::run_publication::{PublishingCaller, RunPublisher};

use super::HandleContext;

/// A publication of a process for the submitter of the run.
pub(super) struct ForSubmitter {
    op: &'static str,
    run_id: String,
    submitter: String,
    delegation_id: Option<String>,
}

/// Admit a publication and give it the verified transport identity for its retry key; every
/// other method passes through. Authorization precedes the retry ledger, so an old receipt is
/// disclosed to nobody else.
pub(super) async fn prepare(
    ctx: &HandleContext<'_>,
    method: Method,
) -> Result<(Method, Option<ForSubmitter>), String> {
    match method {
        Method::PublishCurrentPlan { mut request } => {
            request.idempotency_key = retry_key(ctx, &request.tenant)?;
            request.validate()?;
            let (backend, graph, caller) = authority(ctx, "current-plan")?;
            let run_id = request.snapshot.run_id.clone();
            let publisher = backend
                .current_plan_publisher(&graph, &request.tenant, &run_id, caller)
                .await?
                .ok_or("ACCESS_DENIED: current-plan owner unavailable")?;
            let publication = ForSubmitter::of("PublishCurrentPlan", run_id, publisher);
            Ok((Method::PublishCurrentPlan { request }, publication))
        }
        Method::PublishRunCheckpoint { mut request } => {
            request.idempotency_key = retry_key(ctx, &request.tenant)?;
            let (backend, graph, caller) = authority(ctx, "checkpoint")?;
            let run = medulla_work_types::run_checkpoint::GetRunCheckpointRequest {
                tenant: request.tenant.clone(),
                work_item_id: request.work_item_id.clone(),
                run_id: request.run_id.clone(),
                context_id: request.context_id.clone(),
                current_claim: None,
            };
            let publisher = backend
                .checkpoint_publisher(&graph, run, caller)
                .await?
                .ok_or("ACCESS_DENIED: checkpoint owner unavailable")?;
            let run_id = request.run_id.clone();
            let publication = ForSubmitter::of("PublishRunCheckpoint", run_id, publisher);
            // A memory without an owner is the submitter's, whoever writes the checkpoint.
            let owner = publication
                .as_ref()
                .map_or(ctx.verified_context.agent_id(), |run| &run.submitter);
            let snapshot = &mut request.snapshot;
            let references = snapshot.short_term.iter_mut();
            for reference in references.chain(&mut snapshot.long_term) {
                reference.owner.get_or_insert_with(|| owner.to_string());
            }
            request.validate()?;
            Ok((Method::PublishRunCheckpoint { request }, publication))
        }
        other => Ok((other, None)),
    }
}

fn retry_key(ctx: &HandleContext<'_>, tenant: &str) -> Result<String, String> {
    medulla_h_jobs_executor_quality::native_write_authority::require_carrier_tenant(
        tenant,
        ctx.verified_context.tenant(),
    )?;
    Ok(ctx.verified_context.idempotency_key().to_string())
}

fn authority<'a>(
    ctx: &'a HandleContext<'_>,
    kind: &str,
) -> Result<(&'a RedbBackend, String, PublishingCaller), String> {
    let backend = ctx
        .persistence
        .as_ref()
        .and_then(|backend| backend.as_redb())
        .ok_or_else(|| format!("{kind} publication requires native persistence"))?;
    let principal = ctx.verified_context.principal();
    let caller = PublishingCaller {
        principal: principal_fingerprint(principal)?,
        claimant: principal_fingerprint(ctx.caller.unwrap_or(principal))?,
    };
    let graph = medulla_kernel::persist::sanitize(ctx.graph_name);
    Ok((backend, graph, caller))
}

impl ForSubmitter {
    fn of(op: &'static str, run_id: String, publisher: RunPublisher) -> Option<Self> {
        match publisher {
            RunPublisher::Submitter => None,
            RunPublisher::For {
                submitter,
                delegation_id,
            } => Some(Self {
                op,
                run_id,
                submitter,
                delegation_id,
            }),
        }
    }

    /// Commit the publication while the delegation of the run stands, and audit the process with
    /// the person it worked for.
    pub(super) async fn commit(
        self,
        ctx: &HandleContext<'_>,
        commit: impl Future<Output = Result<ResultPayload, String>>,
    ) -> Result<ResultPayload, String> {
        let committed = self.held_to_the_delegation(ctx, commit).await?;
        self.audit(ctx, &committed).await?;
        Ok(committed)
    }

    #[cfg(feature = "security")]
    async fn held_to_the_delegation(
        &self,
        ctx: &HandleContext<'_>,
        commit: impl Future<Output = Result<ResultPayload, String>>,
    ) -> Result<ResultPayload, String> {
        use medulla_isolation::rbac_persist::kept_rights::{
            of_a_run, ActingDelegation, DELEGATION_UNUSABLE,
        };
        // The log was judged where it was proposed; every replica stores its entry alike.
        #[cfg(feature = "raft")]
        if medulla_kernel::kernel::dispatch_support::is_replicated_apply() {
            return commit.await;
        }
        let (Some(policy), Some(id)) = (&ctx.policy, &self.delegation_id) else {
            return Err(DELEGATION_UNUSABLE.to_string());
        };
        let delegation = ActingDelegation {
            id: id.clone(),
            tenant: ctx.verified_context.tenant().to_string(),
            scopes: &medulla_capabilities::scopes::ScopeRegistry,
        };
        let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
        let rights = of_a_run(policy.clone(), delegation, self.submitter.clone(), now_ms);
        // Asked here as well, so that a retry tells no old receipt after the delegation ended.
        rights.still_stand()?;
        medulla_server_api::request_scope::also_on(rights, commit).await
    }

    /// A build without the policy store knows no delegation, so nobody works for another.
    #[cfg(not(feature = "security"))]
    async fn held_to_the_delegation(
        &self,
        _ctx: &HandleContext<'_>,
        _commit: impl Future<Output = Result<ResultPayload, String>>,
    ) -> Result<ResultPayload, String> {
        let _ = &self.delegation_id;
        Err("DELEGATION_INVALID: the agent-run delegation is not active".to_string())
    }

    async fn audit(
        &self,
        ctx: &HandleContext<'_>,
        committed: &ResultPayload,
    ) -> Result<(), String> {
        #[derive(serde::Deserialize)]
        struct Published {
            revision: u64,
            payload_digest: String,
        }
        let Some(backend) = ctx.persistence.as_ref().and_then(|p| p.as_redb()) else {
            return Ok(());
        };
        let published: Published =
            crate::delegation::validation::decode_native_result(committed.clone())?;
        let submitter =
            medulla_server_api_knob_config::mutation_batch::identity_metadata::principal_persistence_id(
                &self.submitter,
            );
        super::effect_evidence::in_the_chain(ctx, |graph, tenant, principal| async move {
            backend
                .audit_publication(
                    &graph,
                    PublicationAudit {
                        tenant: &tenant,
                        principal: &principal,
                        submitter: &submitter,
                        op: self.op,
                        run_id: &self.run_id,
                        revision: published.revision,
                        payload_digest: &published.payload_digest,
                    },
                )
                .await
        })
        .await
    }
}
