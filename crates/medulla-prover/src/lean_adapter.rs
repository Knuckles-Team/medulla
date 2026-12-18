//! The lean-mcp client adapter for the prover-backend port
//! (MEDULLA-LEAN-JUSTIFICATION-R001).
//!
//! The engine never spawns the Lean toolchain — no elan, no `lean` or `lake`
//! process ever runs inside the engine. Check execution is the lean-mcp
//! connector's `lean_check` tool through the arbora door (CONN-LEAN-MCP-R001):
//! the adapter holds the connector workspace's check-target references only
//! (the project directory, the file and the declaration — the `lean_check`
//! arguments) and passes them through unchanged; artifact ownership stays
//! with the connector, which resolves the target and enforces its own
//! workspace boundary.
//!
//! Transport seam: the adapter executes checks through a [`LeanCheckTransport`]
//! port. The production transport ([`DoorTransport`]) POSTs the `lean_check`
//! call as JSON to the arbora-door endpoint configured by
//! `MEDULLA_LEAN_DOOR_URL` (the deployment's one door to the fleet; the
//! outbound-env precedent is `MEDULLA_OPENLINEAGE_URL`) and reads back the
//! connector's receipt. Unit tests inject a fake transport; the served tests
//! run a stub HTTP door returning canned receipts.
//!
//! Fail-closed mapping (R001/R004, R007 rule 6): with the pin variable
//! `MEDULLA_LEAN_TOOLCHAIN_PIN` absent the adapter refuses every check
//! `PROVER_UNAVAILABLE` without a door call; an absent or unreachable door
//! endpoint, the connector's toolchain refusals (`TOOLCHAIN_MISMATCH`,
//! `TOOLCHAIN_MISSING`) or a `CHECK_TIMEOUT` refuse `PROVER_UNAVAILABLE` and
//! the prior justification state is served unchanged; the receipt's
//! toolchain pin verifies as the SHA-256 of the trimmed `toolchain_version`
//! string equalling the configured pin, and a mismatch refuses
//! `PROVER_UNAVAILABLE`. The connector's tool-level refusals
//! (`DECLARATION_NEEDS_FILE`, `DECLARATION_INVALID`, `FILE_NOT_FOUND`,
//! `PROJECT_NOT_FOUND`, `PATH_OUTSIDE_WORKSPACE`, `TOO_MANY_DECLARATIONS`)
//! pass through as the connector's own typed errors — never prover refusal
//! codes and never results. A failing or `sorry` receipt is NOT a refusal:
//! it rides the check result as its receipt (R007 rule 5), and the proof
//! binds only from a passing, sorry-free receipt ([`crate::port::bind_proof`]).

use std::sync::Arc;
use std::time::Duration;

use medulla_types::proof::ProofReceipt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::port::{
    CheckFailure, CheckRequest, ConnectorRefusal, ProofCheck, ProverBackend, ProverRefusal,
    ProverRefusalCode,
};

/// The connector's toolchain refusals: the toolchain is absent or another
/// than the pinned one. Mapped to `PROVER_UNAVAILABLE` (R007 rule 6).
const TOOLCHAIN_REFUSALS: [&str; 2] = ["TOOLCHAIN_MISMATCH", "TOOLCHAIN_MISSING"];

/// The connector's timeout refusal: the run went past the connector's
/// `LEAN_TIMEOUT_S` cap and was killed. Mapped to `PROVER_UNAVAILABLE`
/// (R007 rule 6: the connector's time bound maps to the typed engine refusal;
/// the engine's own bound stays the `StepMeter`/`prover_max_steps`
/// orchestration discipline).
const CHECK_TIMEOUT_CODE: &str = "CHECK_TIMEOUT";

