// spec: MEDULLA-DURABLE-KERNEL-R881.6
//! Differential binding of the cross-shard atomic-commit model to the real
//! Rust commit decision — the row's binding of the decision to the code:
//! `cross_shard_commit_decision` (in
//! `crates/medulla-raft-xshard/src/cross_shard_txn/commit.rs`, the single
//! pure decision surface both async commit paths call) is the engine
//! answer; the model is `formal/models/durable_kernel_commit.lean`
//! (registry row `MEDULLA-DURABLE-KERNEL-R881.6` in
//! `formal/proofs/registry.json`, content-hash bound under R001.3). Its
//! `xdecide` rule records COMMIT iff every verdict was YES (`allYesB`), once
//! the prepare phase has fully resolved (`resolvedB`: every participant's
//! durable record exists exactly when its verdict is YES), and refuses
//! otherwise. This test transcribes those model rules into the oracle below
//! and replays the engine's pure decision against the oracle over generated
//! and exhaustive cases: where the model decides, the engine answer and the
//! model answer must agree exactly — this is a discrete kernel, so the
//! agreement is exact, with no declared bound; where the model refuses (the
//! phase has not fully resolved), the engine must answer ABORT, because the
//! kernel records no COMMIT unless every writing participant holds its
//! durable prepare record. A mismatch fails the test and names the input.
//!
//! Scope notes (recorded, honest):
//!
//! * The model's universe is exactly three writing participants; the
//!   kernel's decision is universe-independent (`all_yes &&
//!   prepared_groups.len() == writing.len()` folds over whatever the
//!   writing set is). The generated range below exercises the decision over
//!   writing sets of 1..=6 participants — beyond the model's three — with
//!   the model's rule transcribed over the same fold; the exhaustive test
//!   below covers the full bit space of every universe up to the model's
//!   three. Same pattern as the R881.7 differential
//!   (`crates/medulla-mutation-types/tests/write_conflict_differential.rs`):
//!   a per-participant rule exercised beyond the model's sample universe.
//! * The phase-1 tally the case lifts is exactly what `run_prepare_phase`
//!   (the same module) returns: `all_yes` (every verdict YES) and the
//!   groups holding a durable prepare record. The decision never inspects
//!   the slices: a participant's write-set contents are phase 2's concern
//!   (the model's `xapply`/`xprepare` rules do not inspect them either), so
//!   each writing group carries an empty slice list here.
//! * The kernel's prepare is commit-before-vote: a record exists exactly
//!   where a YES vote was cast. The case space below is deliberately wider
//!   — it also feeds the decision the shapes phase 1 can never produce (a
//!   record without a YES vote, a missing record after a YES vote) —
//!   because the decision function is total over the phase-1 outcome and
//!   the model refuses exactly those shapes: an unresolved phase records no
//!   decision, and the engine answers ABORT on all of them.
//!
//! The crate's cross-shard module is gated on the `raft` feature; without
//! it this file is empty (the verifying run selects `--features
//! test-support`, which includes `raft`).

#![cfg(feature = "raft")]

use std::collections::BTreeMap;

use medulla_direct_state::direct_state::GroupId;
use medulla_raft_xshard::cross_shard_txn::commit::cross_shard_commit_decision;
use medulla_raft_xshard::cross_shard_txn::GraphSlice;

// ─────────────────────────────────────────────────────────────────────────
// The model, transcribed (durable_kernel_commit.lean, allYesB / resolvedB /
// xdecide).
// ─────────────────────────────────────────────────────────────────────────

/// The model's `allYesB`: every participant's verdict is YES — the COMMIT
/// condition of the atomic commit point.
fn model_all_yes_b(env: &[bool]) -> bool {
    env.iter().all(|&verdict| verdict)
}

/// The model's `resolvedB`: the prepare phase has fully resolved — every
/// participant's durable record exists exactly when its verdict is YES.
fn model_resolved_b(env: &[bool], prep: &[bool]) -> bool {
    env.iter()
        .zip(prep)
        .all(|(verdict, record)| verdict == record)
}

/// The model's `xdecide`: `None` is the refusal (the prepare phase has not
/// fully resolved — the model records no decision), `Some(decision)` the
/// COMMIT/ABORT the atomic commit point records.
fn model_xdecide(env: &[bool], prep: &[bool]) -> Option<bool> {
    if !model_resolved_b(env, prep) {
        None
    } else {
        Some(model_all_yes_b(env))
    }
}

// ─────────────────────────────────────────────────────────────────────────
// The generated cases: a deterministic seeded range (splitmix64), so a
// failure reproduces exactly and the case sequence is a pure function of
// the seed. No external RNG dependency.
// ─────────────────────────────────────────────────────────────────────────

