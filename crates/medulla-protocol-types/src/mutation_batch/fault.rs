use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

use serde::Deserialize;

use super::*;

/// The schema of the armed fault; a configuration of any other version is refused.
const SCHEMA_VERSION: u8 = 2;

/// Which batch the fault is armed for. The kind is a closed type read from the
/// batch's own header ([`MutationEnvelope::kind`]); a spelling never selects a batch.
#[derive(Debug, Deserialize)]
#[serde(tag = "batch_kind", rename_all = "snake_case", deny_unknown_fields)]
enum FaultTarget {
    /// A caller's operation, by its dispatch request number.
    Operation { request_id: u64 },
    /// An owner-maintenance write, which has no request: by the graph (or native
    /// resource) its scope names, when one is given, and by the ordinal of the batch
    /// among those the process has seen at the armed phase for that domain and scope.
    Maintenance {
        #[serde(default)]
        graph: Option<String>,
        ordinal: u32,
    },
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
        let target_valid = match &self.target {
            FaultTarget::Operation { request_id } => *request_id != 0,
            FaultTarget::Maintenance { ordinal, .. } => *ordinal != 0,
        };
        self.schema_version == SCHEMA_VERSION
            && target_valid
            && self.nonce.len() == 64
            && self
                .nonce
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    }
}

/// The armed fault, read from the process environment once. `None` when the process
/// was not armed, which is every production process: the hook is then one load.
fn armed() -> &'static Result<Option<CertificationFaultSpec>, String> {
    const ENV: &str = "MEDULLA_CERTIFICATION_FAULT";
    static ARMED: OnceLock<Result<Option<CertificationFaultSpec>, String>> = OnceLock::new();
    ARMED.get_or_init(|| {
        let Some(raw) = std::env::var_os(ENV) else {
            return Ok(None);
        };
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
    })
}

/// Maintenance batches seen at the armed phase for the armed domain and scope.
static MAINTENANCE_SEEN: AtomicU32 = AtomicU32::new(0);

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
    match (&spec.target, batch.envelope.kind()) {
        (FaultTarget::Operation { request_id }, BatchKind::Operation) => {
            if !batch_matches_request(batch, *request_id) {
                return Ok(());
            }
            eprintln!(
                "MEDULLA_CERTIFICATION_FAULT phase={:?} domain={:?} request_id={}",
                phase, spec.domain, request_id
            );
        }
        (FaultTarget::Maintenance { graph, ordinal }, BatchKind::Maintenance) => {
            if graph
                .as_deref()
                .is_some_and(|armed_graph| armed_graph != scope_name(batch))
            {
                return Ok(());
            }
            let seen = MAINTENANCE_SEEN.fetch_add(1, Ordering::SeqCst) + 1;
            // Armed processes only: the certification log names every candidate, so
            // an ordinal is chosen from what the engine did rather than guessed.
            eprintln!(
                "MEDULLA_CERTIFICATION_FAULT_CANDIDATE phase={:?} domain={:?} scope={} ordinal={}",
                phase,
                spec.domain,
                scope_name(batch),
                seen
            );
            if seen != *ordinal {
                return Ok(());
            }
            eprintln!(
                "MEDULLA_CERTIFICATION_FAULT phase={:?} domain={:?} maintenance_ordinal={}",
                phase, spec.domain, ordinal
            );
        }
        _ => return Ok(()),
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
    fn a_fault_names_an_operation_by_request_and_a_maintenance_write_by_graph_and_ordinal() {
        let operation = spec(r#"{"batch_kind":"operation","request_id":3}"#).unwrap();
        assert!(operation.is_well_formed());
        let maintenance =
            spec(r#"{"batch_kind":"maintenance","graph":"bootstrap","ordinal":1}"#).unwrap();
        assert!(maintenance.is_well_formed());
        let any_graph = spec(r#"{"batch_kind":"maintenance","ordinal":2}"#).unwrap();
        assert!(any_graph.is_well_formed());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R882
    #[test]
    fn a_fault_with_an_unknown_kind_zero_number_or_old_schema_is_refused() {
        assert!(spec(r#"{"batch_kind":"saga","ordinal":1}"#).is_err());
        assert!(!spec(r#"{"batch_kind":"operation","request_id":0}"#)
            .unwrap()
            .is_well_formed());
        assert!(!spec(r#"{"batch_kind":"maintenance","ordinal":0}"#)
            .unwrap()
            .is_well_formed());
        let old = serde_json::from_str::<CertificationFaultSpec>(&format!(
            r#"{{"schema_version":1,"nonce":"{NONCE}","request_id":3,"domain":"kv_store","phase":"before_rows"}}"#
        ));
        assert!(old.is_err());
    }
}
