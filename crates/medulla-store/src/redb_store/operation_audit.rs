//! Operation audit: a tenant-scoped, idempotent reservation of one governed
//! effect, and the terminal outcome linked to it.
//!
//! A caller reserves BEFORE the effect (`status = "reserved"`) and closes the
//! reservation afterwards with the effect's outcome. Both are entries of the
//! graph's tamper-evident `audit_chain`; `audit_requests` holds one row per
//! phase, keyed by a digest of the request identity, so a retry of either
//! phase returns the original receipt instead of appending twice.
//!
//! A reservation whose outcome never arrived -- the caller or the engine
//! stopped between the two -- stays durable and stays pending. Nothing closes it
//! on the caller's behalf, because only the caller knows what the effect did.
//! Reconciliation is the caller presenting the same request identity again:
//! replaying the reservation reports that no outcome is linked yet
//! ([`AuditAppendReceipt::outcome_seq`] is absent), and appending the outcome
//! then links it to the original reservation exactly once.
//!
//! Every refusal happens before any row is written, and each has a declared
//! code a caller can match on.
//!
//! [`AuditAppendReceipt::outcome_seq`]: crate::protocol::AuditAppendReceipt

use super::audit::{append_audit_entry_with_line, fresh_attempt_id, verify_audit, AuditTailCache};
use super::audit_status::{AuditStatus, AUDIT_FIELDS_INVALID};
use super::shard::{DrainCommit, ScopeKind, Shard, ShardWrite};
use super::{AUDIT, AUDIT_REQUESTS};
use medulla_kernel::audit::Hash;
use medulla_storage::ScopedOwnerTableMut;
use sha2::{Digest, Sha256};

/// Refused: the request declares no audit class.
pub const AUDIT_CLASS_REQUIRED: &str = "AUDIT_CLASS_REQUIRED";
/// Refused: the request declares an audit class this engine does not define.
pub const AUDIT_CLASS_UNKNOWN: &str = "AUDIT_CLASS_UNKNOWN";
/// Refused: no durable audit writer answered the append.
pub const AUDIT_WRITER_UNAVAILABLE: &str = "AUDIT_WRITER_UNAVAILABLE";
/// Refused: an outcome was presented for a request that never reserved.
pub const AUDIT_RESERVATION_REQUIRED: &str = "AUDIT_RESERVATION_REQUIRED";
/// Refused: an outcome's request context differs from its reservation's.
pub const AUDIT_RESERVATION_MISMATCH: &str = "AUDIT_RESERVATION_MISMATCH";
/// Refused: the request identity was already used with different content.
pub const AUDIT_IDEMPOTENCY_CONFLICT: &str = "AUDIT_IDEMPOTENCY_CONFLICT";
/// Refused: the request's fields are not privacy-safe (status text, evidence
/// bounds, delegation IRIs). The store layer refuses with the human sentence
/// [`AUDIT_FIELDS_INVALID`](super::audit_status::AUDIT_FIELDS_INVALID); on the
/// wire the refusal carries this declared code with that sentence as its
/// detail (MEDULLA-DURABLE-KERNEL-R031.3: an out-of-bounds evidence map
/// refuses `AUDIT_FIELDS_INVALID`).
pub const AUDIT_FIELDS_INVALID_CODE: &str = "AUDIT_FIELDS_INVALID";

/// The declared refusal for an append no durable writer answered, with its
/// cause. The caller is never told the event was appended.
pub fn audit_writer_unavailable(cause: impl std::fmt::Display) -> String {
    format!("{AUDIT_WRITER_UNAVAILABLE}: {cause}")
}

/// The wire shape of an audit refusal: the privacy-safe-fields sentence is
/// the detail of the declared code `AUDIT_FIELDS_INVALID`, never free text on
/// the wire (an uncoded refusal collapses to an opaque INTERNAL); a bare
/// declared code or `CODE: detail` passes through unchanged.
pub fn audit_error_on_wire(error: String) -> String {
    if error == AUDIT_FIELDS_INVALID {
        format!("{AUDIT_FIELDS_INVALID_CODE}: {error}")
    } else {
        error
    }
}

