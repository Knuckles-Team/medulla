//! The operation-audit row of one committed uncertain-effect write
//! (MEDULLA-DURABLE-KERNEL-R820.5).
//!
//! One reservation+outcome pair per start mark and per receipt: the job ID, the item revision, the
//! attempt, the outcome and the time. Never the request parameters, never a
//! credential; the revision, outcome and time are bound by `params_sha256`.

use super::*;
use medulla_work_types_orchestration::work_item_read::EffectWriteResult;

/// Who did what, for one committed effect write.
pub struct EffectAudit<'a> {
    pub tenant: &'a str,
    pub principal: &'a str,
    /// `MarkWorkItemEffectStarted` or `RecordEffectReceipt`.
    pub op: &'static str,
    pub result: &'a EffectWriteResult,
    pub now_ms: u64,
}

#[cfg(feature = "security")]
use sha2::Digest;

/// The audit `request_id` is a bounded token: the readable
/// `job:attempt:outcome` when it fits the token alphabet, else its digest.
#[cfg(feature = "security")]
fn request_id(result: &EffectWriteResult) -> String {
    let readable = format!(
        "{}:{}:{}",
        result.work_item_id,
        result.attempt,
        result.outcome_label()
    );
    let fits = readable.len() <= 128
        && readable
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-/".contains(&b));
    if fits {
        readable
    } else {
        hex::encode(sha2::Sha256::digest(readable.as_bytes()))
    }
}

#[cfg(feature = "security")]
fn effect_audit_event(entry: &EffectAudit<'_>) -> medulla_store::redb_store::OperationAuditEvent {
    let result = entry.result;
    let bound = format!(
        "{}\0{}\0{}\0{}\0{}",
        result.work_item_id,
        result.attempt,
        result.revision,
        result.outcome_label(),
        entry.now_ms
    );
    medulla_store::redb_store::OperationAuditEvent {
        tenant: entry.tenant.to_string(),
        principal: entry.principal.to_string(),
        op: entry.op.to_string(),
        surface: "engine".to_string(),
        params_sha256: hex::encode(sha2::Sha256::digest(bound.as_bytes())),
        status: medulla_store::redb_store::audit_status::AuditStatus::settled(
            medulla_store::redb_store::audit_machine::AuditEvent::Succeed,
        ),
        request_id: request_id(result),
        audit_class: "event".to_string(),
        subject_iri: None,
        policy_iri: None,
        evidence: Default::default(),
    }
}

impl RedbBackend {
    /// Append the audit row of a committed effect write. The refusal of the
    /// writer is returned as it is (`AUDIT_WRITER_UNAVAILABLE` when none
    /// answered). A build without the `security` feature keeps no audit chain,
    /// so there is nothing to append.
    pub async fn audit_effect_write(
        &self,
        graph_fname: &str,
        entry: EffectAudit<'_>,
    ) -> Result<(), String> {
        // The operation audit is two-phase: an outcome closes a reservation
        // made under the same request identity, so each committed write is
        // exactly one reservation+outcome pair (MEDULLA-DURABLE-KERNEL-R820.5).
        #[cfg(feature = "security")]
        {
            let event = effect_audit_event(&entry);
            let outcome = medulla_store::redb_store::audit_machine::AuditEvent::Succeed;
            self.audit_append_settled(graph_fname, &event, outcome)
                .await?;
        }
        #[cfg(not(feature = "security"))]
        let _ = (graph_fname, entry);
        Ok(())
    }
}

/// One plan or checkpoint that a process wrote for the submitter of a run
/// (MEDULLA-IDENTITY-R760.41).
pub struct PublicationAudit<'a> {
    pub tenant: &'a str,
    /// The process that holds the lease.
    pub principal: &'a str,
    /// The persistence id of the person whose run it is.
    pub submitter: &'a str,
    pub op: &'static str,
    pub run_id: &'a str,
    pub revision: u64,
    pub payload_digest: &'a str,
}

impl RedbBackend {
    /// Append the audit row of a committed publication. A retry writes the same row once.
    pub async fn audit_publication(
        &self,
        graph_fname: &str,
        entry: PublicationAudit<'_>,
    ) -> Result<(), String> {
        #[cfg(feature = "security")]
        {
            let digest = |text: String| hex::encode(sha2::Sha256::digest(text.as_bytes()));
            let event = medulla_store::redb_store::OperationAuditEvent {
                tenant: entry.tenant.to_string(),
                principal: entry.principal.to_string(),
                op: entry.op.to_string(),
                surface: "engine".to_string(),
                params_sha256: digest(format!("{}\0{}", entry.run_id, entry.payload_digest)),
                status: medulla_store::redb_store::audit_status::AuditStatus::settled(
                    medulla_store::redb_store::audit_machine::AuditEvent::Succeed,
                ),
                request_id: digest(format!(
                    "{}\0{}\0{}",
                    entry.op, entry.run_id, entry.revision
                )),
                audit_class: "event".to_string(),
                subject_iri: None,
                policy_iri: None,
                evidence: std::collections::BTreeMap::from([(
                    "submitter".to_string(),
                    entry.submitter.to_string(),
                )]),
            };
            let outcome = medulla_store::redb_store::audit_machine::AuditEvent::Succeed;
            self.audit_append_settled(graph_fname, &event, outcome)
                .await?;
        }
        #[cfg(not(feature = "security"))]
        let _ = (graph_fname, entry);
        Ok(())
    }
}

/// One administrative operation on the whole engine, for its audit rows.
pub struct AdminAudit<'a> {
    /// The verified tenant id, as `AuditList` looks the rows up.
    pub tenant: &'a str,
    /// The persistence id of the principal.
    pub principal: &'a str,
    pub op: &'static str,
    /// The identity of the operation; a retry carries the same.
    pub request_id: &'a str,
    /// What the operation was asked for, bound by its digest.
    pub asked: &'a str,
}