/// The connector's tool-level refusals: they pass through to the caller as
/// the connector's own typed errors — never prover refusal codes and never
/// results (R001, T-013 / US2 scenario 4).
const TOOL_LEVEL_REFUSALS: [&str; 6] = [
    "DECLARATION_NEEDS_FILE",
    "DECLARATION_INVALID",
    "FILE_NOT_FOUND",
    "PROJECT_NOT_FOUND",
    "PATH_OUTSIDE_WORKSPACE",
    "TOO_MANY_DECLARATIONS",
];

/// The `lean_check` call the transport carries to the door: the connector's
/// own argument names — the project directory, the file and the declaration,
/// and whether the build is requested. The engine always requests the build:
/// the axiom audit needs the built module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeanCheckCall {
    /// The connector workspace's project directory.
    pub project_dir: String,
    /// The file the check covers, relative to the project; empty for the
    /// whole project.
    pub file: String,
    /// The declaration the check covers; empty for every theorem the covered
    /// scope holds.
    pub declaration: String,
    /// Whether the build is requested (always `true` from the engine).
    pub build: bool,
}

/// The door's answer to one `lean_check` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeanCheckReply {
    /// The connector answered with its receipt — a pass, a failing verdict
    /// or a `sorry` marker are all receipts (R007 rule 5).
    Receipt(ProofReceipt),
    /// The connector refused the check: its own typed code and detail,
    /// verbatim. The toolchain group and `CHECK_TIMEOUT` map to
    /// `PROVER_UNAVAILABLE`; the tool-level group passes through (R001).
    Refusal {
        /// The connector's error code, verbatim.
        code: String,
        /// The connector's human-readable detail, when it carried one.
        detail: Option<String>,
    },
}

/// The transport seam (MEDULLA-LEAN-JUSTIFICATION-R001): one `lean_check`
/// call per check. `Err` is the transport's own failure — the door could not
/// be reached, answered a status carrying no typed refusal, or answered a
/// body the engine cannot parse; every such failure refuses
/// `PROVER_UNAVAILABLE` (R004: a backend crash, a transport failure or an
/// absent door fails closed).
pub trait LeanCheckTransport: Send + Sync {
    /// Carry one `lean_check` call to the door and read the answer back.
    fn lean_check(&self, call: &LeanCheckCall) -> Result<LeanCheckReply, String>;
}

/// The engine's dead-man switch on one door call: it exceeds the connector's
/// own `LEAN_TIMEOUT_S` cap (default 600 s) so the connector's `CHECK_TIMEOUT`
/// refusal reaches the engine and maps to `PROVER_UNAVAILABLE` before the
/// engine's transport bound fires — the time bounds stay at their layers
/// (R007 rule 6).
const DOOR_CALL_TIMEOUT: Duration = Duration::from_secs(900);

/// The production transport: POSTs the `lean_check` call as JSON to the
/// arbora-door endpoint and reads the answer back. The wire contract the
/// served tests pin: a 2xx answer carries the connector's seven-field
/// receipt JSON; a non-2xx answer carries the refusal as the connector's own
/// `CODE: detail` text (the `LeanRefusal` message shape). Any other outcome
/// is a transport failure.
pub struct DoorTransport {
    endpoint: String,
    agent: ureq::Agent,
}

impl DoorTransport {
    /// The production door transport for one arbora-door endpoint.
    pub fn new(endpoint: impl Into<String>) -> Self {
        let agent = ureq::Agent::config_builder()
            // The refusal envelope rides the response status; the transport
            // reads it back itself instead of ureq raising on 4xx/5xx.
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_global(Some(DOOR_CALL_TIMEOUT))
            .build()
            .new_agent();
        Self {
            endpoint: endpoint.into(),
            agent,
        }
    }
}

