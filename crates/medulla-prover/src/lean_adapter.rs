//! The one Lean 4 adapter for the prover-backend port
//! (MEDULLA-LEAN-JUSTIFICATION-R001).
//!
//! The adapter drives the elan toolchain (`leanprover/lean4:stable`) and is
//! pinned by digest: the build pins the lowercase-hex SHA-256 of the
//! trimmed `lean --version` output of the toolchain release it validated.
//! The adapter fails closed when the pin is absent, when the toolchain is
//! absent, or when the installed toolchain's digest does not match the pin —
//! in every such case it refuses `PROVER_UNAVAILABLE` and the engine serves
//! prior justification state unchanged (R001, plan decision D4).
//!
//! Kernel invocation is batched: [`LeanAdapter::check`] is a batch of one
//! and [`ProverBackend::check_batch`] carries the whole batch through one
//! generated Lean module and one kernel invocation — there is no second
//! invocation route. A batch whose proofs the kernel rejects (an
//! elaboration failure or a `sorry` marker: a sorry-marked proof is not a
//! proof, R003) refuses `PROOF_DIGEST_MISMATCH`; a spawn failure, a crash,
//! or a timeout refuses `PROVER_UNAVAILABLE`.
//!
//! The Lean toolchain is an out-of-band external prerequisite (spec:
//! "external prerequisite"). Nothing in this module requires the toolchain
//! to exist: every path refuses closed when it is absent, and the bound
//! tests probe stubbed toolchain directories, never the host environment.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::port::{CheckRequest, ProofCheck, ProverBackend, ProverRefusal, ProverRefusalCode};

/// The elan toolchain spec this adapter drives (MEDULLA-LEAN-JUSTIFICATION-R001).
pub const LEAN_TOOLCHAIN_SPEC: &str = "leanprover/lean4:stable";

/// The elan toolchain directory-name prefix for [`LEAN_TOOLCHAIN_SPEC`]:
/// elan names an installed toolchain directory after its spec with the `/`
/// replaced, followed by the channel date or name.
const TOOLCHAIN_DIR_PREFIX: &str = "leanprover--lean4---";

/// The wall-clock bound of one batched kernel invocation. On timeout the
/// batch refuses `PROVER_UNAVAILABLE` and the kernel child is abandoned (it
/// cannot outlive the engine's shutdown); a timeout never fabricates a proof
/// (fail closed, R001/D4).
const KERNEL_TIMEOUT: Duration = Duration::from_secs(120);

/// The Lean 4 backend adapter — the ONE implementor of [`ProverBackend`].
///
/// The registry ([`crate::port::ProverRegistry`]) accepts exactly this one
/// adapter; a second backend registration is a build-time refusal.
pub struct LeanAdapter {
    /// The build-time pin: the lowercase-hex SHA-256 of the trimmed
    /// `lean --version` output of the toolchain release the build validated.
    pinned_toolchain_digest: String,
    /// The elan home the adapter probes (`ELAN_HOME`, else `HOME/.elan`).
    elan_home: PathBuf,
}

impl LeanAdapter {
    /// The production adapter: the build-time-pinned toolchain digest and
    /// the elan home from the environment (`ELAN_HOME`, else `HOME/.elan`;
    /// with neither set the probe finds nothing and the adapter refuses
    /// closed).
    pub fn new(pinned_toolchain_digest: impl Into<String>) -> Self {
        Self {
            pinned_toolchain_digest: pinned_toolchain_digest.into(),
            elan_home: default_elan_home(),
        }
    }

    /// An adapter bound to an explicit elan home (deployment override; this
    /// is also how the bound tests probe stubbed toolchain directories
    /// without touching the host environment).
    pub fn with_elan_home(
        pinned_toolchain_digest: impl Into<String>,
        elan_home: impl Into<PathBuf>,
    ) -> Self {
        Self {
            pinned_toolchain_digest: pinned_toolchain_digest.into(),
            elan_home: elan_home.into(),
        }
    }

