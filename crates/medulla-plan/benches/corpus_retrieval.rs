//! Corpus grep bench (MEDULLA-FEDERATED-QUERY-R653.6).
//!
//! One `grep_corpus` call scans a 1,000,000-token corpus (2,000 nodes of 500 tokens,
//! 50 tokens a line) for a pattern whose only matches sit in the last nodes, so the
//! scan reads every node before it fills its limit. The gate key `corpus_grep_1m` in
//! `thresholds.json` caps p50 at 4 ms and p99 at 20 ms.
//!
//! `corpus_entity_passages` (MEDULLA-FEDERATED-QUERY-R653.12) times one served entity answer
//! over a generated graph of 1,000,000 triples: the 2-hop walk, the fact index, 60 stated facts
//! ranked by BM25 down to 10 passages. The gate keys cap p50 at 15 ms and p99 at 60 ms.
//!
//! Run: `cargo bench -p medulla-plan --bench corpus_retrieval`.

use criterion::{criterion_group, criterion_main, Criterion};
use medulla_graph_core::graph::GraphCore;
use medulla_method_contract::corpus_retrieval::{CorpusMode, CorpusRequest};
use medulla_plan::corpus_core_view::{CoreView, WalkParams};
use medulla_plan::corpus_retrieval::{dispatch, grep_corpus, TextNode};
use std::hint::black_box;

const NODES: usize = 2_000;
const TOKENS_PER_NODE: usize = 500;
const TOKENS_PER_LINE: usize = 50;
const LIMIT: usize = 20;

fn node(n: usize) -> TextNode {
    let mut body = String::with_capacity(TOKENS_PER_NODE * 7);
    for token in 0..TOKENS_PER_NODE {
        if token > 0 {
            body.push(if token % TOKENS_PER_LINE == 0 {
                '\n'
            } else {
                ' '
            });
        }
        if n >= NODES - 10 && token == 7 {
            body.push_str("needle_marker");
        } else {
            body.push_str(&format!("w{}", (n * 31 + token) % 9973));
        }
    }
    TextNode {
        node_id: format!("node-{n:05}"),
        fields: vec![("body".to_string(), body)],
    }
}

fn bench_grep(c: &mut Criterion) {
    let corpus: Vec<TextNode> = (0..NODES).map(node).collect();
    c.bench_function("corpus_grep_1m", |b| {
        b.iter(|| {
            let found = grep_corpus(black_box(r"needle_\w+"), black_box(&corpus), LIMIT)
                .expect("pattern compiles");
            assert_eq!(found.len(), 10);
            black_box(found);
        });
    });
}

const NODES_IN_GRAPH: usize = 250_000;
const TRIPLES: usize = 1_000_000;
const SEED_FACTS: usize = 60;

fn blob(value: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&value).expect("encodes")
}

/// A graph of `TRIPLES` edges over `NODES_IN_GRAPH` nodes. The seed holds `SEED_FACTS` stated
/// facts, each with its provenance, claim, atom and document.
fn entity_graph() -> GraphCore {
    let core = GraphCore::new();
    for n in 0..NODES_IN_GRAPH {
        core.add_node(
            format!("n{n}"),
            blob(serde_json::json!({"type": "Entity", "name": format!("entity {n}")})),
        );
    }
    core.add_node(
        "seed".into(),
        blob(serde_json::json!({"type": "Man", "name": "Darcy"})),
    );
    // A deterministic scatter: every node gets edges to pseudo-random others.
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % NODES_IN_GRAPH as u64) as usize
    };
    for _ in 0..TRIPLES - SEED_FACTS {
        let (a, b) = (next(), next());
        core.add_edge(
            format!("n{a}"),
            format!("n{b}"),
            blob(serde_json::json!({"relationship": "knows", "weight": 0.5})),
        )
        .expect("edge is added");
    }
    for f in 0..SEED_FACTS {
        let (target, document) = (format!("n{}", next()), format!("doc-{f}"));
        let sentence = format!("Darcy and Wickham met entity {f} at Meryton.");
        core.add_node(
            document.clone(),
            blob(serde_json::json!({"type": "Document", "body": sentence})),
        );
        core.add_edge(
            "seed".into(),
            target.clone(),
            blob(serde_json::json!({"relationship": "knows", "weight": 1.0})),
        )
        .expect("edge is added");
        core.add_node(
            format!("fact_provenance:{f}"),
            blob(serde_json::json!({
                "type": "FactProvenance", "subject": "seed", "object": target,
                "claim_ids": [format!("candidate_claim:{f}")], "confidence": 0.8,
            })),
        );
        core.add_node(
            format!("candidate_claim:{f}"),
            blob(serde_json::json!({"type": "CandidateClaim", "documents": [document]})),
        );
        core.add_node(
            format!("knowledge_atom:{f}"),
            blob(serde_json::json!({
                "type": "KnowledgeAtom", "atom_id": format!("{f}"), "kind": "fact",
                "text": format!("seed knows {target}"),
                "provenance_key": format!("{document}#0-{}", sentence.len()),
            })),
        );
        core.add_edge(
            format!("knowledge_atom:{f}"),
            format!("candidate_claim:{f}"),
            blob(serde_json::json!({"relationship": "atom_of"})),
        )
        .expect("edge is added");
    }
    core
}

fn bench_entity_passages(c: &mut Criterion) {
    let core = entity_graph();
    let walk = WalkParams {
        fanout: 20,
        decay: 0.5,
    };
    let request = CorpusRequest {
        mode: CorpusMode::Entity,
        pattern: Some("Darcy and Wickham".into()),
        label: None,
        entity: Some("seed".into()),
        session_id: None,
        answer_ref: None,
        limit: 50,
        passage_limit: 10,
    };
    c.bench_function("corpus_entity_passages", |b| {
        b.iter(|| {
            // The handler builds one view per request, so the fact index is part of the cost.
            let view = CoreView::new(black_box(&core), walk);
            let answer = dispatch(black_box(&request), &view, 8).expect("entity runs");
            let context = answer.entity.expect("entity context");
            assert_eq!(context.passages.len(), 10);
            black_box(context);
        });
    });
}

criterion_group!(benches, bench_grep, bench_entity_passages);
criterion_main!(benches);
