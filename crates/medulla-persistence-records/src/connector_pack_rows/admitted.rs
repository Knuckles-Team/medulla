//! The one admitted-write lifecycle every ConnectorPack catalog write shares.
//!
//! Import, projection completion, binding and retirement all commit the same
//! way: replay admission under a deterministic operation identity, one staged
//! Agent Library batch, owner rows, a typed domain receipt and the ledger
//! finish. They differ only in their identity, their effects and the rows they
//! write, so those three are the parameters and the lifecycle is written once.

use serde::de::DeserializeOwned;
use serde::Serialize;

use medulla_agent_types::agent_library::AgentLibraryMutationContext;
use medulla_mutation_types::mutation_scope::MutationOutboxIntent;
use medulla_mutation_types::{mutation::MutationReceipt, mutation::MutationResult};
use medulla_protocol_types::mutation_batch::MutationOperation;

use crate::agent_library::admitted_context;
use crate::agent_library::agent_library_operation_identity;
use crate::agent_library::native_lifecycle_batch;
use crate::agent_library::resolve_nonce_first;
use crate::agent_library::validate_context;
use crate::agent_library::AgentLibraryStore;
use crate::agent_revision::apply_owner_rows;
use crate::agent_revision::finish_committed_ledger;
use crate::agent_revision::finish_replayed;
use crate::agent_revision::policy_admitted_context;
use crate::agent_revision::recorded_receipt;
use crate::agent_revision::stage_batch;
use crate::agent_revision::within_write;
use medulla_connector_pack_records::agent_library::receipt::owner_batch_receipt;

/// The owner-row capability one pack write applies its rows through.
pub type PackOwnerWrite<'w> =
    medulla_transaction::AdmittedOwnerWrite<'w, medulla_storage::AgentLibraryOwner>;

/// Who one pack write is, for replay: the same identity replays the stored
/// result, a different body under the same key is `IDEMPOTENCY_CONFLICT`.
pub struct PackWriteIdentity<'a> {
    /// The purpose the admitted context is stamped with.
    pub purpose: &'static str,
    /// The operation kind folded into the replay identity.
    pub kind: &'static str,
    /// The receipt slug.
    pub slug: &'static str,
    /// The subject (connector) the operation names.
    pub subject: &'a str,
    /// The revision the operation is admitted against.
    pub revision: u64,
    /// The operation's content discriminator, when it has one.
    pub discriminator: Option<&'a str>,
    /// The typed mutation-result schema of the recorded result.
    pub result_schema: &'static str,
    /// The noun refusals name.
    pub noun: &'static str,
}

/// The kernel-visible effects of one pack write.
pub struct PackWriteEffects {
    /// The operations the staged batch records.
    pub operations: Vec<MutationOperation>,
    /// The outbox events the batch publishes.
    pub outbox: Vec<MutationOutboxIntent>,
}

/// What the staged batch commits as, for rows and receipts that name it.
pub struct PackWriteStaged {
    /// The staged batch's id.
    pub batch_id: String,
    /// The version the batch commits at.
    pub committed_version: u64,
}

