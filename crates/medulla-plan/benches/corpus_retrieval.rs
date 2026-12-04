//! Corpus grep bench (MEDULLA-FEDERATED-QUERY-R653.6).
//!
//! One `grep_corpus` call scans a 1,000,000-token corpus (2,000 nodes of 500 tokens,
//! 50 tokens a line) for a pattern whose only matches sit in the last nodes, so the
//! scan reads every node before it fills its limit. The gate key `corpus_grep_1m` in
//! `thresholds.json` caps p50 at 4 ms and p99 at 20 ms.
//!
//! `corpus_entity_passages` (MEDULLA-FEDERATED-QUERY-R653.12) times one entity answer: a 2-hop
//! neighbourhood of 50 nodes with 250 stated facts, ranked by BM25 down to 10 passages. The
//! gate keys cap p50 at 15 ms and p99 at 60 ms.
//!
//! Run: `cargo bench -p medulla-plan --bench corpus_retrieval`.

use criterion::{criterion_group, criterion_main, Criterion};
use medulla_plan::corpus_retrieval::{
    dispatch, grep_corpus, CorpusView, FactLink, TextNode, TurnRecord, WeightedNeighbour,
};
use medulla_types::corpus_retrieval::{CorpusMode, CorpusRequest, LineageHop};
use std::collections::BTreeMap;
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

const NEIGHBOURS: usize = 50;
const FACTS_PER_NEIGHBOUR: usize = 5;

/// A walk of `NEIGHBOURS` nodes, each joined to the seed by `FACTS_PER_NEIGHBOUR` stated facts.
struct EntityGraph {
    neighbours: Vec<WeightedNeighbour>,
    nodes: BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
}

impl EntityGraph {
    fn new() -> Self {
        let mut neighbours = Vec::new();
        let mut nodes = BTreeMap::new();
        for n in 0..NEIGHBOURS {
            neighbours.push(WeightedNeighbour {
                node_id: format!("n{n:03}"),
                relationship: "knows".into(),
                weight: 1.0,
                via: vec!["seed".into(), format!("n{n:03}")],
            });
            for f in 0..FACTS_PER_NEIGHBOUR {
                let id = format!("{n:03}-{f}");
                let text = format!("w{} w{} Darcy and Wickham w{}", n * 7, f, (n + f) % 97);
                nodes.insert(
                    format!("knowledge_atom:{id}"),
                    serde_json::json!({
                        "atom_id": id, "kind": "fact", "text": text,
                        "provenance_key": format!("doc-{n}#{f}-{}", f + 40),
                    })
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
                );
            }
        }
        Self { neighbours, nodes }
    }
}

impl CorpusView for EntityGraph {
    fn text_nodes(&self, _label: Option<&str>) -> Vec<TextNode> {
        Vec::new()
    }
    fn neighbours(&self, _entity: &str, _hops: u32) -> Vec<WeightedNeighbour> {
        self.neighbours.clone()
    }
    fn session_turns(&self, _session_id: &str) -> Vec<TurnRecord> {
        Vec::new()
    }
    fn contains(&self, _node_id: &str) -> bool {
        true
    }
    fn sources(&self, _node_id: &str) -> Vec<LineageHop> {
        Vec::new()
    }
    fn fact_links(&self, _from: &str, to: &str) -> Vec<FactLink> {
        let n = to.trim_start_matches('n');
        (0..FACTS_PER_NEIGHBOUR)
            .map(|f| FactLink {
                claim_ids: vec![format!("claim:{n}-{f}")],
                confidence: 0.5,
            })
            .collect()
    }
    fn claim_atoms(&self, claim_id: &str) -> Vec<String> {
        vec![format!(
            "knowledge_atom:{}",
            claim_id.trim_start_matches("claim:")
        )]
    }
    fn node_properties(&self, node_id: &str) -> Option<serde_json::Map<String, serde_json::Value>> {
        self.nodes.get(node_id).cloned()
    }
}

fn bench_entity_passages(c: &mut Criterion) {
    let graph = EntityGraph::new();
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
            let answer = dispatch(black_box(&request), black_box(&graph), 8).expect("entity runs");
            let context = answer.entity.expect("entity context");
            assert_eq!(context.passages.len(), 10);
            black_box(context);
        });
    });
}

criterion_group!(benches, bench_grep, bench_entity_passages);
criterion_main!(benches);