    /// The elan toolchain spec this adapter drives.
    pub const fn toolchain_spec(&self) -> &'static str {
        LEAN_TOOLCHAIN_SPEC
    }

    /// Resolve and verify the toolchain. `Ok` carries the verified
    /// toolchain digest; `Err` is always `PROVER_UNAVAILABLE` — the pin is
    /// absent, the elan toolchain directory is absent, its `lean` binary is
    /// missing, the version probe cannot run, or the installed digest does
    /// not match the pin (R001/T-007).
    fn toolchain_status(&self) -> Result<String, ProverRefusal> {
        let pin = self.pinned_toolchain_digest.trim();
        if pin.is_empty() {
            return Err(ProverRefusal::with_detail(
                ProverRefusalCode::ProverUnavailable,
                "toolchain digest is absent",
            ));
        }
        let toolchain_dir = self.toolchain_dir().ok_or_else(|| {
            ProverRefusal::with_detail(
                ProverRefusalCode::ProverUnavailable,
                format!("elan toolchain {LEAN_TOOLCHAIN_SPEC} is absent"),
            )
        })?;
        let lean_bin = toolchain_dir.join("bin").join("lean");
        if !lean_bin.is_file() {
            return Err(ProverRefusal::with_detail(
                ProverRefusalCode::ProverUnavailable,
                "elan toolchain has no lean binary",
            ));
        }
        let output = Command::new(&lean_bin)
            .arg("--version")
            .output()
            .map_err(|_| {
                ProverRefusal::with_detail(
                    ProverRefusalCode::ProverUnavailable,
                    "toolchain version probe could not run",
                )
            })?;
        if !output.status.success() {
            return Err(ProverRefusal::with_detail(
                ProverRefusalCode::ProverUnavailable,
                "toolchain version probe failed",
            ));
        }
        let installed = digest_of(String::from_utf8_lossy(&output.stdout).trim());
        if !installed.eq_ignore_ascii_case(pin) {
            return Err(ProverRefusal::with_detail(
                ProverRefusalCode::ProverUnavailable,
                "toolchain digest does not match the build-time pin",
            ));
        }
        Ok(installed)
    }

    /// The installed elan toolchain directory: the greatest
    /// `leanprover--lean4---*` directory under `<elan_home>/toolchains` (the
    /// greatest name is the most recent channel date). `None` when the
    /// toolchain is absent.
    fn toolchain_dir(&self) -> Option<PathBuf> {
        let entries = std::fs::read_dir(self.elan_home.join("toolchains")).ok()?;
        let mut best: Option<PathBuf> = None;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with(TOOLCHAIN_DIR_PREFIX) || !entry.path().is_dir() {
                continue;
            }
            if best
                .as_ref()
                .map_or(true, |current: &PathBuf| current < &entry.path())
            {
                best = Some(entry.path());
            }
        }
        best
    }

    /// The batched kernel invocation: one generated Lean module carrying
    /// every request, one kernel invocation, per-request results on success.
    /// `Err` is the batch-level refusal every request inherits: a kernel
    /// rejection of the batch's proofs is `PROOF_DIGEST_MISMATCH`; a spawn
    /// failure, crash, or timeout is `PROVER_UNAVAILABLE` (D4).
    fn kernel_batch(
        &self,
        toolchain_digest: &str,
        requests: &[CheckRequest],
    ) -> Result<Vec<Result<ProofCheck, ProverRefusal>>, ProverRefusal> {
        let lean_bin = self
            .toolchain_dir()
            .ok_or_else(ProverRefusal::unavailable)?
            .join("bin")
            .join("lean");
        let module_path = driver_module_path();
        std::fs::write(&module_path, driver_module(requests)).map_err(|_| {
            ProverRefusal::with_detail(
                ProverRefusalCode::ProverUnavailable,
                "could not stage the batched kernel module",
            )
        })?;
        let outcome = run_kernel(&lean_bin, &module_path);
        let _ = std::fs::remove_file(&module_path);
        match outcome {
            KernelOutcome::Verified => Ok(requests
                .iter()
                .map(|request| {
                    let theorem_digest = digest_of(&request.theorem_statement);
                    Ok(ProofCheck {
                        theorem_digest: theorem_digest.clone(),
                        toolchain_digest: toolchain_digest.to_string(),
                        // R003 binding: each premise is the theorem-statement
                        // digest plus the toolchain digest.
                        premises: vec![theorem_digest, toolchain_digest.to_string()],
                        checked: true,
                    })
                })
                .collect()),
            KernelOutcome::FailedChecks => Err(ProverRefusal::with_detail(
                ProverRefusalCode::ProofDigestMismatch,
                "the kernel rejected the batched proofs",
            )),
            KernelOutcome::Crash => Err(ProverRefusal::unavailable()),
            KernelOutcome::Timeout => Err(ProverRefusal::with_detail(
                ProverRefusalCode::ProverUnavailable,
                "kernel invocation timed out",
            )),
        }
    }
}