/// The seeded generator of the case range.
struct Seeded(u64);

impl Seeded {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}

/// One generated case: the phase-1 outcome — the per-participant verdicts
/// (`env`, the model's `XState.env`) and the per-participant durable prepare
/// records (`prep`, the model's `XState.prep`).
#[derive(Clone, Debug)]
struct Case {
    env: Vec<bool>,
    prep: Vec<bool>,
}

impl Case {
    /// The engine's inputs, lifted from the phase-1 outcome exactly as
    /// `run_prepare_phase` returns them: the tally `all_yes` (every verdict
    /// YES), the groups holding a durable prepare record, and the writing
    /// set the decision covers (one distinct group per participant; the
    /// slice contents are phase 2's concern, the decision never reads
    /// them).
    fn engine_inputs(&self) -> (bool, Vec<GroupId>, BTreeMap<GroupId, Vec<GraphSlice>>) {
        let all_yes = model_all_yes_b(&self.env);
        let mut writing = BTreeMap::new();
        let mut prepared = Vec::new();
        for gid in 0..self.env.len() {
            writing.insert(gid as GroupId, Vec::new());
            if self.prep[gid] {
                prepared.push(gid as GroupId);
            }
        }
        (all_yes, prepared, writing)
    }

    /// The engine's answer on this case: the extracted pure decision
    /// function, the one both async commit paths call.
    fn engine_answer(&self) -> bool {
        let (all_yes, prepared, writing) = self.engine_inputs();
        cross_shard_commit_decision(all_yes, &prepared, &writing)
    }
}

fn gen_case(rng: &mut Seeded) -> Case {
    // 1..=6 writing participants: beyond the model's three, on both sides
    // of every tally fold.
    let n = 1 + rng.below(6);
    // The verdicts and the durable records are drawn independently: the
    // range covers the commit-before-vote shapes AND the shapes phase 1 can
    // never produce (the decision is total over the phase-1 outcome and the
    // model refuses exactly those).
    let env: Vec<bool> = (0..n).map(|_| rng.below(2) == 0).collect();
    let prep: Vec<bool> = (0..n).map(|_| rng.below(2) == 0).collect();
    Case { env, prep }
}

// ─────────────────────────────────────────────────────────────────────────
// The comparison: where the model decides, the engine answer must equal the
// model's exactly; where the model refuses, the engine must answer ABORT.
// ─────────────────────────────────────────────────────────────────────────

/// The comparison itself. Returns the mismatch description when the engine
/// answer and the model answer disagree; `Ok(())` when they agree.
fn compare_answers(engine: bool, model: &Option<bool>) -> Result<(), String> {
    match model {
        Some(want) if engine == *want => Ok(()),
        Some(want) => Err(format!("decision differs: engine {engine} != model {want}")),
        // The refusal: the prepare phase has not fully resolved. The kernel
        // records no COMMIT unless every writing participant holds its
        // durable prepare record, so the engine must answer ABORT here.
        None if !engine => Ok(()),
        None => Err(
            "engine decided COMMIT while the prepare phase is unresolved \
             (a record is missing or present off-verdict)"
                .to_owned(),
        ),
    }
}

/// Compare the engine's answer to the model's on one case. The disagreement
/// names the input (the R001.5 discipline).
fn compare(case: &Case) -> Result<(), String> {
    let engine = case.engine_answer();
    let model = model_xdecide(&case.env, &case.prep);
    compare_answers(engine, &model)
}

fn describe(case: &Case) -> String {
    format!("case(env={:?}, prep={:?})", case.env, case.prep)
}

// ─────────────────────────────────────────────────────────────────────────
// The tests.
// ─────────────────────────────────────────────────────────────────────────

/// The generated range: 4096 seeded cases over writing sets of 1..=6
/// participants, every verdict/record combination shape. The engine answer
/// and the model answer agree on every one; the same inputs give the same
/// answer twice (the decision is deterministic).
// spec: MEDULLA-DURABLE-KERNEL-R881.6
#[test]
fn engine_matches_model_on_generated_inputs() {
    let mut rng = Seeded(0x00DE5_EED5_2026_0006);
    for i in 0..4096u64 {
        let case = gen_case(&mut rng);
        if let Err(mismatch) = compare(&case) {
            panic!(
                "FORMAL_ORACLE_MISMATCH: case {i} — {mismatch}; input {}",
                describe(&case)
            );
        }
        // Determinism: the same inputs give the same output.
        if let Err(mismatch) = compare(&case) {
            panic!(
                "FORMAL_ORACLE_MISMATCH: re-run of case {i} — {mismatch}; \
                 input {}",
                describe(&case)
            );
        }
    }
}