/// The scope that holds one tenant's read-audit chain for one graph
/// (MEDULLA-IDENTITY-R023.5): the durable key of the logical name
/// `read-audit:<tenant>/<graph key>`.
///
/// A read-audit line is never a graph mutation: appending it in the graph's
/// own mutation scope would advance the graph's version on every read, and the
/// reader's next write, whose version claim came from that read, would meet
/// `STALE_VERSION`. The chain therefore lives in a scope of its own, with its
/// own sequence and version. Graph creation refuses the
/// [`medulla_types_contract::contract::READ_AUDIT_CHAIN_PREFIX`] prefix, so no graph's
/// durable key is this one.
pub fn read_audit_chain_scope(tenant: &str, graph_fname: &str) -> ReadAuditChain {
    ReadAuditChain(super::sanitize(&format!(
        "{}{tenant}/{graph_fname}",
        medulla_types_contract::contract::READ_AUDIT_CHAIN_PREFIX
    )))
}

/// The durable key of a read-audit chain. Only [`read_audit_chain_scope`] makes one: the key of a
/// long name is a digest, so the key itself does not tell that it names a chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadAuditChain(String);

impl ReadAuditChain {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_key(self) -> String {
        self.0
    }
}

/// Where an audit event goes: to the chain of a graph, in the scope of that graph, or to a
/// read-audit chain, which has a scope of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditScope {
    key: String,
    kind: ScopeKind,
}