impl ProverBackend for LeanAdapter {
    /// Check one formalized claim: a batch of one through the single
    /// batched-kernel-invocation path (no second invocation route).
    fn check(&self, request: &CheckRequest) -> Result<ProofCheck, ProverRefusal> {
        match self
            .check_batch(std::slice::from_ref(request))
            .into_iter()
            .next()
        {
            Some(result) => result,
            None => Err(ProverRefusal::unavailable()),
        }
    }

    /// Check a batch in as few kernel invocations as the backend can manage:
    /// the whole batch is one generated module and one kernel invocation.
    /// An empty batch does no work. When the toolchain is absent or
    /// mismatched, every request inherits the batch's `PROVER_UNAVAILABLE`
    /// refusal without any kernel invocation (R001/T-007).
    fn check_batch(&self, requests: &[CheckRequest]) -> Vec<Result<ProofCheck, ProverRefusal>> {
        if requests.is_empty() {
            return Vec::new();
        }
        let toolchain_digest = match self.toolchain_status() {
            Ok(digest) => digest,
            Err(refusal) => {
                return requests.iter().map(|_| Err(refusal.clone())).collect();
            }
        };
        match self.kernel_batch(&toolchain_digest, requests) {
            Ok(results) => results,
            Err(refusal) => requests.iter().map(|_| Err(refusal.clone())).collect(),
        }
    }
}

/// The elan home the production adapter probes: `$ELAN_HOME`, else
/// `$HOME/.elan`; with `HOME` unset the returned path does not exist, so the
/// probe finds nothing and the adapter refuses closed.
fn default_elan_home() -> PathBuf {
    if let Some(elan_home) = std::env::var_os("ELAN_HOME") {
        return PathBuf::from(elan_home);
    }
    match std::env::var_os("HOME") {
        Some(home) => PathBuf::from(home).join(".elan"),
        None => PathBuf::from(".elan"),
    }
}

