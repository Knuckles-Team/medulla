// spec: MEDULLA-DURABLE-KERNEL-R881.7
//! Differential binding of the version-checked writer model to the real Rust
//! resolver — the task's binding (a) ("a differential test that replays the
//! model against the real Rust over generated cases"), in the pattern of
//! MEDULLA-FORMAL-VERIFICATION-R001.5.
//!
//! The model is `formal/models/durable_kernel_writes.lean` (registry row
//! `MEDULLA-DURABLE-KERNEL-R881.7` in `formal/proofs/registry.json`,
//! content-hash bound under R001.3). Its `rcResolve` gives the resolver's
//! result as an `Option` (`none` = the conflict refusal, `some` = the
//! resolved map), with `fuConflict`/`fuMerge` the FieldUnion semantics
//! pointwise in the keys and `winnerFor` the winner a strategy yields. This
//! test transcribes those model rules into the oracle below and replays the
//! engine's pure resolver `resolve_write_conflict` against the oracle over
//! generated and exhaustive cases: the engine answer and the model answer
//! must agree exactly — this is a discrete kernel, so the agreement is
//! exact, with no declared bound. A mismatch fails the test and names the
//! input.
//!
//! Scope note (recorded, honest): the engine's version gate
//! (`validate_change_envelope_version` in
//! `crates/medulla-server-graph/src/dispatch/change_envelope.rs`:
//! `expected != current_version` ⇒ conflict) is the engine's private
//! two-line equality check. Its model counterpart is the `wcommit` guard
//! (`s.version = expected`), proven in Lean (the serializability theorem)
//! and bound by the row's bound test
//! (`tests/formal/test_version_checked_serializability.py`). The resolver is
//! the engine's public pure surface — the one this test differentially
//! binds — and the resolver is universe independent (per-write, per-node),
//! which the generated key universe below exercises beyond the model's
//! three-key sample.

use std::collections::BTreeMap;

use medulla_mutation_types::write_conflict::{
    resolve_write_conflict, ConflictWinner, MergeStrategy, WriteConflict,
};
use serde_json::{json, Value};

// ─────────────────────────────────────────────────────────────────────────
// The model, transcribed (durable_kernel_writes.lean, rcResolve / fuConflict
// / fuMerge / winnerFor).
// ─────────────────────────────────────────────────────────────────────────

/// The model's `Payload` at engine granularity: `Key → Option Nat` with an
/// optional Nat at each key, an absent key standing for the model's `none`.
/// The engine's `BTreeMap<String, Value>` plays the same role; the generated
/// cases stay inside the Nat slice so the model's option semantics is exact.
type Payload = BTreeMap<String, Value>;

/// The model's `fuConflict`: a key BOTH sides hold with different values is
/// the conflict; a key only one side holds never conflicts.
fn model_fu_conflict(current: &Payload, incoming: &Payload) -> bool {
    incoming
        .iter()
        .any(|(key, inc)| current.get(key).is_some_and(|cur| cur != inc))
}

/// The model's `fuMerge`: the incoming value where the incoming side holds
/// one, the current value elsewhere (the two agree wherever both hold).
fn model_fu_merge(current: &Payload, incoming: &Payload) -> Payload {
    let mut merged = current.clone();
    for (key, value) in incoming {
        merged.insert(key.clone(), value.clone());
    }
    merged
}

/// The model's `rcResolve`: `None` is the conflict refusal (the model
/// records evidence and stores nothing), `Some` the resolved map.
fn model_rc_resolve(
    strategy: MergeStrategy,
    current: &Payload,
    incoming: &Payload,
) -> Option<Payload> {
    match strategy {
        MergeStrategy::Refuse => None,
        MergeStrategy::PreferNewer => Some(incoming.clone()),
        MergeStrategy::FieldUnion => {
            if model_fu_conflict(current, incoming) {
                None
            } else {
                Some(model_fu_merge(current, incoming))
            }
        }
    }
}