impl AuditScope {
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl From<&str> for AuditScope {
    fn from(graph_fname: &str) -> Self {
        Self {
            key: graph_fname.to_string(),
            kind: ScopeKind::Graph,
        }
    }
}

impl From<&String> for AuditScope {
    fn from(graph_fname: &String) -> Self {
        Self::from(graph_fname.as_str())
    }
}

impl From<&ReadAuditChain> for AuditScope {
    fn from(chain: &ReadAuditChain) -> Self {
        Self {
            key: chain.0.clone(),
            kind: ScopeKind::Record,
        }
    }
}

/// The audit classes an operation may declare.
const AUDIT_CLASSES: [&str; 4] = [
    "event",
    "identity_chain",
    "scope_exceeds_policy",
    OPERATOR_AUDIT_CLASS,
];
/// The operator-only audit class (ARBORA-OPS-R052.5): a record such as a withheld count that the
/// tenant's own audit reads never return. Only `AuditList`, under `audit:operator`, lists it.
pub const OPERATOR_AUDIT_CLASS: &str = "operator";

/// The fields of one chain line, in order: `OP_AUDIT`, `v1`, tenant, principal, op, surface,
/// params digest, status, request id and class.
fn line_field(line: &str, index: usize, name: &str) -> Option<String> {
    line.split('|')
        .nth(index)
        .and_then(|field| field.strip_prefix(name))
        .map(str::to_string)
}

/// Whether the chain line is an operator-class record.
fn is_operator_line(line: &str) -> bool {
    line_field(line, 9, "class=").as_deref() == Some(OPERATOR_AUDIT_CLASS)
}
/// How a caller spells "this operation declares no audit class".
const NO_AUDIT_CLASS: &str = "none";

const RESERVE_PHASE: &str = "reserve";
const OUTCOME_PHASE: &str = "outcome";

type RequestIndex<'w> = ScopedOwnerTableMut<'w, (&'static str, &'static str), &'static [u8]>;
type AuditChain<'w> = ScopedOwnerTableMut<'w, (&'static str, u64), &'static [u8]>;

/// Validated, privacy-safe fields for a served operation outcome. Tenant and
/// principal are derived from the verified carrier, not from method params.
#[derive(Clone, Debug)]
pub struct OperationAuditEvent {
    pub tenant: String,
    pub principal: String,
    pub op: String,
    pub surface: String,
    pub params_sha256: String,
    pub status: AuditStatus,
    pub request_id: String,
    pub audit_class: String,
    /// IRI of the first plan tool outside the bound, on the audit event of a
    /// `SCOPE_EXCEEDS_POLICY` refusal (MEDULLA-IDENTITY-R008.5); absent on
    /// every other event.
    pub subject_iri: Option<String>,
    /// IRI of the stored bound the plan was checked against (R008.5); absent
    /// on every event that is not a scope refusal.
    pub policy_iri: Option<String>,
    /// Caller-supplied identifiers and counts kept in the chain entry. Empty
    /// on every event that does not carry evidence; bounded by
    /// [`EVIDENCE_MAX_KEYS`] and [`EVIDENCE_FIELD_MAX`].
    pub evidence: std::collections::BTreeMap<String, String>,
}

fn token(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-/".contains(&b))
}

const TENANT_MAX: usize = 128;
const PRINCIPAL_MAX: usize = 256;

/// The name of a tenant in an audit line: the tenant id, or its scope when the id is no bounded
/// token (MEDULLA-IDENTITY-R610.5).
fn tenant_name(tenant: &str) -> String {
    if token(tenant, TENANT_MAX) {
        tenant.to_string()
    } else {
        medulla_types::tenant_identity::tenant_scope_of(tenant)
    }
}

/// The name of a principal in an audit line: the principal, or its persistence id when it is no
/// bounded token. An identity provider may name a person by a mail address.
fn principal_name(principal: &str) -> String {
    if token(principal, PRINCIPAL_MAX) {
        principal.to_string()
    } else {
        format!(
            "principal:sha256:{}",
            hex::encode(Sha256::digest(principal.as_bytes()))
        )
    }
}

/// The operation, the surface and the class of the event that stands for one the store refuses.
const REPLACED_OP: &str = "audit_line_replaced";
const REPLACED_SURFACE: &str = "engine";
const REPLACED_CLASS: &str = "event";

/// The code of a refusal that the event itself causes, so that the same event is refused at
/// each try; `None` for a refusal of the store or of its writer.
pub fn audit_refusal_of_event(error: &str) -> Option<&'static str> {
    if error == AUDIT_FIELDS_INVALID {
        return Some(AUDIT_FIELDS_INVALID_CODE);
    }
    [
        AUDIT_CLASS_REQUIRED,
        AUDIT_CLASS_UNKNOWN,
        AUDIT_RESERVATION_REQUIRED,
        AUDIT_RESERVATION_MISMATCH,
        AUDIT_IDEMPOTENCY_CONFLICT,
    ]
    .into_iter()
    .find(|code| *code == error)
}

/// The bound of the optional audit-IRI fields (MEDULLA-IDENTITY-R008.5):
/// absent, or 1 to 2048 bytes with no ASCII control character and no
/// whitespace. Anything else is not a privacy-safe audit field.
const IRI_FIELD_MAX: usize = 2048;

/// The bound of the optional `evidence` map: at most this many keys.
pub const EVIDENCE_MAX_KEYS: usize = 16;
/// The bound of one evidence key or value, in bytes.
pub const EVIDENCE_FIELD_MAX: usize = 256;
/// The evidence only a finished call knows: what the screen, the redaction and the hooks
/// did to its answer. An outcome may add these keys to its reservation, and no other.
pub const OUTCOME_EVIDENCE_KEYS: [&str; 5] = [
    "finding_classes",
    "hooks",
    "redaction_count",
    "rule_ids",
    "screen_verdict",
];

/// Evidence is a privacy-safe map of identifiers and counts: every key a
/// bounded token, every value bounded with no control character and none of
/// the chain-line separators (`|`, `;`).
fn bounded_evidence(evidence: &std::collections::BTreeMap<String, String>) -> bool {
    evidence.len() <= EVIDENCE_MAX_KEYS
        && evidence.iter().all(|(key, value)| {
            token(key, EVIDENCE_FIELD_MAX)
                && value.len() <= EVIDENCE_FIELD_MAX
                && !value
                    .bytes()
                    .any(|b| b < 0x20 || b == 0x7f || b == b'|' || b == b';')
        })
}

/// The deterministic chain rendering of the evidence map: keys in sorted
/// order, `key=value` pairs joined by `;`.
fn evidence_text(evidence: &std::collections::BTreeMap<String, String>) -> String {
    evidence
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(";")
}

fn bounded_iri(value: &Option<String>) -> bool {
    match value {
        None => true,
        Some(iri) => {
            (1..=IRI_FIELD_MAX).contains(&iri.len()) && !iri.bytes().any(|b| b <= 0x20 || b == 0x7f)
        }
    }
}

impl OperationAuditEvent {
    /// The event with its tenant and its principal as an audit line names them.
    pub fn named(&self) -> Self {
        Self {
            tenant: tenant_name(&self.tenant),
            principal: principal_name(&self.principal),
            ..self.clone()
        }
    }