impl LeanCheckTransport for DoorTransport {
    fn lean_check(&self, call: &LeanCheckCall) -> Result<LeanCheckReply, String> {
        let body = serde_json::to_string(call)
            .map_err(|e| format!("the lean_check call could not be serialized: {e}"))?;
        let mut response = self
            .agent
            .post(&self.endpoint)
            .header("content-type", "application/json")
            .send(&body)
            .map_err(|e| format!("the door could not be reached: {e}"))?;
        let status = response.status().as_u16();
        // A read failure rides as an empty body: every branch below then
        // fails closed (an unparseable receipt, or a refusal without a
        // typed code — the transport's own failure).
        let text = response.body_mut().read_to_string().unwrap_or_default();
        let text = text.trim();
        if (200..300).contains(&status) {
            let receipt: ProofReceipt = serde_json::from_str(text).map_err(|e| {
                format!("the door answered with status {status} but no receipt: {e}")
            })?;
            return Ok(LeanCheckReply::Receipt(receipt));
        }
        // A non-2xx answer carries the connector's refusal as its own
        // "CODE: detail" text (the LeanRefusal message shape).
        match text.split_once(": ") {
            Some((code, detail)) if !code.is_empty() => Ok(LeanCheckReply::Refusal {
                code: code.to_string(),
                detail: Some(detail.to_string()),
            }),
            None if !text.is_empty() => Ok(LeanCheckReply::Refusal {
                code: text.to_string(),
                detail: None,
            }),
            _ => Err(format!(
                "the door refused the check without a typed code (status {status})"
            )),
        }
    }
}

/// The Lean 4 adapter — the ONE implementor of [`ProverBackend`]
/// (MEDULLA-LEAN-JUSTIFICATION-R001): a lean-mcp CLIENT adapter. The engine
/// never spawns the toolchain; every check is the connector's `lean_check`
/// through the door transport, and the receipt is the only thing the engine
/// sees.
pub struct LeanAdapter {
    /// The deployment toolchain pin: the lowercase-hex SHA-256 of the
    /// trimmed `lean --version` output (`MEDULLA_LEAN_TOOLCHAIN_PIN`). An
    /// operational control, not a stored field (R007): the adapter refuses
    /// every check while it is absent.
    toolchain_pin: String,
    /// The door transport. `None` when the deployment configured no door
    /// endpoint: every check refuses `PROVER_UNAVAILABLE` without a door
    /// call (R001).
    transport: Option<Arc<dyn LeanCheckTransport>>,
}

impl LeanAdapter {
    /// The production adapter: the pin from `MEDULLA_LEAN_TOOLCHAIN_PIN` and
    /// the door transport from `MEDULLA_LEAN_DOOR_URL`. With either variable
    /// absent the adapter refuses every check `PROVER_UNAVAILABLE` — the
    /// engine never proves without a pin or a door (fail closed, R001/D4).
    pub fn from_env() -> Self {
        let pin = std::env::var(crate::LEAN_TOOLCHAIN_PIN_ENV).unwrap_or_default();
        let transport = std::env::var(crate::LEAN_DOOR_URL_ENV)
            .ok()
            .filter(|url| !url.trim().is_empty())
            .map(|url| Arc::new(DoorTransport::new(url.trim())) as Arc<dyn LeanCheckTransport>);
        Self::new(pin, transport)
    }

    /// An adapter bound to an explicit pin and transport (deployment
    /// override; this is also how the bound tests run a known decidable
    /// claim through a fake transport without touching the host environment).
    pub fn new(
        toolchain_pin: impl Into<String>,
        transport: Option<Arc<dyn LeanCheckTransport>>,
    ) -> Self {
        Self {
            toolchain_pin: toolchain_pin.into(),
            transport,
        }
    }
}