impl AgentLibraryStore {
    /// Commit one pack write, or replay the result its identity recorded.
    ///
    /// `apply` writes the owner rows and returns the typed result the ledger
    /// records; every fallible step after the write opens aborts it.
    pub fn commit_pack_write<R>(
        &self,
        context: &AgentLibraryMutationContext,
        identity: PackWriteIdentity<'_>,
        effects: PackWriteEffects,
        apply: impl FnOnce(&PackOwnerWrite<'_>, &PackWriteStaged) -> Result<R, String>,
    ) -> Result<R, String>
    where
        R: Serialize + DeserializeOwned,
    {
        validate_context(self, context)?;
        let owner = self.scope_handle(&context.tenant_id)?;
        let txn = self.mutations.open_write(&owner)?;
        let (txn, admitted) = within_write(txn, |txn| {
            self.admit_pack_write(txn, &owner, context, &identity, effects, apply)
        })?;
        match admitted {
            Admitted::Staged { batch, result } => {
                self.commit_batch(txn, &batch)?;
                Ok(result)
            }
            Admitted::Recorded(recorded) => finish_replayed(
                &self.mutations,
                txn,
                &recorded.operation,
                &recorded.nonce,
                recorded.result,
                recorded.receipt,
            ),
        }
    }

    /// Commit pack writes of one tenant, in their order, with one durable commit.
    ///
    /// Each write is admitted, staged and finished exactly as [`Self::commit_pack_write`] does
    /// it, one after the other in one write transaction, and nothing is answered before that
    /// transaction is durable. A crash leaves all of them or none, so never a part of one. When
    /// one of them is refused, repeats a recorded result, or the transaction does not commit,
    /// nothing of the joint attempt stays and each is committed by itself, in the same order.
    /// One write therefore never takes another with it, and each answer is the one it would get
    /// alone (MEDULLA-TYPED-PACKS-R041.6).
    pub(crate) fn commit_pack_writes<R>(
        &self,
        writes: &[Box<dyn PackWriteJob<R>>],
    ) -> Vec<Result<R, String>>
    where
        R: Serialize + DeserializeOwned,
    {
        if writes.len() > 1 {
            // Why the joint attempt was given up is the answer of the write it stopped at.
            if let Ok(results) = self.commit_pack_writes_together(writes) {
                return results.into_iter().map(Ok).collect();
            }
        }
        writes
            .iter()
            .map(|write| {
                self.commit_pack_write(
                    write.context(),
                    write.identity(),
                    write.effects()?,
                    |rows, staged| write.apply(rows, staged),
                )
            })
            .collect()
    }

    pub(super) fn commit_pack_writes_together<R>(
        &self,
        writes: &[Box<dyn PackWriteJob<R>>],
    ) -> Result<Vec<R>, String>
    where
        R: Serialize + DeserializeOwned,
    {
        let tenant = &writes
            .first()
            .ok_or_else(|| "no pack write to commit".to_string())?
            .context()
            .tenant_id;
        let owner = self.scope_handle(tenant)?;
        let txn = self.mutations.open_write(&owner)?;
        let (txn, (last, results)) = within_write(txn, |txn| {
            let mut results = Vec::with_capacity(writes.len());
            let mut last = None;
            for write in writes {
                if write.context().tenant_id != *tenant {
                    return Err("joined pack writes name two tenants".to_string());
                }
                validate_context(self, write.context())?;
                let admitted = self.admit_pack_write(
                    txn,
                    &owner,
                    write.context(),
                    &write.identity(),
                    write.effects()?,
                    |rows, staged| write.apply(rows, staged),
                )?;
                let Admitted::Staged { batch, result } = admitted else {
                    return Err("a joined pack write was recorded before".to_string());
                };
                results.push(result);
                last = Some(batch);
            }
            let last = last.ok_or_else(|| "no pack write was staged".to_string())?;
            Ok((last, results))
        })?;
        self.commit_batch(txn, &last)?;
        Ok(results)
    }

    /// Admit one pack write inside the open write: the result its identity recorded, or its
    /// rows and its ledger half staged. The caller ends the write.
    fn admit_pack_write<R>(
        &self,
        txn: &medulla_transaction::AdmittedMutation<'_, medulla_storage::AgentLibraryOwner>,
        owner: &medulla_storage::OwnedStoreHandle<medulla_storage::AgentLibraryOwner>,
        context: &AgentLibraryMutationContext,
        identity: &PackWriteIdentity<'_>,
        effects: PackWriteEffects,
        apply: impl FnOnce(&PackOwnerWrite<'_>, &PackWriteStaged) -> Result<R, String>,
    ) -> Result<Admitted<R>, String>
    where
        R: Serialize + DeserializeOwned,
    {
        // The replay identity is minted from the SAME policy-admitted context
        // the batch envelope carries: an N-operation pack batch has its own
        // effective policy digest, and an identity minted from the
        // single-operation digest would never bind that batch's authority.
        let replay_context = policy_admitted_context(
            &admitted_context(context, identity.purpose)?,
            &effects.operations,
        )?;
        let nonce = resolve_nonce_first(&self.mutations, txn, &replay_context)?;
        let operation = bind_batch_method(
            agent_library_operation_identity(
                owner,
                &replay_context,
                identity.kind,
                identity.subject,
                identity.revision,
                identity.discriminator,
            )?,
            &effects.operations,
        )?;
        let replay = self.mutations.resolve_replay(txn, &operation, &nonce)?;
        if let Some(receipt) = recorded_receipt(replay, identity.noun)? {
            let result = decode_recorded::<R>(&receipt, identity.result_schema, identity.noun)?;
            return Ok(Admitted::Recorded(Box::new(Recorded {
                operation,
                nonce,
                result,
                receipt,
            })));
        }
        let admission = PackAdmission {
            owner,
            context: &replay_context,
            operation: &operation,
            nonce: &nonce,
        };
        let (batch, result) = self.stage_pack_write(txn, &admission, identity, effects, apply)?;
        Ok(Admitted::Staged {
            batch: Box::new(batch),
            result,
        })
    }

    /// Stage the batch, apply its owner rows and finish its ledger half
    /// inside the open write; the caller commits or the write aborts.
    fn stage_pack_write<R: Serialize>(
        &self,
        txn: &medulla_transaction::AdmittedMutation<'_, medulla_storage::AgentLibraryOwner>,
        admission: &PackAdmission<'_>,
        identity: &PackWriteIdentity<'_>,
        effects: PackWriteEffects,
        apply: impl FnOnce(&PackOwnerWrite<'_>, &PackWriteStaged) -> Result<R, String>,
    ) -> Result<(medulla_protocol_types::mutation_batch::MutationBatch, R), String> {
        let batch_context = policy_admitted_context(admission.context, &effects.operations)?;
        let (batch_id, staged) = stage_batch(
            self,
            txn,
            admission.owner,
            &batch_context,
            (admission.operation, admission.nonce),
            identity.noun,
            |version, batch_id| {
                native_lifecycle_batch(
                    admission.owner,
                    &batch_context,
                    batch_id,
                    version,
                    effects.operations,
                    effects.outbox,
                )
            },
        )?;
        let meta = PackWriteStaged {
            batch_id,
            committed_version: staged.committed_version,
        };
        let mut applied = None;
        apply_owner_rows(txn, admission.owner, &staged.batch, |write| {
            applied = Some(apply(write, &meta)?);
            Ok(())
        })?;
        let result =
            applied.ok_or_else(|| format!("{} owner rows produced no result", identity.noun))?;
        let mutation_result = medulla_connector_pack_records::agent_row::domain_result(
            &result,
            identity.result_schema,
            identity.noun,
        )?;
        let result_bytes = medulla_storage_layout::codec::encode_bounded(
            &mutation_result,
            &format!("{} domain result", identity.noun),
        )?;
        let authority_receipt = owner_batch_receipt(
            admission.operation,
            admission.nonce,
            &staged.batch,
            identity.slug,
            mutation_result,
            staged.committed_version,
            admission.context.created_at_ms,
        )?;
        finish_committed_ledger(
            &self.mutations,
            txn,
            (&staged, &result_bytes),
            admission.context.created_at_ms,
            (admission.operation, admission.nonce, &authority_receipt),
            identity.noun,
        )?;
        Ok((staged.batch, result))
    }
}

/// One pack write that can be committed together with others. Its parts are asked for again when
/// the joint commit is given up, so they answer the same each time.
pub trait PackWriteJob<R>: Send {
    /// The mutation context the write is admitted with.
    fn context(&self) -> &AgentLibraryMutationContext;
    /// Who the write is, for replay.
    fn identity(&self) -> PackWriteIdentity<'_>;
    /// The kernel-visible effects of the write.
    fn effects(&self) -> Result<PackWriteEffects, String>;
    /// Write the owner rows and give the typed result.
    fn apply(&self, rows: &PackOwnerWrite<'_>, staged: &PackWriteStaged) -> Result<R, String>;
}

/// What the admission of one pack write came to inside its open write.
enum Admitted<R> {
    /// Its rows and its ledger half are staged.
    Staged {
        batch: Box<medulla_protocol_types::mutation_batch::MutationBatch>,
        result: R,
    },
    /// Its identity was committed before.
    Recorded(Box<Recorded<R>>),
}

/// The recorded result of a pack write and what consumes the nonce of its repeat.
struct Recorded<R> {
    operation: medulla_identity_relations::authority::OperationReplayIdentity,
    nonce: medulla_identity_relations::authority::NonceReplayKey,
    result: R,
    receipt: MutationReceipt,
}

/// The replay admission one pack write was granted before it staged.
struct PackAdmission<'a> {
    owner: &'a medulla_storage::OwnedStoreHandle<medulla_storage::AgentLibraryOwner>,
    context: &'a AgentLibraryMutationContext,
    operation: &'a medulla_identity_relations::authority::OperationReplayIdentity,
    nonce: &'a medulla_identity_relations::authority::NonceReplayKey,
}

/// Decode the typed result a replayed receipt recorded, refusing a receipt of
/// any other schema: a replay must answer what the first attempt answered.
fn decode_recorded<R: DeserializeOwned>(
    receipt: &MutationReceipt,
    schema: &str,
    noun: &str,
) -> Result<R, String> {
    receipt.validate()?;
    let MutationResult::DomainResult {
        schema_id, payload, ..
    } = &receipt.result
    else {
        return Err(format!(
            "CORRUPT_MUTATION_LEDGER: {noun} replay has no result"
        ));
    };
    if schema_id.as_str() != schema {
        return Err(format!(
            "CORRUPT_MUTATION_LEDGER: {noun} result schema differs"
        ));
    }
    medulla_connector_pack_records::agent_row::decode(payload.as_slice(), noun)
}

/// Name the method the batch envelope will carry. A single-operation batch is
/// that operation's method; an N-operation pack batch is the compiled-methods
/// batch, and an identity that still named `ApplyMutation` would never bind
/// the envelope's authority (the kernel refuses the begin). The method schema
/// digest stays the envelope's `ApplyMutation` digest.
fn bind_batch_method(
    mut operation: medulla_identity_relations::authority::OperationReplayIdentity,
    operations: &[MutationOperation],
) -> Result<medulla_identity_relations::authority::OperationReplayIdentity, String> {
    let method = medulla_protocol_types::mutation_batch::batch_method_id(operations, false)?;
    operation.method_schema_id = medulla_protocol_types::mutation_batch::method_schema_id(&method)?;
    operation.method = method;
    operation.validate()?;
    Ok(operation)
}