    /// The reservation and the outcome that take the place of this event in its chain, after the
    /// store refused it with `code`: who and when, the operation, its status, the digest of the
    /// line and the code (MEDULLA-IDENTITY-R610.5). Every field is bounded, so the store takes
    /// them. The same event, code and time give the same pair.
    pub fn replacement(&self, code: &str, at_unix_ms: u64) -> [Self; 2] {
        let named = self.named();
        let digest = hex::encode(Sha256::digest(named.line(None).as_bytes()));
        let op = if token(&self.op, EVIDENCE_FIELD_MAX) {
            self.op.clone()
        } else {
            format!("sha256:{}", hex::encode(Sha256::digest(&self.op)))
        };
        let evidence = [
            ("at_unix_ms", at_unix_ms.to_string()),
            ("op", op),
            ("reason", code.to_string()),
            ("status", self.status.as_str().to_string()),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_string(), value))
        .collect();
        let outcome = Self {
            tenant: named.tenant,
            principal: named.principal,
            op: REPLACED_OP.to_string(),
            surface: REPLACED_SURFACE.to_string(),
            request_id: hex::encode(Sha256::digest(format!("{digest}\0{at_unix_ms}"))),
            params_sha256: digest,
            status: AuditStatus::settled(super::audit_machine::AuditEvent::Fail),
            audit_class: REPLACED_CLASS.to_string(),
            subject_iri: None,
            policy_iri: None,
            evidence,
        };
        let reservation = Self {
            status: super::audit_machine::AUDIT_MACHINE.initial,
            ..outcome.clone()
        };
        [reservation, outcome]
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_class()?;
        if !token(&self.tenant, TENANT_MAX)
            || !token(&self.principal, PRINCIPAL_MAX)
            || !token(&self.op, 128)
            || !token(&self.surface, 32)
            || !token(&self.request_id, 128)
            || !bounded_iri(&self.subject_iri)
            || !bounded_iri(&self.policy_iri)
            || !bounded_evidence(&self.evidence)
            || self.params_sha256.len() != 64
            || !self.params_sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(AUDIT_FIELDS_INVALID.to_string());
        }
        Ok(())
    }

    /// An absent class and the explicit "no class" spelling are the same
    /// refusal: an effect with no declared audit class is not audited at all.
    fn validate_class(&self) -> Result<(), String> {
        match self.audit_class.as_str() {
            "" | NO_AUDIT_CLASS => Err(AUDIT_CLASS_REQUIRED.to_string()),
            class if AUDIT_CLASSES.contains(&class) => Ok(()),
            _ => Err(AUDIT_CLASS_UNKNOWN.to_string()),
        }
    }

    fn is_reservation(&self) -> bool {
        self.status.is_reservation()
    }

    fn phase(&self) -> &'static str {
        if self.is_reservation() {
            RESERVE_PHASE
        } else {
            OUTCOME_PHASE
        }
    }

    /// The idempotency key of one phase of this request.
    fn request_key(&self, phase: &str) -> String {
        hex::encode(Sha256::digest(format!(
            "{}\0{}\0{}\0{}\0{phase}",
            self.tenant, self.principal, self.request_id, self.op
        )))
    }

    /// The outcome evidence this event adds to a reservation, in sorted order.
    fn added_keys(&self, reserved_keys: &[String]) -> Vec<&str> {
        self.evidence
            .keys()
            .map(String::as_str)
            .filter(|key| OUTCOME_EVIDENCE_KEYS.contains(key))
            .filter(|key| !reserved_keys.iter().any(|reserved| reserved == key))
            .collect()
    }

    /// The event as its reservation must have seen it: without the outcome evidence it
    /// adds. Any other key stays, so an outcome that adds one does not match.
    fn as_reserved(&self, reserved_keys: &[String]) -> Self {
        let mut reserved = self.clone();
        for key in self.added_keys(reserved_keys) {
            reserved.evidence.remove(key);
        }
        reserved
    }

    /// Everything an outcome must share with its reservation. Evidence enters only when
    /// there is some, so a reservation a release without evidence left open still closes.
    fn context_fingerprint(&self) -> Hash {
        let evidence = if self.evidence.is_empty() {
            String::new()
        } else {
            format!("\0{}", evidence_text(&self.evidence))
        };
        Sha256::digest(format!(
            "{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}{evidence}",
            self.tenant,
            self.principal,
            self.request_id,
            self.op,
            self.surface,
            self.params_sha256,
            self.audit_class,
            self.subject_iri.as_deref().unwrap_or(""),
            self.policy_iri.as_deref().unwrap_or(""),
        ))
        .into()
    }

    /// The chain line. An outcome names the sequence of the reservation it
    /// closes, so the link is part of the tamper-evident entry itself. It also
    /// names the evidence keys that were added after the call.
    fn line(&self, reservation: Option<&AuditRequestRecord>) -> String {
        let link = reservation.map_or_else(String::new, |reserved| {
            let added = self.added_keys(&reserved.evidence_keys);
            let added = if added.is_empty() {
                String::new()
            } else {
                format!("|evidence_added={}", added.join(","))
            };
            format!("{added}|reservation={}", reserved.seq)
        });
        let subject = self
            .subject_iri
            .as_deref()
            .map_or_else(String::new, |iri| format!("|subject_iri={iri}"));
        let policy = self
            .policy_iri
            .as_deref()
            .map_or_else(String::new, |iri| format!("|policy_iri={iri}"));
        let evidence = if self.evidence.is_empty() {
            String::new()
        } else {
            format!("|evidence={}", evidence_text(&self.evidence))
        };
        format!(
            "OP_AUDIT|v1|tenant={}|principal={}|op={}|surface={}|params_sha256={}|status={}|request_id={}|class={}{subject}{policy}{evidence}{link}",
            self.tenant,
            self.principal,
            self.op,
            self.surface,
            self.params_sha256,
            self.status.as_str(),
            self.request_id,
            self.audit_class,
        )
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct AuditRequestRecord {
    fingerprint: Hash,
    context_fingerprint: Hash,
    seq: u64,
    entry_hash: Hash,
    /// The evidence keys of the event. An outcome repeats those of its reservation with
    /// the same values. A record of a release without evidence has none.
    #[serde(default)]
    evidence_keys: Vec<String>,
}

/// What one append resolved to, before it is durable.
struct Applied {
    record: AuditRequestRecord,
    replayed: bool,
    reservation_seq: u64,
    outcome_seq: Option<u64>,
}

/// One graph's audit chain and request index inside one admitted write.
struct AppendScope<'a, 'w> {
    graph: &'a str,
    requests: RequestIndex<'w>,
    audit: AuditChain<'w>,
    tail: &'a mut AuditTailCache,
}

impl AppendScope<'_, '_> {
    fn record(&self, key: &str) -> Result<Option<AuditRequestRecord>, String> {
        self.requests
            .get((self.graph, key))?
            .map(|row| rmp_serde::from_slice(row.value()).map_err(|e| e.to_string()))
            .transpose()
    }

    /// Append `line` under `key` unless that key already holds it: an exact
    /// retry returns the stored record, different content under the key fails.
    fn append_once(
        &mut self,
        key: &str,
        event: &OperationAuditEvent,
        line: &str,
    ) -> Result<(AuditRequestRecord, bool), String> {
        let fingerprint: Hash = Sha256::digest(line.as_bytes()).into();
        if let Some(existing) = self.record(key)? {
            if existing.fingerprint != fingerprint {
                return Err(AUDIT_IDEMPOTENCY_CONFLICT.to_string());
            }
            return Ok((existing, true));
        }
        let (seq, entry_hash) =
            append_audit_entry_with_line(&mut self.audit, self.tail, self.graph, line.as_bytes())?;
        let record = AuditRequestRecord {
            fingerprint,
            context_fingerprint: event.context_fingerprint(),
            seq,
            entry_hash,
            evidence_keys: event.evidence.keys().cloned().collect(),
        };
        let encoded = rmp_serde::to_vec_named(&record).map_err(|e| e.to_string())?;
        self.requests
            .insert((self.graph, key), encoded.as_slice())?;
        Ok((record, false))
    }

    /// Reserve, or replay the reservation and report whether an outcome has
    /// been linked to it since.
    fn reserve(&mut self, event: &OperationAuditEvent) -> Result<Applied, String> {
        let outcome_seq = self
            .record(&event.request_key(OUTCOME_PHASE))?
            .map(|outcome| outcome.seq);
        let (record, replayed) =
            self.append_once(&event.request_key(RESERVE_PHASE), event, &event.line(None))?;
        Ok(Applied {
            reservation_seq: record.seq,
            outcome_seq,
            record,
            replayed,
        })
    }

    /// Link the terminal outcome to its reservation, which must exist and
    /// must have been made for the same request context. The outcome may add
    /// [`OUTCOME_EVIDENCE_KEYS`]; it never changes or drops what was reserved.
    fn close(&mut self, event: &OperationAuditEvent) -> Result<Applied, String> {
        let reservation = self
            .record(&event.request_key(RESERVE_PHASE))?
            .ok_or_else(|| AUDIT_RESERVATION_REQUIRED.to_string())?;
        let context = event.as_reserved(&reservation.evidence_keys);
        if reservation.context_fingerprint != context.context_fingerprint() {
            return Err(AUDIT_RESERVATION_MISMATCH.to_string());
        }
        let (record, replayed) = self.append_once(
            &event.request_key(OUTCOME_PHASE),
            event,
            &event.line(Some(&reservation)),
        )?;
        Ok(Applied {
            reservation_seq: reservation.seq,
            outcome_seq: Some(record.seq),
            record,
            replayed,
        })
    }
}

fn apply_event(
    write: &ShardWrite<'_>,
    tail: &mut AuditTailCache,
    graph: &str,
    event: &OperationAuditEvent,
) -> Result<Applied, String> {
    let member = write.graph(graph)?;
    let mut scope = AppendScope {
        graph,
        requests: member.open_scoped_table(AUDIT_REQUESTS)?,
        audit: member.open_scoped_table(AUDIT)?,
        tail,
    };
    if event.is_reservation() {
        scope.reserve(event)
    } else {
        scope.close(event)
    }
}

/// Append the event and its replay index in one admitted graph group. A retry
/// with the same request identity and payload returns its original receipt;
/// changed payload under that identity fails closed. The line names a tenant or a principal
/// that is no bounded token by its digest.
pub fn operation_audit_append(
    shard: &Shard,
    tail: &mut AuditTailCache,
    scope: impl Into<AuditScope>,
    event: &OperationAuditEvent,
) -> Result<
    medulla_protocol_types_result_contract::result_contract::security::AuditAppendReceipt,
    String,
> {
    let event = &event.named();
    event.validate()?;
    let AuditScope { key, kind } = scope.into();
    let graph = key.as_str();
    let mut staged_tail = tail.clone();
    let members = shard.graph_members(&[graph])?;
    // Unique per ATTEMPT (see `fresh_attempt_id`): `admit_maintenance`
    // resolves a repeated batch id to a REPLAY and skips the write entirely, so
    // a content-derived id would make the SECOND call of a genuine duplicate
    // request never reach the `audit_requests` idempotency check, which is
    // this function's own, more precise idempotency.
    let op_id = fresh_attempt_id(&format!(
        "operation_audit/{}",
        event.request_key(event.phase())
    ));
    let (group, batches) = shard.admit_maintenance(&members, &op_id)?;
    let write = ShardWrite::open(shard, &group, &members, &batches)?;
    let applied = apply_event(&write, &mut staged_tail, graph, event);
    let applied = match (applied, write.finish()) {
        (Ok(applied), Ok(())) => applied,
        (Err(error), _) | (_, Err(error)) => {
            shard.mutations().abort_group(group)?;
            return Err(error);
        }
    };
    shard.commit_drain_with(group, &batches, 0, DrainCommit::of(kind))?;
    *tail = staged_tail;
    Ok(
        medulla_protocol_types_result_contract::result_contract::security::AuditAppendReceipt {
            graph: graph.to_string(),
            seq: applied.record.seq,
            entry_sha256: hex::encode(applied.record.entry_hash),
            replayed: applied.replayed,
            reservation_seq: applied.reservation_seq,
            outcome_seq: applied.outcome_seq,
        },
    )
}

/// One page of the operation-audit records of `verified_tenant`, ascending by sequence
/// (MEDULLA-IDENTITY-R023.14). `op` keeps only that operation's records, matched on the
/// decoded `op=` field of the line and never on a substring, so an evidence value cannot
/// forge a match. The page stops at `limit` records and names the sequence to resume after.
pub fn operation_audit_list(
    shard: &Shard,
    graph: &str,
    verified_tenant: &str,
    op: Option<&str>,
    request_id: Option<&str>,
    after_seq: Option<u64>,
    limit: usize,
) -> Result<medulla_protocol_types_result_contract::result_contract::security::AuditListPage, String>
{
    use medulla_protocol_types_result_contract::result_contract::security::{
        AuditListPage, AuditListRecord,
    };
    let handle = shard.graph(graph)?;
    let read = shard.read(&handle)?;
    let audit = read.scoped_owner_table(AUDIT)?;
    let prefix = format!("OP_AUDIT|v1|tenant={}|", tenant_name(verified_tenant));
    let op_field = op.map(|name| format!("op={name}"));
    let request_field = request_id.map(|id| format!("request_id={id}"));
    let mut records: Vec<AuditListRecord> = Vec::new();
    let mut next_after_seq = None;
    for row in audit.scope_rows()? {
        let (key, value) = row?;
        let seq = key.value().1;
        if after_seq.is_some_and(|after| seq <= after) {
            continue;
        }
        let Some((_, hash, line)) = medulla_kernel::audit::decode_entry(value.value()) else {
            continue;
        };
        let Ok(line) = std::str::from_utf8(line) else {
            continue;
        };
        if !line.starts_with(&prefix) {
            continue;
        }
        // Fields: OP_AUDIT, v1, tenant, principal, op, ...
        if op_field
            .as_deref()
            .is_some_and(|wanted| line.split('|').nth(4) != Some(wanted))
        {
            continue;
        }
        if request_field
            .as_deref()
            .is_some_and(|wanted| line.split('|').nth(8) != Some(wanted))
        {
            continue;
        }
        if records.len() >= limit {
            next_after_seq = records.last().map(|record| record.seq);
            break;
        }
        records.push(AuditListRecord {
            seq,
            entry_sha256: hex::encode(hash),
            event_line: line.to_string(),
        });
    }
    Ok(AuditListPage {
        graph: graph.to_string(),
        records,
        next_after_seq,
    })
}

/// Fetch one operation event and verify the entire graph chain before giving
/// the caller a proof status. This is an operator read, so the O(history)
/// verification is explicit; appends remain O(log history) on a cold tail.
pub fn operation_audit_read(
    shard: &Shard,
    graph: &str,
    verified_tenant: &str,
    seq: u64,
) -> Result<
    medulla_protocol_types_result_contract::result_contract::security::AuditEventProof,
    String,
> {
    let handle = shard.graph(graph)?;
    let read = shard.read(&handle)?;
    let audit = read.scoped_owner_table(AUDIT)?;
    let entry = audit
        .get((graph, seq))?
        .ok_or_else(|| "AUDIT_EVENT_NOT_FOUND".to_string())?;
    let (previous, hash, line) = medulla_kernel::audit::decode_entry(entry.value())
        .ok_or_else(|| "AUDIT_EVENT_CORRUPT".to_string())?;
    let event_line = std::str::from_utf8(line).map_err(|_| "AUDIT_EVENT_CORRUPT")?;
    // An operator-class record is never returned to the tenant's own audit read.
    if !event_line.starts_with(&format!(
        "OP_AUDIT|v1|tenant={}|",
        tenant_name(verified_tenant)
    )) || is_operator_line(event_line)
    {
        return Err("AUDIT_EVENT_NOT_FOUND".to_string());
    }
    let proof =
        medulla_protocol_types_result_contract::result_contract::security::AuditEventProof {
            graph: graph.to_string(),
            seq,
            entry_sha256: hex::encode(hash),
            previous_sha256: hex::encode(previous),
            event_line: event_line.to_string(),
            chain_verified: false,
            chain_entries: 0,
        };
    drop(entry);
    drop(audit);
    drop(read);
    let report = verify_audit(shard, graph)?;
    Ok(
        medulla_protocol_types_result_contract::result_contract::security::AuditEventProof {
            chain_verified: report.ok,
            chain_entries: report.entries,
            ..proof
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the event holds, its replacement is one the store takes.
    // spec: MEDULLA-IDENTITY-R610.5
    #[test]
    fn a_replacement_is_bounded_and_names_what_it_replaces() {
        let odd = OperationAuditEvent {
            tenant: "Müller & Co|x".into(),
            principal: "jo@example.org".into(),
            op: "read a|b".repeat(100),
            surface: String::new(),
            params_sha256: "no digest".into(),
            status: AuditStatus::Ok,
            request_id: "r 1".into(),
            audit_class: "other".into(),
            subject_iri: Some("a b".into()),
            policy_iri: Some("\n".into()),
            evidence: [("k|".to_string(), "v;".repeat(300))].into(),
        };
        assert!(odd.named().validate().is_err());
        let [reservation, outcome] = odd.replacement(AUDIT_CLASS_UNKNOWN, 7);
        for event in [&reservation, &outcome] {
            assert_eq!(event.validate(), Ok(()));
            assert_eq!(event.evidence["reason"], AUDIT_CLASS_UNKNOWN);
            assert_eq!(event.evidence["at_unix_ms"], "7");
            assert_eq!(event.evidence["status"], "ok");
            assert_eq!(event.principal, principal_name("jo@example.org"));
        }
        assert!(reservation.is_reservation() && !outcome.is_reservation());
        assert_eq!(
            outcome.as_reserved(&[]).context_fingerprint(),
            reservation.context_fingerprint()
        );
        let long = OperationAuditEvent {
            op: "x".repeat(200),
            tenant: "t".into(),
            ..odd
        };
        let [first, _] = long.replacement(AUDIT_FIELDS_INVALID_CODE, 7);
        assert_eq!((first.validate(), first.tenant.as_str()), (Ok(()), "t"));
        assert_eq!(first.evidence["op"], "x".repeat(200));
    }

    // spec: MEDULLA-IDENTITY-R610.5
    #[test]
    fn a_refusal_of_the_store_is_none_of_the_event() {
        for error in [AUDIT_FIELDS_INVALID, AUDIT_CLASS_UNKNOWN] {
            assert!(audit_refusal_of_event(error).is_some(), "{error}");
        }
        for error in ["STORAGE_FAULT_LATCHED: x", AUDIT_WRITER_UNAVAILABLE] {
            assert_eq!(audit_refusal_of_event(error), None);
        }
    }

    /// The request record of 3.3.3 to 3.3.5: four fields and no evidence keys.
    #[derive(serde::Serialize)]
    struct ReleasedRecord {
        fingerprint: Hash,
        context_fingerprint: Hash,
        seq: u64,
        entry_hash: Hash,
    }

    // spec: MEDULLA-DURABLE-KERNEL-R031.3
    #[test]
    fn a_reservation_a_released_engine_left_open_matches_an_outcome_with_evidence() {
        // The context hash as those releases computed it: nine fields, no evidence.
        let digest = "a".repeat(64);
        let context = Sha256::digest(format!(
            "t\0svc:caller\0request-old\0graph.nodes.write\0http\0{digest}\0event\0\0"
        ));
        let released = rmp_serde::to_vec_named(&ReleasedRecord {
            fingerprint: [1; 32],
            context_fingerprint: context.into(),
            seq: 7,
            entry_hash: [2; 32],
        })
        .unwrap();
        let reservation: AuditRequestRecord = rmp_serde::from_slice(&released).unwrap();
        assert!(reservation.evidence_keys.is_empty());

        let outcome = OperationAuditEvent {
            tenant: "t".into(),
            principal: "svc:caller".into(),
            op: "graph.nodes.write".into(),
            surface: "http".into(),
            params_sha256: digest,
            status: AuditStatus::Ok,
            request_id: "request-old".into(),
            audit_class: "event".into(),
            subject_iri: None,
            policy_iri: None,
            evidence: [("redaction_count".to_string(), "1".to_string())].into(),
        };
        let reserved = outcome.as_reserved(&reservation.evidence_keys);
        assert_eq!(
            reserved.context_fingerprint(),
            reservation.context_fingerprint
        );
        assert!(outcome.line(Some(&reservation)).ends_with(
            "|class=event|evidence=redaction_count=1|evidence_added=redaction_count|reservation=7"
        ));
    }
}