/// The model's `winnerFor`: the winner a strategy yields when it resolves
/// the conflict (`ConflictWinner::for_strategy`'s model side).
fn model_winner_for(strategy: MergeStrategy) -> ConflictWinner {
    match strategy {
        MergeStrategy::Refuse => ConflictWinner::Existing,
        MergeStrategy::PreferNewer => ConflictWinner::Incoming,
        MergeStrategy::FieldUnion => ConflictWinner::Merged,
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

/// One generated case: the resolver input. The conflict's `expected`/`actual`
/// ride along because the refusal answer names them back (the model's
/// evidence records the same scope).
#[derive(Clone, Debug)]
struct Case {
    strategy: MergeStrategy,
    conflict: WriteConflict,
    current: Payload,
    incoming: Payload,
}

const KEYS: [&str; 5] = ["k0", "k1", "k2", "k3", "k4"];

fn gen_value(rng: &mut Seeded) -> Value {
    // The Nat slice the model's payloads live in, plus one non-Nat value to
    // pin that the engine's value equality is the comparison the model's
    // `some a, some b => !(a == b)` stands on.
    match rng.below(5) {
        0..=2 => json!(rng.below(3)),
        3 => json!("v"),
        _ => Value::Null,
    }
}

fn gen_payload(rng: &mut Seeded) -> Payload {
    let mut map = Payload::new();
    for key in KEYS {
        // Roughly half the keys present on each side; the generated range
        // covers absent/present × equal/differing combinations.
        if rng.below(2) == 0 {
            map.insert(key.to_owned(), gen_value(rng));
        }
    }
    map
}

fn gen_case(rng: &mut Seeded) -> Case {
    let strategy = match rng.below(3) {
        0 => MergeStrategy::Refuse,
        1 => MergeStrategy::PreferNewer,
        _ => MergeStrategy::FieldUnion,
    };
    let expected = rng.below(8);
    // The stale relation the engine calls the resolver under is
    // `expected != actual`; the resolver itself is strategy-driven, so the
    // range also carries the equal pair to pin that the resolver never
    // re-reads the versions.
    let actual = if rng.below(4) == 0 {
        expected
    } else {
        expected + 1 + rng.below(4)
    };
    Case {
        strategy,
        conflict: WriteConflict {
            expected,
            actual,
            scope: format!("scope-{}", rng.below(3)),
        },
        current: gen_payload(rng),
        incoming: gen_payload(rng),
    }
}

// ─────────────────────────────────────────────────────────────────────────
// The comparison: the engine answer and the model answer must agree exactly.
// ─────────────────────────────────────────────────────────────────────────

/// The comparison itself: the engine answer and the model answer must agree
/// exactly. Returns the mismatch description when they disagree; `Ok(())`
/// when they agree.
fn compare_answers(
    engine: &Result<Payload, WriteConflict>,
    model: &Option<Payload>,
    case: &Case,
) -> Result<(), String> {
    match (engine, model) {
        (Ok(merged), Some(want)) => {
            if merged != want {
                Err(format!(
                    "resolved map differs: engine {merged:?} != model {want:?}"
                ))
            } else {
                Ok(())
            }
        }
        (Err(conflict), None) => {
            // The refusal names the conflict back (the model records the
            // evidence of the same scope/strategy).
            if conflict == &case.conflict {
                Ok(())
            } else {
                Err(format!(
                    "refusal did not name the conflict back: {conflict:?}"
                ))
            }
        }
        (Ok(merged), None) => Err(format!("engine resolved, model refused: {merged:?}")),
        (Err(_), Some(want)) => Err(format!("engine refused, model resolved: {want:?}")),
    }
}

/// Compare the engine's answer to the model's on one case. The disagreement
/// names the input (the R001.5 discipline).
fn compare(case: &Case) -> Result<(), String> {
    let engine =
        resolve_write_conflict(&case.conflict, case.strategy, &case.current, &case.incoming);
    let model = model_rc_resolve(case.strategy, &case.current, &case.incoming);
    compare_answers(&engine, &model, case)
}

fn describe(case: &Case) -> String {
    format!(
        "case(strategy={:?}, conflict={{expected: {}, actual: {}, scope: {}}}, \
         current={:?}, incoming={:?})",
        case.strategy,
        case.conflict.expected,
        case.conflict.actual,
        case.conflict.scope,
        case.current,
        case.incoming
    )
}

// ─────────────────────────────────────────────────────────────────────────
// The tests.
// ─────────────────────────────────────────────────────────────────────────

/// The generated range: 4096 seeded cases over the five-key universe, every
/// strategy, present/absent and equal/differing value combinations. The
/// engine answer and the model answer agree on every one; the same inputs
/// give the same answer twice (the resolver is deterministic).
// spec: MEDULLA-DURABLE-KERNEL-R881.7
#[test]
fn engine_matches_model_on_generated_inputs() {
    let mut rng = Seeded(0x00DE5_EED5_2026_0007);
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

/// The exhaustive small domain: every strategy over every pair of payloads
/// on the two-key universe with values {0, 1} plus absence — the complete
/// conflict geometry (both-absent, one-sided, equal-shared, differing-shared,
/// mixed) with no sampling.
// spec: MEDULLA-DURABLE-KERNEL-R881.7
#[test]
fn engine_matches_model_exhaustively_over_the_small_domain() {
    let domain: Vec<Option<u64>> = vec![None, Some(0), Some(1)];
    let mut maps: Vec<Payload> = Vec::new();
    for a in &domain {
        for b in &domain {
            let mut map = Payload::new();
            if let Some(v) = a {
                map.insert("k0".to_owned(), json!(v));
            }
            if let Some(v) = b {
                map.insert("k1".to_owned(), json!(v));
            }
            maps.push(map);
        }
    }
    let conflict = WriteConflict {
        expected: 2,
        actual: 5,
        scope: "graph-main".to_owned(),
    };
    for strategy in [
        MergeStrategy::Refuse,
        MergeStrategy::PreferNewer,
        MergeStrategy::FieldUnion,
    ] {
        for current in &maps {
            for incoming in &maps {
                let case = Case {
                    strategy,
                    conflict: conflict.clone(),
                    current: current.clone(),
                    incoming: incoming.clone(),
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
/// the comparison (the R001.5 planted-error discipline, at the oracle). The
/// planted oracle resolves a differing-shared-key FieldUnion case to the
/// merge instead of refusing; the comparison must name the disagreement.
// spec: MEDULLA-DURABLE-KERNEL-R881.7
#[test]
fn planted_oracle_error_is_detected() {
    let current: Payload = [("k0".to_owned(), json!(1)), ("k1".to_owned(), json!(1))]
        .into_iter()
        .collect();
    let incoming: Payload = [("k0".to_owned(), json!(1)), ("k1".to_owned(), json!(2))]
        .into_iter()
        .collect();
    let case = Case {
        strategy: MergeStrategy::FieldUnion,
        conflict: WriteConflict {
            expected: 1,
            actual: 2,
            scope: "graph-main".to_owned(),
        },
        current: current.clone(),
        incoming: incoming.clone(),
    };

    // The true model answer: the differing shared key `k1` conflicts, so
    // the model refuses.
    assert_eq!(model_rc_resolve(case.strategy, &current, &incoming), None);
    // The engine agrees with the true model.
    assert!(compare(&case).is_ok());

    // The planted oracle: the merge stands even on the conflict (the
    // off-by-one the comparison must catch).
    let engine =
        resolve_write_conflict(&case.conflict, case.strategy, &case.current, &case.incoming);
    assert!(engine.is_err(), "the engine must refuse the case");
    let planted_model = Some(model_fu_merge(&current, &incoming));
    assert!(
        compare_answers(&engine, &planted_model, &case).is_err(),
        "the planted oracle error must be detected by the comparison"
    );
}

/// The winner a strategy yields: `ConflictWinner::for_strategy` against the
/// model's `winnerFor` (the evidence a resolution records).
// spec: MEDULLA-DURABLE-KERNEL-R881.7
#[test]
fn winner_matches_the_model_on_every_strategy() {
    for (strategy, model_winner) in [
        (
            MergeStrategy::Refuse,
            model_winner_for(MergeStrategy::Refuse),
        ),
        (
            MergeStrategy::PreferNewer,
            model_winner_for(MergeStrategy::PreferNewer),
        ),
        (
            MergeStrategy::FieldUnion,
            model_winner_for(MergeStrategy::FieldUnion),
        ),
    ] {
        assert_eq!(
            ConflictWinner::for_strategy(strategy),
            model_winner,
            "the winner {strategy:?} yields must equal the model's"
        );
    }
    // The model's three winners are pairwise distinct (the closed winner set).
    assert_ne!(
        model_winner_for(MergeStrategy::Refuse),
        model_winner_for(MergeStrategy::PreferNewer)
    );
    assert_ne!(
        model_winner_for(MergeStrategy::PreferNewer),
        model_winner_for(MergeStrategy::FieldUnion)
    );
}
