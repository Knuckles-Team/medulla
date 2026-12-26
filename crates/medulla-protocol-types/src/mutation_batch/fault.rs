use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

use serde::Deserialize;

use super::*;

/// The schema of the armed fault; a configuration of any other version is refused.
const SCHEMA_VERSION: u8 = 2;

/// Which batch the fault is armed for. The kind is the closed type [`BatchKind`], read
/// from the batch's own header ([`MutationEnvelope::kind`]); a spelling never selects a
/// batch. Within a kind a batch is named either by its dispatch request number (an
/// operation whose request number is the caller's transport number) or by the ordinal of
/// the batch among those the process has seen at the armed phase and domain, narrowed to
/// one graph (or native resource) when `graph` is given. An owner-maintenance write has no
/// request, and some operations (the work-item lease family) carry a request number
/// derived from their idempotency key, so both are named by ordinal.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FaultTarget {
    batch_kind: BatchKind,
    #[serde(default)]
    request_id: Option<u64>,
    #[serde(default)]
    graph: Option<String>,
    #[serde(default)]
    ordinal: Option<u32>,
}

impl FaultTarget {
    fn is_well_formed(&self) -> bool {
        match (self.batch_kind, self.request_id, self.ordinal) {
            (BatchKind::Operation, Some(request_id), None) => {
                request_id != 0 && self.graph.is_none()
            }
            (BatchKind::Operation, None, Some(ordinal)) => ordinal != 0,
            (BatchKind::Maintenance, None, Some(ordinal)) => ordinal != 0,
            _ => false,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CertificationFaultSpec {
    schema_version: u8,
    nonce: String,
    target: FaultTarget,
    domain: DurabilityDomain,
    phase: MutationCommitPhase,
}

impl CertificationFaultSpec {
    fn is_well_formed(&self) -> bool {
        let target_valid = self.target.is_well_formed();
        self.schema_version == SCHEMA_VERSION
            && target_valid
            && self.nonce.len() == 64
            && self
                .nonce
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    }
}

/// The environment variable that carries the fault. Only a process the operator started
/// in the certification posture honours it; a request can never set a process
/// environment, so no client can arm a fault.
const FAULT_ENV: &str = "MEDULLA_CERTIFICATION_FAULT";
/// The explicit certification posture. A production deploy never sets it; without it a
/// fault in the environment is ignored and the write runs normally.
const POSTURE_ENV: &str = medulla_method_contract::readiness_report::CERTIFICATION_POSTURE_ENV;

/// Decide whether this process is armed from its fault variable and its posture
/// variable. `Ok(None)` is the unarmed process (the hook is then one load); an armed
/// process needs the posture to be exactly `1`.
fn arm_from(
    fault: Option<std::ffi::OsString>,
    posture: Option<std::ffi::OsString>,
) -> Result<Option<CertificationFaultSpec>, String> {
    let Some(raw) = fault else {
        return Ok(None);
    };
    if posture.as_deref() != Some(std::ffi::OsStr::new("1")) {
        eprintln!(
            "{FAULT_ENV} is set but {POSTURE_ENV}=1 is not: the certification fault is ignored"
        );
        return Ok(None);
    }
    let raw = raw
        .into_string()
        .map_err(|_| "certification fault configuration is not UTF-8".to_string())?;
    let spec: CertificationFaultSpec = serde_json::from_str(&raw)
        .map_err(|_| "certification fault configuration is invalid".to_string())?;
    if spec.is_well_formed() {
        Ok(Some(spec))
    } else {
        Err("certification fault configuration is invalid".to_string())
    }
}

/// The armed fault, read from the process environment once.
fn armed() -> &'static Result<Option<CertificationFaultSpec>, String> {
    static ARMED: OnceLock<Result<Option<CertificationFaultSpec>, String>> = OnceLock::new();
    ARMED.get_or_init(|| arm_from(std::env::var_os(FAULT_ENV), std::env::var_os(POSTURE_ENV)))
}

/// Batches of the armed kind seen at the armed phase and domain, for an ordinal target.
static BATCHES_SEEN: AtomicU32 = AtomicU32::new(0);

/// Abort at one exact MutationBatch boundary when the release-certification
/// process has been explicitly armed.
#[doc(hidden)]
pub fn apply_certification_fault(
    batch: &MutationBatch,
    phase: MutationCommitPhase,
) -> Result<(), String> {
    let spec = match armed() {
        Ok(None) => return Ok(()),
        Ok(Some(spec)) => spec,
        Err(refusal) => return Err(refusal.clone()),
    };
    if spec.phase != phase
        || !batch
            .operations
            .iter()
            .any(|operation| operation.domain == spec.domain)
    {
        return Ok(());
    }
    let target = &spec.target;
    if batch.envelope.kind() != target.batch_kind {
        return Ok(());
    }
    match (target.request_id, target.ordinal) {
        (Some(request_id), _) => {
            if !batch_matches_request(batch, request_id) {
                return Ok(());
            }
            eprintln!(
                "MEDULLA_CERTIFICATION_FAULT phase={:?} domain={:?} request_id={}",
                phase, spec.domain, request_id
            );
        }
        (None, Some(ordinal)) => {
            if target
                .graph
                .as_deref()
                .is_some_and(|armed_graph| armed_graph != scope_name(batch))
            {
                return Ok(());
            }
            let seen = BATCHES_SEEN.fetch_add(1, Ordering::SeqCst) + 1;
            // Armed processes only: the certification log names every candidate, so
            // an ordinal is chosen from what the engine did rather than guessed.
            eprintln!(
                "MEDULLA_CERTIFICATION_FAULT_CANDIDATE phase={:?} domain={:?} kind={:?} scope={} ordinal={}",
                phase,
                spec.domain,
                target.batch_kind,
                scope_name(batch),
                seen
            );
            if seen != ordinal {
                return Ok(());
            }
            eprintln!(
                "MEDULLA_CERTIFICATION_FAULT phase={:?} domain={:?} batch_ordinal={}",
                phase, spec.domain, ordinal
            );
        }
        (None, None) => return Ok(()),
    }
    std::process::abort();
}

/// The graph a batch's scope names, or the resource of a native scope.
fn scope_name(batch: &MutationBatch) -> &str {
    match batch.identity.scope() {
        MutationScope::Graph { graph } => graph.as_str(),
        MutationScope::Native { resource, .. } => resource.as_str(),
    }
}

/// Whether a batch was compiled for `request_id`.
///
/// The dispatch request number lives in the batch's authority context as its
/// canonical `OpaqueId` spelling, so this reads it back through the one encoder
/// (`request_opaque_id`) rather than re-deriving the format here. An
/// owner-maintenance batch has no caller and therefore no request at all, so it
/// is selected by [`FaultTarget::Maintenance`] instead.
fn batch_matches_request(batch: &MutationBatch, request_id: u64) -> bool {
    batch.envelope.operation().is_some_and(|envelope| {
        envelope.authority.request_id.as_str()
            == crate::mutation_batch::request_opaque_id(request_id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONCE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn spec(target: &str) -> Result<CertificationFaultSpec, serde_json::Error> {
        serde_json::from_str(&format!(
            r#"{{"schema_version":2,"nonce":"{NONCE}","target":{target},"domain":"kv_store","phase":"before_rows"}}"#
        ))
    }

    // spec: MEDULLA-DURABLE-KERNEL-R882
    #[test]
    fn a_fault_names_an_operation_by_request_or_ordinal_and_a_maintenance_write_by_ordinal() {
        for target in [
            r#"{"batch_kind":"operation","request_id":3}"#,
            r#"{"batch_kind":"operation","graph":"g","ordinal":1}"#,
            r#"{"batch_kind":"maintenance","graph":"bootstrap","ordinal":1}"#,
            r#"{"batch_kind":"maintenance","ordinal":2}"#,
        ] {
            assert!(spec(target).unwrap().is_well_formed(), "{target}");
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R882
    #[test]
    fn a_fault_with_an_unknown_kind_zero_number_mixed_target_or_old_schema_is_refused() {
        assert!(spec(r#"{"batch_kind":"saga","ordinal":1}"#).is_err());
        for target in [
            r#"{"batch_kind":"operation","request_id":0}"#,
            r#"{"batch_kind":"operation","request_id":1,"ordinal":1}"#,
            r#"{"batch_kind":"operation"}"#,
            r#"{"batch_kind":"maintenance","ordinal":0}"#,
            r#"{"batch_kind":"maintenance","request_id":1}"#,
        ] {
            assert!(!spec(target).unwrap().is_well_formed(), "{target}");
        }
        let old = serde_json::from_str::<CertificationFaultSpec>(&format!(
            r#"{{"schema_version":1,"nonce":"{NONCE}","request_id":3,"domain":"kv_store","phase":"before_rows"}}"#
        ));
        assert!(old.is_err());
    }

    const FAULT: &str = r#"{"schema_version":2,"nonce":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","target":{"batch_kind":"operation","request_id":3},"domain":"kv_store","phase":"before_rows"}"#;

    fn env(value: &str) -> Option<std::ffi::OsString> {
        Some(value.into())
    }

    // spec: MEDULLA-DURABLE-KERNEL-R882
    #[test]
    fn a_process_without_the_certification_posture_refuses_to_arm_and_runs_normally() {
        // No fault: unarmed. A fault without the posture, or with any other posture
        // value, is ignored rather than armed or refused.
        assert!(arm_from(None, env("1")).unwrap().is_none());
        for posture in [None, env(""), env("0"), env("true"), env("yes"), env("2")] {
            assert!(arm_from(env(FAULT), posture).unwrap().is_none());
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R882
    #[test]
    fn the_certification_posture_arms_a_well_formed_fault_and_refuses_a_malformed_one() {
        assert!(arm_from(env(FAULT), env("1")).unwrap().is_some());
        assert!(arm_from(env("{}"), env("1")).is_err());
        assert!(arm_from(env("not json"), env("1")).is_err());
    }
}