/// The exhaustive small domain: the full verdict/record bit space for every
/// universe up to the model's three participants — 1 + 4 + 16 + 64 = 85
/// (env, prep) pairs, with no sampling. The model's own universe (n=3)
/// contributes the complete 64; the smaller universes pin the fold's
/// boundaries (no writers: vacuously all-YES and resolved → COMMIT; one
/// writer: its verdict alone decides).
// spec: MEDULLA-DURABLE-KERNEL-R881.6
#[test]
fn engine_matches_model_exhaustively_over_the_small_domain() {
    for n in 0..=3u64 {
        for env_bits in 0..(1u64 << n) {
            for prep_bits in 0..(1u64 << n) {
                let case = Case {
                    env: (0..n).map(|p| (env_bits >> p) & 1 == 1).collect(),
                    prep: (0..n).map(|p| (prep_bits >> p) & 1 == 1).collect(),
                };
                if let Err(mismatch) = compare(&case) {
                    panic!(
                        "FORMAL_ORACLE_MISMATCH: {mismatch}; input {}",
                        describe(&case)
                    );
                }
            }
        }
    }
}

/// The harness can fail: a planted error in the oracle side is detected by
/// the comparison (the R001.5 planted-error discipline, at the oracle). Two
/// plants, the two ways the commit point can go wrong:
///
/// * the resolved guard dropped — the planted oracle decides on an
///   unresolved phase (a YES verdict whose record is missing), where the
///   true model refuses;
/// * `allYesB` replaced by "any verdict YES" — the planted oracle commits on
///   a NO vote, where the true model aborts.
///
/// Each plant must be caught by the comparison.
// spec: MEDULLA-DURABLE-KERNEL-R881.6
#[test]
fn planted_oracle_errors_are_detected() {
    // Plant 1: the resolved guard dropped. env=[YES, YES, YES],
    // prep=[record, record, MISSING]: the true model refuses (the phase has
    // not fully resolved); the planted oracle decides COMMIT.
    let case = Case {
        env: vec![true, true, true],
        prep: vec![true, true, false],
    };
    let engine = case.engine_answer();
    assert!(
        !engine,
        "the engine must answer ABORT on the unresolved phase"
    );
    assert_eq!(model_xdecide(&case.env, &case.prep), None);
    assert!(compare(&case).is_ok());
    let planted = Some(model_all_yes_b(&case.env)); // guard dropped: decides anyway
    assert!(
        compare_answers(engine, &planted).is_err(),
        "the planted oracle error (dropped resolved guard) must be detected"
    );

    // Plant 2: "any YES" instead of "every YES". env=[YES, NO, YES],
    // prep=[record, none, record]: resolved, the true model records ABORT;
    // the planted oracle records COMMIT.
    let case = Case {
        env: vec![true, false, true],
        prep: vec![true, false, true],
    };
    let engine = case.engine_answer();
    assert!(!engine, "the engine must answer ABORT on the NO vote");
    assert_eq!(model_xdecide(&case.env, &case.prep), Some(false));
    assert!(compare(&case).is_ok());
    let planted = Some(case.env.iter().any(|&verdict| verdict)); // any-YES instead of all-YES
    assert!(
        compare_answers(engine, &planted).is_err(),
        "the planted oracle error (any-YES commit) must be detected"
    );
}

/// The commit shape the model's theorems constrain, pinned directly on the
/// decision function: the engine commits only on the all-YES, fully-resolved
/// phase — every other phase-1 outcome is ABORT (the decision-level face of
/// "no shard is left holding a half-commit").
// spec: MEDULLA-DURABLE-KERNEL-R881.6
#[test]
fn engine_commits_only_on_the_all_yes_resolved_phase() {
    let writing: BTreeMap<GroupId, Vec<GraphSlice>> =
        (0..3).map(|gid| (gid as GroupId, Vec::new())).collect();
    // The one COMMIT shape: every verdict YES, every record present.
    assert!(cross_shard_commit_decision(true, &[0, 1, 2], &writing));
    // A missing record: ABORT even with every vote YES (the prepare phase
    // has not resolved — the kernel will not commit a participant that
    // never persisted its record).
    assert!(!cross_shard_commit_decision(true, &[0, 1], &writing));
    // A NO vote: ABORT even with every record present.
    assert!(!cross_shard_commit_decision(false, &[0, 1, 2], &writing));
    // Neither: ABORT.
    assert!(!cross_shard_commit_decision(false, &[0, 1], &writing));
    // The empty writing set: the kernel short-circuits it before the
    // durable protocol (the read-only fast path writes no record at all),
    // but the pure decision on no writers is COMMIT — the model's fold over
    // the empty participant list is vacuously all-YES and vacuously
    // resolved, and the function is total.
    assert!(cross_shard_commit_decision(true, &[], &BTreeMap::new()));
}