impl ProverBackend for LeanAdapter {
    /// Check one formalized claim: one `lean_check` call through the door.
    /// The checks run in fail-closed order, each without a door call when
    /// its precondition is absent: the pin first, then the door endpoint
    /// (R001).
    fn check(&self, request: &CheckRequest) -> Result<ProofCheck, CheckFailure> {
        let pin = self.toolchain_pin.trim();
        if pin.is_empty() {
            return Err(CheckFailure::Refusal(ProverRefusal::with_detail(
                ProverRefusalCode::ProverUnavailable,
                "the toolchain pin is absent",
            )));
        }
        let Some(transport) = self.transport.as_ref() else {
            return Err(CheckFailure::Refusal(ProverRefusal::with_detail(
                ProverRefusalCode::ProverUnavailable,
                "the door endpoint is absent",
            )));
        };
        let call = LeanCheckCall {
            project_dir: request.check_target.project_dir.clone(),
            file: request.check_target.file.clone(),
            declaration: request.check_target.declaration.clone(),
            build: true,
        };
        match transport.lean_check(&call) {
            Err(detail) => Err(CheckFailure::Refusal(ProverRefusal::with_detail(
                ProverRefusalCode::ProverUnavailable,
                detail,
            ))),
            Ok(LeanCheckReply::Refusal { code, detail }) => {
                let refusal_text = match &detail {
                    Some(detail) => format!("{code}: {detail}"),
                    None => code.clone(),
                };
                if TOOLCHAIN_REFUSALS.contains(&code.as_str()) || code == CHECK_TIMEOUT_CODE {
                    // The connector's toolchain group and its timeout map to
                    // the typed engine refusal (R007 rule 6).
                    Err(CheckFailure::Refusal(ProverRefusal::with_detail(
                        ProverRefusalCode::ProverUnavailable,
                        format!("the connector refused the check: {refusal_text}"),
                    )))
                } else if TOOL_LEVEL_REFUSALS.contains(&code.as_str()) {
                    // The connector's own typed error passes through
                    // unchanged (R001/T-013) — never a prover code, never a
                    // result.
                    Err(CheckFailure::Connector(match detail {
                        Some(detail) => ConnectorRefusal::new(code, detail),
                        None => ConnectorRefusal::without_detail(code),
                    }))
                } else {
                    // A code outside the connector's published vocabulary
                    // cannot pass the wire gate unchanged; fail closed.
                    Err(CheckFailure::Refusal(ProverRefusal::with_detail(
                        ProverRefusalCode::ProverUnavailable,
                        format!(
                            "the connector refused the check with a code outside its published vocabulary: {refusal_text}"
                        ),
                    )))
                }
            }
            Ok(LeanCheckReply::Receipt(receipt)) => {
                // The receipt's toolchain pin verifies as the SHA-256 of the
                // trimmed toolchain_version string equalling the configured
                // pin (R001); a mismatch refuses PROVER_UNAVAILABLE.
                if !toolchain_version_digest(&receipt.toolchain_version).eq_ignore_ascii_case(pin) {
                    return Err(CheckFailure::Refusal(ProverRefusal::with_detail(
                        ProverRefusalCode::ProverUnavailable,
                        "the receipt's toolchain does not match the deployment pin",
                    )));
                }
                // A failing or sorry receipt is NOT a refusal: it rides the
                // result as its receipt (R007 rule 5); the proof binds only
                // from a passing, sorry-free receipt.
                Ok(ProofCheck {
                    theorem_digest: theorem_digest(&request.theorem_statement),
                    receipt: Some(receipt),
                })
            }
        }
    }
}

