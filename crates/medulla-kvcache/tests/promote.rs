//! MEDULLA-DURABLE-KERNEL-R083.9.3 and R042.8: the attention predictor's selection,
//! hysteresis, replay and session eviction, and the benchmark's trace.

use medulla_kvcache::{
    AttentionReport, BlockMass, KvTierError, PromoteKnobs, PromotionPlan, PromotionPredictor,
};

#[path = "../benches/promote/trace.rs"]
mod trace;

fn hash(i: usize) -> String {
    format!("b{i:03}")
}

fn report(step: u64, capacity: u32, resident: &[usize], masses: &[f32]) -> AttentionReport {
    AttentionReport {
        model_id: "m".into(),
        model_version: "r1".into(),
        step,
        capacity_blocks: capacity,
        resident: resident.iter().map(|&i| hash(i)).collect(),
        blocks: masses
            .iter()
            .enumerate()
            .map(|(i, &mass)| BlockMass {
                hash: hash(i),
                mass,
            })
            .collect(),
    }
}

fn indices(hashes: &[String]) -> Vec<usize> {
    hashes.iter().map(|h| h[1..].parse().unwrap()).collect()
}

fn knobs() -> PromoteKnobs {
    PromoteKnobs {
        neighbor_radius: 0,
        sink_blocks: 1,
        recent_blocks: 2,
        ..PromoteKnobs::default()
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R083.9.3
#[test]
fn plan_keeps_sinks_and_recent_ranks_by_ema_and_respects_capacity() {
    let mut predictor = PromotionPredictor::new();
    let mut masses = vec![0.0f32; 20];
    masses[5] = 9.0;
    masses[12] = 7.0;
    masses[8] = 3.0;
    let plan = predictor
        .observe("s", &report(1, 5, &[], &masses), &knobs(), 0)
        .unwrap();
    // The sink (0) and the two recent blocks (18, 19) come first; the two strongest
    // blocks take the rest of the capacity, in token order in the plan.
    assert_eq!(indices(&plan.promote), vec![0, 5, 12, 18, 19]);
    assert!(plan.demote.is_empty());
    assert_eq!(plan.step, 1);

    // Neighbours follow each ranked block while capacity remains.
    let with_neighbours = PromoteKnobs {
        neighbor_radius: 1,
        ..knobs()
    };
    let mut other = PromotionPredictor::new();
    let plan = other
        .observe("s", &report(1, 8, &[], &masses), &with_neighbours, 0)
        .unwrap();
    assert_eq!(indices(&plan.promote), vec![0, 4, 5, 6, 11, 12, 18, 19]);

    // The capacity is never exceeded, even above the block count.
    let mut third = PromotionPredictor::new();
    let plan = third
        .observe("s", &report(1, 1_000, &[], &masses), &knobs(), 0)
        .unwrap();
    assert_eq!(plan.promote.len(), 20);

    // The average, not the last mass, ranks: a block hot for two steps beats one hot now.
    let mut ema = PromotionPredictor::new();
    let mut steady = vec![0.0f32; 10];
    steady[4] = 10.0;
    ema.observe("s", &report(1, 4, &[], &steady), &knobs(), 0)
        .unwrap();
    let mut flip = vec![0.0f32; 10];
    flip[6] = 10.0;
    let plan = ema
        .observe("s", &report(2, 4, &[], &flip), &knobs(), 1)
        .unwrap();
    assert!(
        indices(&plan.promote).contains(&4),
        "the earlier hot block keeps half its average: {plan:?}"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R083.9.3
#[test]
fn hysteresis_keeps_a_near_tie_resident_and_same_step_replays_the_plan() {
    let mut predictor = PromotionPredictor::new();
    // Block 3 is resident at 0.95 of block 7's mass: within the 0.1 hysteresis it stays.
    let mut masses = vec![0.0f32; 12];
    masses[3] = 0.95;
    masses[7] = 1.0;
    let knobs = PromoteKnobs {
        sink_blocks: 0,
        recent_blocks: 0,
        ..knobs()
    };
    let plan = predictor
        .observe("s", &report(1, 1, &[3], &masses), &knobs, 0)
        .unwrap();
    assert!(
        plan.promote.is_empty() && plan.demote.is_empty(),
        "{plan:?}"
    );

    // At 0.8 the newcomer wins and the resident block is demoted.
    let mut other = PromotionPredictor::new();
    masses[3] = 0.8;
    let plan = other
        .observe("s", &report(1, 1, &[3], &masses), &knobs, 0)
        .unwrap();
    assert_eq!(indices(&plan.promote), vec![7]);
    assert_eq!(indices(&plan.demote), vec![3]);

    // The same step answers the stored plan, whatever the new masses say.
    let (again, replayed) = other
        .observe_with_replay("s", &report(1, 1, &[], &[5.0; 12]), &knobs, 1)
        .unwrap();
    assert!(replayed);
    assert_eq!(again, plan);

    // A lower step is stale, and another model identity is refused; neither changes the
    // session.
    let before = other.session("s").unwrap().last_step();
    assert_eq!(
        other.observe("s", &report(0, 1, &[], &masses), &knobs, 2),
        Err(KvTierError::AttentionStepStale)
    );
    let mut foreign = report(5, 1, &[], &masses);
    foreign.model_version = "r2".into();
    assert_eq!(
        other.observe("s", &foreign, &knobs, 2),
        Err(KvTierError::ModelVersionMismatch)
    );
    assert_eq!(other.session("s").unwrap().last_step(), before);

    // A report that breaks a bound is refused before any state is kept.
    let mut fresh = PromotionPredictor::new();
    let mut bad = report(1, 1, &[], &masses);
    bad.blocks[2].mass = f32::NAN;
    assert_eq!(
        fresh.observe("s", &bad, &knobs, 0),
        Err(KvTierError::AttentionReportInvalid)
    );
    bad.blocks[2].mass = -1.0;
    assert_eq!(
        fresh.observe("s", &bad, &knobs, 0),
        Err(KvTierError::AttentionReportInvalid)
    );
    assert_eq!(
        fresh.observe("s", &report(1, 1, &[99], &masses), &knobs, 0),
        Err(KvTierError::AttentionReportInvalid)
    );
    assert_eq!(fresh.session_count(), 0);
}

// spec: MEDULLA-DURABLE-KERNEL-R083.9.3
#[test]
fn idle_and_overflow_sessions_are_evicted() {
    let knobs = PromoteKnobs {
        sessions_max: 2,
        session_idle_ms: 1_000,
        ..knobs()
    };
    let masses = [1.0f32; 6];
    let mut predictor = PromotionPredictor::new();
    for (now, session) in [(0, "a"), (10, "b")] {
        predictor
            .observe(session, &report(1, 2, &[], &masses), &knobs, now)
            .unwrap();
    }
    assert_eq!(predictor.session_count(), 2);
    // A third session evicts the least recently touched one.
    predictor
        .observe("c", &report(1, 2, &[], &masses), &knobs, 20)
        .unwrap();
    assert!(predictor.session("a").is_none());
    assert!(predictor.session("b").is_some() && predictor.session("c").is_some());

    // A session idle past the limit is dropped; the next report starts it afresh, so
    // step 1 is no longer stale.
    predictor
        .observe("c", &report(1, 2, &[], &masses), &knobs, 1_021)
        .unwrap();
    assert!(predictor.session("b").is_none(), "b idled out");
    assert_eq!(predictor.session_count(), 1);

    // Ending a session clears it, tally included.
    predictor.charge("c", 10, None, &knobs, 1_022).unwrap();
    assert_eq!(predictor.session("c").unwrap().bytes(), 10);
    assert!(predictor.end("c"));
    assert!(!predictor.end("c"));
    assert_eq!(predictor.session_count(), 0);
}

// spec: MEDULLA-DURABLE-KERNEL-R042.8
#[test]
fn trace_is_deterministic_and_the_oracle_recall_is_computed() {
    let spec = trace::TraceSpec {
        blocks: 512,
        steps: 120,
        hot_set: 32,
        ..trace::TraceSpec::default()
    };
    let a = trace::generate(&spec);
    let b = trace::generate(&spec);
    assert_eq!(
        a.masses, b.masses,
        "the fixed seed makes the trace repeatable"
    );
    assert_eq!(spec.seed, 0x5eed);
    let other = trace::generate(&trace::TraceSpec { seed: 1, ..spec });
    assert_ne!(a.masses, other.masses);

    let oracle = a.oracle_top(10, 32, 16);
    assert_eq!(oracle.len(), 32);
    let mut chosen = vec![false; spec.blocks];
    for &index in &oracle {
        chosen[index] = true;
    }
    assert_eq!(trace::recall(&chosen, &oracle), 1.0);
    assert_eq!(trace::recall(&vec![false; spec.blocks], &oracle), 0.0);

    // A predictor following the trace covers most of the oracle at every step.
    let hashes = trace::hashes(spec.blocks);
    let knobs = PromoteKnobs {
        neighbor_radius: 0,
        ..PromoteKnobs::default()
    };
    let mut predictor = PromotionPredictor::new();
    let mut held = vec![false; spec.blocks];
    let mut worst: f64 = 1.0;
    for (step, masses) in a.masses.iter().enumerate().take(100) {
        let report = AttentionReport {
            model_id: "m".into(),
            model_version: "r1".into(),
            step: step as u64,
            capacity_blocks: 32,
            resident: hashes
                .iter()
                .zip(&held)
                .filter(|(_, held)| **held)
                .map(|(hash, _)| hash.clone())
                .collect(),
            blocks: hashes
                .iter()
                .zip(masses)
                .map(|(hash, &mass)| BlockMass {
                    hash: hash.clone(),
                    mass,
                })
                .collect(),
        };
        let PromotionPlan {
            promote, demote, ..
        } = predictor
            .observe("t", &report, &knobs, step as u64)
            .unwrap();
        for hash in demote {
            held[hashes.binary_search(&hash).unwrap()] = false;
        }
        for hash in promote {
            held[hashes.binary_search(&hash).unwrap()] = true;
        }
        worst = worst.min(trace::recall(&held, &a.oracle_top(step, 32, 16)));
    }
    assert!(worst >= 0.80, "worst recall {worst}");
}