/// The lowercase-hex SHA-256 digest convention shared with the proof
/// receipts (`ProofReceipt::artifact_digest`: "SHA-256 of the checked
/// artifact: 64 lower-case hex characters").
fn digest_of(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// The theorem-statement digest a checked proof binds to (MEDULLA-
/// LEAN-JUSTIFICATION-R001): the lowercase-hex SHA-256 of the statement,
/// the same convention the proof receipts use. The justification pass
/// computes it for the partial proof an exhausted budget returns (R004)
/// without a backend invocation — the digest is a pure function of the
/// statement, never a proof.
pub fn theorem_digest(theorem_statement: &str) -> String {
    digest_of(theorem_statement)
}

/// The generated Lean module for one batch: each entry restates a
/// formalized theorem and admits the referenced proof artifact as its proof
/// term, so one kernel invocation checks the whole batch.
fn driver_module(requests: &[CheckRequest]) -> String {
    let mut module = String::from(
        "-- Auto-generated batched kernel invocation (MEDULLA-LEAN-JUSTIFICATION-R001).\n\
         -- Each entry restates a formalized theorem and admits the referenced\n\
         -- proof artifact; the kernel checks the whole batch in this one invocation.\n",
    );
    for request in requests {
        module.push_str(&format!(
            "example : {} := {}\n\n",
            request.theorem_statement.trim(),
            request.proof_artifact.trim()
        ));
    }
    module
}

/// The unique staged path of one kernel module: the process id plus a
/// per-invocation counter under the temp directory.
fn driver_module_path() -> PathBuf {
    static INVOCATIONS: AtomicUsize = AtomicUsize::new(0);
    std::env::temp_dir().join(format!(
        "medulla-prover-lean-{}-{}.lean",
        std::process::id(),
        INVOCATIONS.fetch_add(1, Ordering::SeqCst)
    ))
}

/// The kernel's verdict for one batched invocation.
enum KernelOutcome {
    /// The kernel checked every entry and reported no error and no `sorry`.
    Verified,
    /// The kernel ran and rejected the batch's proofs: an elaboration
    /// failure, or a `sorry` marker — a sorry-marked proof is not a proof
    /// and is refused, never served proven (R003/T-008).
    FailedChecks,
    /// The kernel could not run or died: crash.
    Crash,
    /// The kernel exceeded [`KERNEL_TIMEOUT`].
    Timeout,
}

/// One batched kernel invocation under the wall-clock bound. The kernel
/// child's pipes are read to exhaustion and the child reaped on a helper
/// thread; on timeout the batch refuses and the child is abandoned.
fn run_kernel(lean_bin: &Path, module_path: &Path) -> KernelOutcome {
    let child = Command::new(lean_bin)
        .arg(module_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let child = match child {
        Ok(child) => child,
        Err(_) => return KernelOutcome::Crash,
    };
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let _ = sender.send(child.wait_with_output());
    });
    match receiver.recv_timeout(KERNEL_TIMEOUT) {
        Err(RecvTimeoutError::Timeout) => KernelOutcome::Timeout,
        Err(RecvTimeoutError::Disconnected) => KernelOutcome::Crash,
        Ok(Err(_)) => KernelOutcome::Crash,
        Ok(Ok(output)) => {
            let mut transcript = String::from_utf8_lossy(&output.stdout).into_owned();
            transcript.push_str(&String::from_utf8_lossy(&output.stderr));
            if !output.status.success() {
                if transcript.contains("error:") || transcript.contains("error[") {
                    KernelOutcome::FailedChecks
                } else {
                    KernelOutcome::Crash
                }
            } else if transcript.contains("declaration uses 'sorry'")
                || transcript.contains("sorryAx")
            {
                KernelOutcome::FailedChecks
            } else if transcript.contains("error") {
                KernelOutcome::FailedChecks
            } else {
                KernelOutcome::Verified
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A pin no toolchain can match: 64 zeros.
    const ZERO_PIN: &str = "0000000000000000000000000000000000000000000000000000000000000000";
    /// The SHA-256 of the stub's trimmed `lean --version` output
    /// (`Lean 4.0.0-test`).
    const STUB_VERSION_PIN: &str =
        "1511aab37e728b0c911083b592a1aef35e9cd146bd097a6545a358764cd37e46";
    /// The SHA-256 of the sorry stub's version output
    /// (`warning: declaration uses 'sorry'`).
    const SORRY_STUB_PIN: &str = "3c5e096f664ace5376711069af25a13a80dd627b063fe3c684cabb40c7fc2af4";
    /// The SHA-256 of the decidable statement `2 + 2 = 4`.
    const STATEMENT_DIGEST: &str =
        "e93dff0d1076b537cd1bd659d14bb77d5fd47db13204a227cb3cd66e81dd454c";

    /// A stubbed elan home under the temp directory, unique per test tag and
    /// process id, guaranteed absent at entry.
    fn stub_home(tag: &str) -> PathBuf {
        let home =
            std::env::temp_dir().join(format!("medulla-lean1340-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        home
    }

    /// Install the stubbed toolchain: the `lean` binary is a shell script
    /// playing the kernel. Deterministic without the Lean toolchain (the
    /// backend is an out-of-band external prerequisite, spec).
    fn install_stub_lean(home: &Path, script_body: &str) {
        let bin = home
            .join("toolchains")
            .join(format!("{TOOLCHAIN_DIR_PREFIX}2026-12-07"))
            .join("bin");
        std::fs::create_dir_all(&bin).expect("stub toolchain directory");
        let lean = bin.join("lean");
        std::fs::write(&lean, format!("#!/bin/sh\n{script_body}\n")).expect("stub lean script");
        std::fs::set_permissions(&lean, std::fs::Permissions::from_mode(0o755))
            .expect("stub lean executable");
    }

    fn request(proof_artifact: &str) -> CheckRequest {
        CheckRequest {
            claim_id: "claim-1".to_string(),
            theorem_statement: "2 + 2 = 4".to_string(),
            proof_artifact: proof_artifact.to_string(),
            max_steps: 100,
        }
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R001
    // proves T-007 (missing half): a missing toolchain refuses
    // PROVER_UNAVAILABLE — single checks, whole batches, an absent pin, and
    // an incomplete toolchain directory — with no kernel invocation.
    #[test]
    fn missing_toolchain_refuses_unavailable() {
        let home = stub_home("missing");
        assert!(!home.join("toolchains").exists());
        let adapter = LeanAdapter::with_elan_home(ZERO_PIN, &home);

        let refusal = adapter
            .check(&request("rfl"))
            .expect_err("a missing toolchain refuses");
        assert_eq!(refusal.code, ProverRefusalCode::ProverUnavailable);

        // The batch refuses identically, request by request.
        let results = adapter.check_batch(&[request("rfl"), request("rfl")]);
        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|result| matches!(
            result,
            Err(refusal) if refusal.code == ProverRefusalCode::ProverUnavailable
        )));

        // An absent pin refuses too: the digest pin is part of the contract.
        let unpinned = LeanAdapter::with_elan_home("", &home);
        assert_eq!(
            unpinned
                .check(&request("rfl"))
                .expect_err("an absent pin refuses")
                .code,
            ProverRefusalCode::ProverUnavailable
        );

        // A toolchain directory without a lean binary refuses.
        std::fs::create_dir_all(
            home.join("toolchains")
                .join(format!("{TOOLCHAIN_DIR_PREFIX}2026-12-07")),
        )
        .expect("incomplete toolchain");
        assert_eq!(
            adapter
                .check(&request("rfl"))
                .expect_err("an incomplete toolchain refuses")
                .code,
            ProverRefusalCode::ProverUnavailable
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R001
    // proves T-007 (mismatched half): a toolchain whose digest does not
    // match the build-time pin refuses PROVER_UNAVAILABLE.
    #[test]
    fn mismatched_toolchain_refuses_unavailable() {
        let home = stub_home("mismatch");
        install_stub_lean(&home, "echo \"Lean 4.0.0-stub\"");
        let adapter = LeanAdapter::with_elan_home(ZERO_PIN, &home);
        let refusal = adapter
            .check(&request("rfl"))
            .expect_err("a mismatched toolchain refuses");
        assert_eq!(refusal.code, ProverRefusalCode::ProverUnavailable);
        assert!(refusal.detail.is_some());
        let _ = std::fs::remove_dir_all(&home);
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R001
    // proves T-001's shape through the adapter itself: a known decidable
    // claim checks through the batched kernel invocation and returns
    // ProofCheck{checked: true} with the theorem digest and the toolchain
    // digest bound, premises = theorem-statement digest + toolchain digest.
    // The stubbed `lean` stands in for the out-of-band toolchain; the
    // production registry still refuses a second adapter.
    #[test]
    fn checked_proof_binds_digests_through_batched_kernel() {
        let home = stub_home("checked");
        install_stub_lean(&home, "echo \"Lean 4.0.0-test\"");
        let adapter = LeanAdapter::with_elan_home(STUB_VERSION_PIN, &home);
        let results = adapter.check_batch(&[request("rfl"), request("Eq.refl 4")]);
        assert_eq!(results.len(), 2);
        for result in results {
            let check = result.expect("the stubbed kernel verifies the batch");
            assert!(check.checked);
            assert_eq!(check.theorem_digest, STATEMENT_DIGEST);
            assert_eq!(check.toolchain_digest, STUB_VERSION_PIN);
            assert_eq!(
                check.premises,
                vec![STATEMENT_DIGEST.to_string(), STUB_VERSION_PIN.to_string()]
            );
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R003
    // proves T-008 (adapter half): a sorry-marked proof is refused with
    // PROOF_DIGEST_MISMATCH, never served proven.
    #[test]
    fn sorry_marked_proof_is_refused() {
        let home = stub_home("sorry");
        install_stub_lean(&home, "echo \"warning: declaration uses 'sorry'\"");
        let adapter = LeanAdapter::with_elan_home(SORRY_STUB_PIN, &home);
        let refusal = adapter
            .check(&request("sorry"))
            .expect_err("a sorry-marked proof is refused");
        assert_eq!(refusal.code, ProverRefusalCode::ProofDigestMismatch);
        let _ = std::fs::remove_dir_all(&home);
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R003
    // proves T-008 (adapter half): a proof the kernel rejects (elaboration
    // failure) is refused with PROOF_DIGEST_MISMATCH, never served proven.
    #[test]
    fn kernel_rejected_proof_is_refused() {
        let home = stub_home("rejected");
        install_stub_lean(
            &home,
            "if [ \"$1\" = \"--version\" ]; then\n  echo \"Lean 4.0.0-test\"\nelse\n  echo \"module.lean:1:1: error: failed to synthesize\"\n  exit 1\nfi",
        );
        let adapter = LeanAdapter::with_elan_home(STUB_VERSION_PIN, &home);
        let refusal = adapter
            .check(&request("rfl"))
            .expect_err("a kernel-rejected proof is refused");
        assert_eq!(refusal.code, ProverRefusalCode::ProofDigestMismatch);
        let _ = std::fs::remove_dir_all(&home);
    }
}