impl RedbBackend {
    /// Append the reservation of an administrative operation, or with `finished` its outcome, to
    /// the audit records of the common graph (`MEDULLA-DURABLE-KERNEL-R862.21`). A build without
    /// the `security` feature keeps no audit chain.
    pub async fn audit_admin(&self, entry: &AdminAudit<'_>, finished: bool) -> Result<(), String> {
        #[cfg(feature = "security")]
        {
            use medulla_store::redb_store::{audit_machine, audit_status::AuditStatus};
            let status = match finished {
                true => AuditStatus::settled(audit_machine::AuditEvent::Succeed),
                false => audit_machine::AUDIT_MACHINE.initial,
            };
            let event = medulla_store::redb_store::OperationAuditEvent {
                tenant: entry.tenant.to_string(),
                principal: entry.principal.to_string(),
                op: entry.op.to_string(),
                surface: "engine".to_string(),
                params_sha256: hex::encode(sha2::Sha256::digest(entry.asked.as_bytes())),
                status,
                request_id: entry.request_id.to_string(),
                audit_class: "event".to_string(),
                subject_iri: None,
                policy_iri: None,
                evidence: Default::default(),
            };
            let chain = medulla_store::redb_store::read_audit_chain_scope(
                entry.tenant,
                &medulla_kernel::persist::sanitize("__commons__"),
            );
            self.audit_append(&chain, event).await?;
        }
        #[cfg(not(feature = "security"))]
        let _ = (entry, finished);
        Ok(())
    }
}

/// One admitted write that the engine finishes for its caller (MEDULLA-DURABLE-KERNEL-R034.2).
#[cfg(feature = "security")]
pub struct SealedWriteAudit<'a> {
    /// The verified tenant id of the caller.
    pub tenant: &'a str,
    /// The persistence id of the caller.
    pub principal: &'a str,
    /// Which kind of write.
    pub kind: &'static str,
    /// The id of its receipt.
    pub receipt_id: &'a str,
    /// When the caller had the write admitted.
    pub sealed_at_ms: u64,
}

/// What an attempt to finish a write is, by the records of the attempts before it.
#[cfg(feature = "security")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttemptRecord {
    /// Nobody has made this attempt yet.
    New,
    /// It was made before, and the process ended in it or it failed.
    Spent,
}

#[cfg(feature = "security")]
impl RedbBackend {
    /// Record that the engine begins attempt `attempt` to finish the write. The record is durable
    /// before the attempt, so an attempt that ends the process counts.
    pub async fn audit_attempt(
        &self,
        entry: &SealedWriteAudit<'_>,
        attempt: u64,
    ) -> Result<AttemptRecord, String> {
        let reserved = medulla_store::redb_store::audit_machine::AUDIT_MACHINE.initial;
        let receipt = self
            .audit_sealed(entry, "receipt.finish", attempt, reserved)
            .await?;
        Ok(match receipt.replayed {
            true => AttemptRecord::Spent,
            false => AttemptRecord::New,
        })
    }

    /// Record how attempt `attempt` ended.
    pub async fn audit_attempt_end(
        &self,
        entry: &SealedWriteAudit<'_>,
        attempt: u64,
        finished: bool,
    ) -> Result<(), String> {
        use medulla_store::redb_store::{audit_machine::AuditEvent, audit_status::AuditStatus};
        let status = AuditStatus::settled(match finished {
            true => AuditEvent::Succeed,
            false => AuditEvent::Fail,
        });
        self.audit_sealed(entry, "receipt.finish", attempt, status)
            .await
            .map(|_| ())
    }

    /// Record that the engine gave the write up.
    pub async fn audit_given_up(&self, entry: &SealedWriteAudit<'_>) -> Result<(), String> {
        use medulla_store::redb_store::audit_machine::{AuditEvent, AUDIT_MACHINE};
        use medulla_store::redb_store::audit_status::AuditStatus;
        for status in [
            AUDIT_MACHINE.initial,
            AuditStatus::settled(AuditEvent::Fail),
        ] {
            self.audit_sealed(entry, "receipt.refused", 0, status)
                .await?;
        }
        Ok(())
    }

    async fn audit_sealed(
        &self,
        entry: &SealedWriteAudit<'_>,
        op: &str,
        attempt: u64,
        status: medulla_store::redb_store::audit_status::AuditStatus,
    ) -> Result<
        medulla_protocol_types_result_contract::result_contract::security::AuditAppendReceipt,
        String,
    > {
        let receipt = hex::encode(sha2::Sha256::digest(entry.receipt_id.as_bytes()));
        let evidence = [
            ("finished_by", "engine".to_string()),
            ("kind", entry.kind.to_string()),
            ("sealed_at_ms", entry.sealed_at_ms.to_string()),
        ];
        let event = medulla_store::redb_store::OperationAuditEvent {
            tenant: entry.tenant.to_string(),
            principal: entry.principal.to_string(),
            op: op.to_string(),
            surface: "engine".to_string(),
            params_sha256: receipt.clone(),
            status,
            request_id: format!("{receipt}:{attempt}"),
            audit_class: "event".to_string(),
            subject_iri: None,
            policy_iri: None,
            evidence: evidence
                .map(|(key, value)| (key.to_string(), value))
                .into_iter()
                .collect(),
        };
        let chain = medulla_store::redb_store::read_audit_chain_scope(
            entry.tenant,
            &medulla_kernel::persist::sanitize("__commons__"),
        );
        self.audit_append(&chain, event).await
    }
}