/// The lowercase-hex SHA-256 digest convention shared with the proof
/// receipts (`ProofReceipt::artifact_digest`: "SHA-256 of the checked
/// artifact: 64 lower-case hex characters") and the deployment pin.
fn digest_of(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// The lowercase-hex SHA-256 of the trimmed toolchain-version string: the
/// deployment pin convention (the SHA-256 of the `lean --version` output is
/// the pin, an operational control and not a stored field — R007) and the
/// pack payload's claimed toolchain digest convention (R005). One function,
/// one convention: the adapter's pin verification and the pack verification
/// both bind through it.
pub fn toolchain_version_digest(toolchain_version: &str) -> String {
    digest_of(toolchain_version.trim())
}

/// The theorem-statement digest a checked proof binds to (MEDULLA-
/// LEAN-JUSTIFICATION-R001): the lowercase-hex SHA-256 of the statement,
/// the same convention the proof receipts use. The statement is digested
/// engine-side and never re-typed by the backend (R002); the justification
/// pass computes it for the partial proof an exhausted budget returns (R004)
/// without a backend invocation — the digest is a pure function of the
/// statement, never a proof.
pub fn theorem_digest(theorem_statement: &str) -> String {
    digest_of(theorem_statement)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::port::{bind_proof, ProverRefusalCode as Code};
    use medulla_types::proof::{CheckTarget, ProofVerdict};
    use std::sync::Mutex;

    /// The SHA-256 of the stub door's canned receipt toolchain version
    /// (`Lean 4.0.0-test`).
    const STUB_VERSION_PIN: &str =
        "1511aab37e728b0c911083b592a1aef35e9cd146bd097a6545a358764cd37e46";
    /// The SHA-256 of the decidable statement `2 + 2 = 4`.
    const STATEMENT_DIGEST: &str =
        "e93dff0d1076b537cd1bd659d14bb77d5fd47db13204a227cb3cd66e81dd454c";

    /// The check target the tests carry: connector workspace references,
    /// passed through unchanged.
    fn target() -> CheckTarget {
        CheckTarget {
            project_dir: "/connector-workspace/lean".to_string(),
            file: "Arith.lean".to_string(),
            declaration: "arith_two_plus_two".to_string(),
        }
    }

    fn request() -> CheckRequest {
        CheckRequest {
            claim_id: "claim-1".to_string(),
            theorem_statement: "2 + 2 = 4".to_string(),
            check_target: target(),
            max_steps: 100,
        }
    }

    /// The connector's canned receipt for a passing check of `2 + 2 = 4`:
    /// the seven fields, the pinned checker vocabulary, the connector's real
    /// axioms.
    fn canned_receipt(verdict: ProofVerdict, has_sorry: bool) -> ProofReceipt {
        ProofReceipt {
            checker_id: "lean4".to_string(),
            toolchain_version: "Lean 4.0.0-test".to_string(),
            declaration: "arith_two_plus_two".to_string(),
            artifact_digest: "ab".repeat(32),
            axioms: vec!["propext".to_string(), "Classical.choice".to_string()],
            has_sorry,
            verdict,
            statement_digest: "cd".repeat(32),
            type_digest: "cd".repeat(32),
            toolchain_digest: "ef".repeat(32),
            checker_run_id: "run-1".to_string(),
        }
    }

    /// A fake transport: it answers with a queued reply and records every
    /// call, so a test can assert no door call was made (the fail-closed
    /// shapes refuse BEFORE the door).
    #[derive(Default)]
    struct FakeTransport {
        calls: Mutex<Vec<LeanCheckCall>>,
        reply: Mutex<Option<Result<LeanCheckReply, String>>>,
    }

    impl FakeTransport {
        fn new(reply: Result<LeanCheckReply, String>) -> Arc<Self> {
            let transport = Arc::new(Self::default());
            *transport.reply.lock().expect("reply lock") = Some(reply);
            transport
        }

        fn call_count(&self) -> usize {
            self.calls.lock().expect("calls lock").len()
        }
    }

    impl LeanCheckTransport for FakeTransport {
        fn lean_check(&self, call: &LeanCheckCall) -> Result<LeanCheckReply, String> {
            self.calls.lock().expect("calls lock").push(call.clone());
            self.reply
                .lock()
                .expect("reply lock")
                .take()
                .expect("a queued reply")
        }
    }

    fn receipt_reply(receipt: ProofReceipt) -> Result<LeanCheckReply, String> {
        Ok(LeanCheckReply::Receipt(receipt))
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R001
    // proves T-007: the absent pin and the absent door endpoint refuse every
    // check PROVER_UNAVAILABLE WITHOUT a door call — single checks and whole
    // batches alike (R001's fail-closed mapping; the engine never proves
    // without a pin or a door).
    #[test]
    fn missing_toolchain_refuses_unavailable() {
        // The pin absent: the refusal precedes any door call.
        let transport =
            FakeTransport::new(receipt_reply(canned_receipt(ProofVerdict::Pass, false)));
        let adapter = LeanAdapter::new("", Some(transport.clone()));
        let failure = adapter
            .check(&request())
            .expect_err("an absent pin refuses");
        assert!(matches!(failure, CheckFailure::Refusal(refusal)
            if refusal.code == Code::ProverUnavailable));
        assert_eq!(transport.call_count(), 0);

        // The batch refuses identically, request by request, still without a
        // door call.
        let results = adapter.check_batch(&[request(), request()]);
        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|result| matches!(
            result,
            Err(CheckFailure::Refusal(refusal))
                if refusal.code == Code::ProverUnavailable
        )));
        assert_eq!(transport.call_count(), 0);

        // The door endpoint absent: the refusal precedes any door call too.
        let unpinned_door =
            FakeTransport::new(receipt_reply(canned_receipt(ProofVerdict::Pass, false)));
        let no_door = LeanAdapter::new(STUB_VERSION_PIN, None);
        let failure = no_door
            .check(&request())
            .expect_err("an absent door endpoint refuses");
        assert!(matches!(failure, CheckFailure::Refusal(refusal)
            if refusal.code == Code::ProverUnavailable));
        assert_eq!(unpinned_door.call_count(), 0);
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R001
    // proves T-001's adapter half through a fake transport: a known decidable
    // claim checks through the door and returns the receipt-bound check
    // result — the statement digest is engine-computed, the receipt is the
    // connector's verbatim, and the check target passed through unchanged.
    #[test]
    fn a_decidable_claim_checks_through_the_fake_transport() {
        let transport =
            FakeTransport::new(receipt_reply(canned_receipt(ProofVerdict::Pass, false)));
        let adapter = LeanAdapter::new(STUB_VERSION_PIN, Some(transport.clone()));
        let check = adapter
            .check(&request())
            .expect("the receipt verifies against the pin");
        assert_eq!(check.theorem_digest, STATEMENT_DIGEST);
        let receipt = check
            .receipt
            .as_ref()
            .expect("the receipt rides the result");
        assert_eq!(receipt.checker_id, "lean4");
        assert_eq!(receipt.toolchain_version, "Lean 4.0.0-test");
        // A passing, sorry-free receipt binds the R006 proof.
        let proof = bind_proof(&check, "gen-1").expect("a passing receipt binds");
        assert_eq!(
            proof.premises,
            vec![STATEMENT_DIGEST.to_string(), "Lean 4.0.0-test".to_string()]
        );
        // The door call carried the connector's arguments unchanged.
        let calls = transport.calls.lock().expect("calls lock");
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0],
            LeanCheckCall {
                project_dir: "/connector-workspace/lean".to_string(),
                file: "Arith.lean".to_string(),
                declaration: "arith_two_plus_two".to_string(),
                build: true,
            }
        );
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R001
    // proves the pin-verification half of the integration text: a stub-door
    // receipt verifies against the pin while a different toolchain version
    // refuses PROVER_UNAVAILABLE.
    #[test]
    fn a_different_toolchain_version_refuses_unavailable() {
        let mut receipt = canned_receipt(ProofVerdict::Pass, false);
        receipt.toolchain_version = "Lean 4.1.0".to_string();
        let transport = FakeTransport::new(receipt_reply(receipt));
        let adapter = LeanAdapter::new(STUB_VERSION_PIN, Some(transport));
        let failure = adapter
            .check(&request())
            .expect_err("a different toolchain version refuses");
        assert!(matches!(failure, CheckFailure::Refusal(refusal)
            if refusal.code == Code::ProverUnavailable));
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R001
    // proves T-013 / US2 scenario 4: the connector's tool-level refusals
    // pass through as the connector's own typed errors — never prover refusal
    // codes and never results.
    #[test]
    fn tool_level_refusals_pass_through_unchanged() {
        for (code, detail) in [
            ("FILE_NOT_FOUND", "the file does not exist"),
            (
                "PATH_OUTSIDE_WORKSPACE",
                "the file is not a .lean file inside the project",
            ),
            ("DECLARATION_INVALID", "the declaration is not a plain name"),
            (
                "DECLARATION_NEEDS_FILE",
                "a declaration needs the file that holds it",
            ),
            ("PROJECT_NOT_FOUND", "the project does not exist"),
            (
                "TOO_MANY_DECLARATIONS",
                "the scope holds too many theorems to audit",
            ),
        ] {
            let transport = FakeTransport::new(Ok(LeanCheckReply::Refusal {
                code: code.to_string(),
                detail: Some(detail.to_string()),
            }));
            let adapter = LeanAdapter::new(STUB_VERSION_PIN, Some(transport));
            let failure = adapter
                .check(&request())
                .expect_err("a tool-level refusal is not a result");
            match failure {
                CheckFailure::Connector(refusal) => {
                    assert_eq!(refusal.code, code);
                    assert_eq!(refusal.detail.as_deref(), Some(detail));
                    // The wire text carries the connector's own code.
                    assert_eq!(refusal.to_string(), format!("{code}: {detail}"));
                }
                CheckFailure::Refusal(refusal) => {
                    panic!("a tool-level refusal never becomes a prover code: {refusal}")
                }
            }
        }
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R001/R007
    // proves the toolchain-group mapping: TOOLCHAIN_MISMATCH, TOOLCHAIN_MISSING
    // and CHECK_TIMEOUT refuse PROVER_UNAVAILABLE; so does a transport
    // failure (an unreachable door, an unparseable answer) and a code outside
    // the connector's published vocabulary.
    #[test]
    fn toolchain_timeout_and_transport_failures_map_unavailable() {
        for reply in [
            Ok(LeanCheckReply::Refusal {
                code: "TOOLCHAIN_MISMATCH".to_string(),
                detail: Some("the installed toolchain is not the pinned one".to_string()),
            }),
            Ok(LeanCheckReply::Refusal {
                code: "TOOLCHAIN_MISSING".to_string(),
                detail: None,
            }),
            Ok(LeanCheckReply::Refusal {
                code: "CHECK_TIMEOUT".to_string(),
                detail: Some("no result within 600 seconds".to_string()),
            }),
            Err("the door could not be reached: connection refused".to_string()),
            Ok(LeanCheckReply::Refusal {
                code: "SOMETHING_UNDECLARED".to_string(),
                detail: None,
            }),
        ] {
            let transport = FakeTransport::new(reply);
            let adapter = LeanAdapter::new(STUB_VERSION_PIN, Some(transport));
            let failure = adapter.check(&request()).expect_err("the shape refuses");
            assert!(
                matches!(failure, CheckFailure::Refusal(ref refusal)
                if refusal.code == Code::ProverUnavailable),
                "got {failure:?}"
            );
        }
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R007 rule 5
    // proves a sorry receipt is NOT a refusal: it rides the check result as
    // its receipt (verdict fail, has_sorry true) and never binds a proof;
    // PROOF_DIGEST_MISMATCH is reserved for actual digest mismatches.
    #[test]
    fn a_sorry_receipt_rides_the_result_and_never_binds() {
        let transport = FakeTransport::new(receipt_reply(canned_receipt(ProofVerdict::Fail, true)));
        let adapter = LeanAdapter::new(STUB_VERSION_PIN, Some(transport));
        let check = adapter
            .check(&request())
            .expect("a sorry receipt is a result, not a refusal");
        let receipt = check
            .receipt
            .as_ref()
            .expect("the receipt rides the result");
        assert_eq!(receipt.verdict, ProofVerdict::Fail);
        assert!(receipt.has_sorry);
        assert!(bind_proof(&check, "gen-1").is_none());
    }
}
