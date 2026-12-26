//! The ports of mention resolution (MEDULLA-UNIFIED-DATA-PLANE-R030.6).
//!
//! Resolution of an extracted mention needs candidates from the held graph, which the gateway
//! ranks, and scoring and link writing, which the decide and query crates own. This crate sits
//! below all of them, so it declares what it needs as traits and the server assembly injects
//! the implementations. `resolve_mentions` and `apply_resolution` take these ports and never
//! name a handler crate.

use std::collections::{BTreeMap, BTreeSet};

use medulla_index_types::entity_resolution::{
    normalize_name, token_similarity, CandidateGenerator, MatchFeatures, Mention,
    ResolutionCandidate, ResolutionKnobs,
};

use super::ontology_admission::LabelResolver;

/// One held node a generator offered for a mention, with every generator that offered it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedCandidate {
    /// The held node's id.
    pub node_id: String,
    /// The generators that found it.
    pub generators: BTreeSet<CandidateGenerator>,
}

/// What the generators found for one mention.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GeneratedCandidates {
    /// The union of the generators' nodes, one entry per node id, in node id order.
    pub candidates: Vec<GeneratedCandidate>,
    /// Generators that could not run, such as an unavailable semantic index. Resolution goes on
    /// with the others (MEDULLA-UNIFIED-DATA-PLANE-R030.10).
    pub unavailable: Vec<CandidateGenerator>,
}

/// The held side of a candidate pair, as the features need it.
#[derive(Debug, Clone, PartialEq)]
pub struct HeldNode {
    /// The node's label (`name` or `rdfs:label`).
    pub label: String,
    /// Whether the node's class is equal to, a subclass of or a superclass of the mention's
    /// class (the closure of MEDULLA-INGEST-WORKER-R701.9).
    pub class_compatible: bool,
    /// The node's values of the mention's functional properties, by property.
    pub attributes: BTreeMap<String, String>,
    /// The node's embedding, when it has one.
    pub embedding: Option<Vec<f32>>,
}

/// The identity step of admission: the IRI of a mention of a class and label, or `None`.
pub type MentionResolver<'a> = Box<dyn Fn(&str, &str) -> Option<String> + 'a>;

/// The candidate generators of resolution and the identity step of admission, which the server
/// assembly injects (MEDULLA-UNIFIED-DATA-PLANE-R030.6). This crate sits below every crate that
/// can read the held graph, so it names what it needs here.
pub trait CandidateSource {
    /// The top `k` nodes of each generator for `mention`, unioned and deduped by node id.
    fn candidates(&self, mention: &Mention, k: usize) -> GeneratedCandidates;

    /// The held node `node_id` as the features of a pair with `mention` need it.
    fn describe(&self, node_id: &str, mention: &Mention) -> Option<HeldNode>;

    /// The entity resolver admission calls for each mention of a batch of `tenant`: the IRI of a
    /// mention of a class and label, or `None` to take the hashed core-namespace IRI. The default
    /// is the [`LabelResolver`] of MEDULLA-INGEST-WORKER-R921.4, so a source that finds nothing
    /// leaves admission as it was.
    fn resolver<'a>(&'a self, tenant: &str) -> MentionResolver<'a> {
        let labels = LabelResolver::new(tenant);
        Box::new(move |class, label| labels.resolve(class, label))
    }
}

/// Builds the candidate source of one graph. The server assembly binds one factory at startup
/// ([`bind_candidate_source`]); admission asks it for the source of the core it is admitting into.
pub trait CandidateSourceFactory: Send + Sync {
    /// The source over `core`.
    fn source<'a>(
        &self,
        core: &'a medulla_graph_core::graph::GraphCore,
    ) -> Box<dyn CandidateSource + 'a>;
}

static BOUND_SOURCE: std::sync::OnceLock<std::sync::Arc<dyn CandidateSourceFactory>> =
    std::sync::OnceLock::new();

/// Bind the process-wide candidate source factory; `Err` when one is already bound.
pub fn bind_candidate_source(
    factory: std::sync::Arc<dyn CandidateSourceFactory>,
) -> Result<(), &'static str> {
    BOUND_SOURCE
        .set(factory)
        .map_err(|_| "a candidate source is already bound")
}

/// The candidate source of `core`: the bound factory's, else [`NoCandidates`].
pub fn candidate_source<'a>(
    core: &'a medulla_graph_core::graph::GraphCore,
) -> Box<dyn CandidateSource + 'a> {
    match BOUND_SOURCE.get() {
        Some(factory) => factory.source(core),
        None => Box::new(NoCandidates),
    }
}

/// The source that holds no graph: it offers no candidate and resolves by label alone. It is the
/// default of a build that injects no other source.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoCandidates;

impl CandidateSource for NoCandidates {
    fn candidates(&self, _mention: &Mention, _k: usize) -> GeneratedCandidates {
        GeneratedCandidates::default()
    }
    fn describe(&self, _node_id: &str, _mention: &Mention) -> Option<HeldNode> {
        None
    }
}

/// Scores the feature rows of candidate pairs with one calibrated probability each. The server
/// assembly injects the `resolve_entity` decision family as this port; this crate adds no scorer.
pub trait PairScorer {
    /// One probability per row of `pairs`, in order.
    fn score(&self, pairs: &[MatchFeatures]) -> Vec<f64>;
}

/// What a resolution writes and reads. `write_link` is implemented by the one writer of
/// `owl:sameAs` that `ApproveEntityLink` also uses.
pub trait ResolutionSink {
    /// Link `left` and `right` by `owl:sameAs` under `approval`.
    fn write_link(&self, left: &str, right: &str, approval: &LinkApproval) -> Result<(), String>;
    /// Write the inactive proposal node of a pair (`entity_link_proposal:<pair digest>`).
    fn write_proposal(&self, left: &str, right: &str, probability: f64) -> Result<(), String>;
    /// Write a `ConflictingValue` node.
    fn write_conflict(&self, conflict: &ValueConflict) -> Result<(), String>;
    /// Whether a revocation node exists for the pair.
    fn read_revocation(&self, left: &str, right: &str) -> bool;
}

/// The approval stored on an `owl:sameAs` edge (MEDULLA-UNIFIED-DATA-PLANE-R030.7).
#[derive(Debug, Clone, PartialEq)]
pub enum LinkApproval {
    /// A person approved the link.
    Person {
        /// The approver.
        approver: String,
    },
    /// The auto-link policy approved it.
    Policy {
        /// The knob that licensed it (`entity_link.auto_link_min`).
        knob: String,
        /// The probability at the time.
        probability: f64,
        /// The decision record of the scoring.
        decision_ref: String,
    },
}

/// A functional property on which the mention and the held node disagree.
#[derive(Debug, Clone, PartialEq)]
pub struct ValueConflict {
    /// The held node.
    pub node: String,
    /// The property.
    pub property: String,
    /// The value the node held.
    pub held_value: String,
    /// The value the mention offered.
    pub offered_value: String,
    /// The offering source.
    pub offered_source: String,
    /// Whether the offered value replaces the held one (the offering source outranks the holder).
    pub replaced: bool,
}

/// What `resolve_mentions` found for one mention: its candidates, best first.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedMention {
    /// The scored candidates, best first, at most `candidate_k`.
    pub candidates: Vec<ResolutionCandidate>,
}

/// What `resolve_mentions` found for a batch.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Resolution {
    /// One entry per mention, in order.
    pub mentions: Vec<ResolvedMention>,
    /// Times a generator could not run and was dropped.
    pub generator_unavailable: u32,
}

fn cosine(a: &[f32], b: &[f32]) -> Option<f64> {
    if a.is_empty() || a.len() != b.len() {
        return None;
    }
    let (mut dot, mut na, mut nb) = (0.0f64, 0.0f64, 0.0f64);
    for (x, y) in a.iter().zip(b) {
        dot += f64::from(*x) * f64::from(*y);
        na += f64::from(*x) * f64::from(*x);
        nb += f64::from(*y) * f64::from(*y);
    }
    (na > 0.0 && nb > 0.0).then(|| dot / (na.sqrt() * nb.sqrt()))
}

fn features_of(mention: &Mention, held: &HeldNode) -> MatchFeatures {
    let (mut agree, mut conflict) = (0u32, 0u32);
    for (property, offered) in &mention.attributes {
        if let Some(held_value) = held.attributes.get(property) {
            if held_value == offered {
                agree += 1;
            } else {
                conflict += 1;
            }
        }
    }
    MatchFeatures {
        name_similarity: token_similarity(
            &normalize_name(&mention.label),
            &normalize_name(&held.label),
        ),
        class_compatible: held.class_compatible,
        attribute_agreement: agree,
        attribute_conflicts: conflict,
        embedding_cosine: match (&mention.embedding, &held.embedding) {
            (Some(a), Some(b)) => cosine(a, b),
            _ => None,
        },
    }
}

/// Resolve `mentions` against the held graph (MEDULLA-UNIFIED-DATA-PLANE-R030.6): the three
/// generators of `source`, the features of each pair, one calibrated probability per pair from
/// `scorer`, and the class of `knobs`. A pair whose classes are not compatible is a
/// `NonMatch` without scoring. A pair the `sink` holds a revocation of is a `NonMatch`, so a
/// revoked link is never made again (MEDULLA-UNIFIED-DATA-PLANE-R030.8). Nothing is written.
pub fn resolve_mentions(
    source: &dyn CandidateSource,
    scorer: &dyn PairScorer,
    sink: &dyn ResolutionSink,
    knobs: &ResolutionKnobs,
    mentions: &[Mention],
) -> Resolution {
    let k = usize::try_from(knobs.candidate_k).unwrap_or(usize::MAX);
    let mut out = Resolution::default();
    for (mention_index, mention) in mentions.iter().enumerate() {
        let generated = source.candidates(mention, k);
        out.generator_unavailable += u32::try_from(generated.unavailable.len()).unwrap_or(u32::MAX);
        let mut rows: Vec<(GeneratedCandidate, MatchFeatures, Option<f64>)> = Vec::new();
        for candidate in generated.candidates {
            let Some(held) = source.describe(&candidate.node_id, mention) else {
                continue;
            };
            let features = features_of(mention, &held);
            let fixed = (!features.class_compatible
                || sink.read_revocation(&mention.label, &candidate.node_id))
            .then_some(0.0);
            rows.push((candidate, features, fixed));
        }
        let to_score: Vec<MatchFeatures> = rows
            .iter()
            .filter(|row| row.2.is_none())
            .map(|row| row.1.clone())
            .collect();
        let mut scores = scorer.score(&to_score).into_iter();
        let mut candidates: Vec<ResolutionCandidate> = rows
            .into_iter()
            .map(|(candidate, features, fixed)| {
                let probability = fixed
                    .unwrap_or_else(|| scores.next().unwrap_or(0.0))
                    .clamp(0.0, 1.0);
                ResolutionCandidate {
                    mention_index,
                    node_id: candidate.node_id,
                    generators: candidate.generators,
                    features,
                    probability,
                    class: knobs.classify(probability),
                }
            })
            .collect();
        candidates.sort_by(|a, b| {
            b.probability
                .partial_cmp(&a.probability)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.node_id.cmp(&b.node_id))
        });
        candidates.truncate(k);
        out.mentions.push(ResolvedMention { candidates });
    }
    out
}

/// What happened to one mention.
#[derive(Debug, Clone, PartialEq)]
pub enum MentionOutcome {
    /// The mention reuses the held node's IRI.
    Linked {
        /// The held node.
        node_id: String,
    },
    /// A probable match is waiting for a person.
    Pending {
        /// The held node.
        node_id: String,
    },
    /// The mention keeps its own node.
    Distinct,
}

/// The counts of `apply_resolution` (the `ResolutionReport` of MEDULLA-UNIFIED-DATA-PLANE-R030.9).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolutionReport {
    /// Mentions that linked.
    pub linked: u32,
    /// Mentions with a pending proposal.
    pub pending: u32,
    /// Mentions that kept their own node.
    pub distinct: u32,
    /// Value conflicts recorded.
    pub conflicts: u32,
    /// Generators dropped because they were unavailable.
    pub generator_unavailable: u32,
}

/// What `apply_resolution` needs besides the resolution.
pub struct ApplyContext<'a> {
    /// Where the writes go.
    pub sink: &'a dyn ResolutionSink,
    /// The thresholds.
    pub knobs: &'a ResolutionKnobs,
    /// The batch's mentions, in the order of the resolution.
    pub mentions: &'a [Mention],
    /// The node a mention already had of its own, by mention index.
    pub mention_has_own_node: &'a dyn Fn(usize) -> Option<String>,
    /// The held value of a property of a node.
    pub held_values: &'a dyn Fn(&str, &str) -> Option<String>,
    /// Whether the offering source outranks the holding source for a node and property
    /// (`select_sources`, MEDULLA-SRC-AUTH-R004).
    pub outranks: &'a dyn Fn(&str, &str, &str) -> bool,
    /// The decision record of the scoring.
    pub decision_ref: &'a str,
}

/// Act on a resolution (MEDULLA-UNIFIED-DATA-PLANE-R030.7): the best candidate of a mention at or
/// above `auto_link_min` links, one in `[match_min, auto_link_min)` becomes a pending proposal,
/// and anything lower leaves the mention distinct. No held node or value is overwritten: a
/// functional property on which the mention differs keeps the held value as a `ValueConflict`
/// record, and the offered value replaces it only when `outranks(offered_source, node, property)`
/// holds, in which case the replaced value is still recorded. Writes go through `sink`.
/// `mention_has_own_node` says whether the mention already had a node of its own, in which case
/// the link is written; otherwise the mention takes the held IRI and no edge is needed.
pub fn apply_resolution(
    ctx: &ApplyContext<'_>,
    resolution: &Resolution,
) -> Result<(Vec<MentionOutcome>, ResolutionReport), String> {
    let ApplyContext {
        sink,
        knobs,
        mentions,
        mention_has_own_node,
        held_values,
        outranks,
        decision_ref,
    } = ctx;
    let mut report = ResolutionReport {
        generator_unavailable: resolution.generator_unavailable,
        ..ResolutionReport::default()
    };
    let mut outcomes = Vec::new();
    for (index, resolved) in resolution.mentions.iter().enumerate() {
        let mention = &mentions[index];
        let best = resolved.candidates.first();
        let outcome = match best {
            Some(best) if best.probability >= knobs.auto_link_min => {
                if let Some(own) = mention_has_own_node(index) {
                    sink.write_link(
                        &own,
                        &best.node_id,
                        &LinkApproval::Policy {
                            knob: "entity_link.auto_link_min".to_string(),
                            probability: best.probability,
                            decision_ref: decision_ref.to_string(),
                        },
                    )?;
                }
                for (property, offered) in &mention.attributes {
                    let Some(held) = held_values(&best.node_id, property) else {
                        continue;
                    };
                    if &held != offered {
                        sink.write_conflict(&ValueConflict {
                            node: best.node_id.clone(),
                            property: property.clone(),
                            held_value: held,
                            offered_value: offered.clone(),
                            offered_source: mention.source_connector.clone(),
                            replaced: outranks(&mention.source_connector, &best.node_id, property),
                        })?;
                        report.conflicts += 1;
                    }
                }
                report.linked += 1;
                MentionOutcome::Linked {
                    node_id: best.node_id.clone(),
                }
            }
            Some(best) if best.probability >= knobs.match_min => {
                sink.write_proposal(&mention.label, &best.node_id, best.probability)?;
                report.pending += 1;
                MentionOutcome::Pending {
                    node_id: best.node_id.clone(),
                }
            }
            _ => {
                report.distinct += 1;
                MentionOutcome::Distinct
            }
        };
        outcomes.push(outcome);
    }
    Ok((outcomes, report))
}

/// Merge per-generator hits into one candidate per node id, in node id order.
pub fn union_candidates(
    hits: impl IntoIterator<Item = (CandidateGenerator, Vec<String>)>,
) -> Vec<GeneratedCandidate> {
    let mut by_node: std::collections::BTreeMap<String, BTreeSet<CandidateGenerator>> =
        std::collections::BTreeMap::new();
    for (generator, nodes) in hits {
        for node in nodes {
            by_node.entry(node).or_default().insert(generator);
        }
    }
    by_node
        .into_iter()
        .map(|(node_id, generators)| GeneratedCandidate {
            node_id,
            generators,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Held(BTreeMap<&'static str, HeldNode>);

    impl CandidateSource for Held {
        fn candidates(&self, mention: &Mention, _k: usize) -> GeneratedCandidates {
            let hits = self
                .0
                .iter()
                .filter(|(_, node)| {
                    node.label
                        .split(' ')
                        .any(|w| mention.label.to_lowercase().contains(w))
                })
                .map(|(id, _)| (*id).to_string())
                .collect();
            GeneratedCandidates {
                candidates: union_candidates([(CandidateGenerator::FullText, hits)]),
                unavailable: vec![CandidateGenerator::Vector],
            }
        }
        fn describe(&self, node_id: &str, _mention: &Mention) -> Option<HeldNode> {
            self.0.get(node_id).cloned()
        }
    }

    /// Scores by name similarity alone, so the test controls the probabilities.
    struct ByName;
    impl PairScorer for ByName {
        fn score(&self, pairs: &[MatchFeatures]) -> Vec<f64> {
            pairs.iter().map(|p| p.name_similarity).collect()
        }
    }

    #[derive(Default)]
    struct Sink {
        links: RefCell<Vec<(String, String, LinkApproval)>>,
        proposals: RefCell<Vec<(String, String)>>,
        conflicts: RefCell<Vec<ValueConflict>>,
        revoked: Vec<(String, String)>,
    }
    impl ResolutionSink for Sink {
        fn write_link(&self, l: &str, r: &str, a: &LinkApproval) -> Result<(), String> {
            self.links
                .borrow_mut()
                .push((l.into(), r.into(), a.clone()));
            Ok(())
        }
        fn write_proposal(&self, l: &str, r: &str, _p: f64) -> Result<(), String> {
            self.proposals.borrow_mut().push((l.into(), r.into()));
            Ok(())
        }
        fn write_conflict(&self, c: &ValueConflict) -> Result<(), String> {
            self.conflicts.borrow_mut().push(c.clone());
            Ok(())
        }
        fn read_revocation(&self, l: &str, r: &str) -> bool {
            self.revoked.iter().any(|(a, b)| a == l && b == r)
        }
    }

    fn held(label: &str, compatible: bool, born: &str) -> HeldNode {
        HeldNode {
            label: label.into(),
            class_compatible: compatible,
            attributes: BTreeMap::from([("born".to_string(), born.to_string())]),
            embedding: None,
        }
    }

    fn mention(label: &str, born: &str) -> Mention {
        Mention {
            label: label.into(),
            class_iri: "Man".into(),
            attributes: BTreeMap::from([("born".to_string(), born.to_string())]),
            embedding: None,
            source_connector: "documents".into(),
        }
    }

    const KNOBS: ResolutionKnobs = ResolutionKnobs {
        candidate_k: 5,
        auto_link_min: 0.9,
        match_min: 0.5,
        nonmatch_max: 0.2,
    };

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.6
    #[test]
    fn the_default_resolver_is_the_label_resolver() {
        let resolver = NoCandidates.resolver("t1");
        let first = resolver("Man", "Bob").expect("hashed identity");
        assert_eq!(Some(first), LabelResolver::new("t1").resolve("Man", "Bob"));
        // Every class a label is mentioned with names the one individual.
        assert_eq!(resolver("Woman", "Bob"), resolver("Man", "Bob"));
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.6
    #[test]
    fn three_generators_union_and_class_gate() {
        let graph = Held(BTreeMap::from([
            ("darcy", held("fitzwilliam darcy", true, "1777")),
            ("org-darcy", held("fitzwilliam darcy", false, "1777")),
        ]));
        let sink = Sink::default();
        let found = resolve_mentions(
            &graph,
            &ByName,
            &sink,
            &KNOBS,
            &[mention("Fitzwilliam Darcy", "1777")],
        );
        let candidates = &found.mentions[0].candidates;
        assert_eq!(candidates[0].node_id, "darcy");
        assert_eq!(format!("{:?}", candidates[0].class), "Match");
        let gated = &candidates[1];
        assert_eq!(gated.node_id, "org-darcy");
        assert_eq!(
            gated.probability, 0.0,
            "an incompatible class is not scored"
        );
        assert_eq!(format!("{:?}", gated.class), "NonMatch");
        assert_eq!(
            found.generator_unavailable, 1,
            "a dropped generator is counted"
        );
        assert!(sink.links.borrow().is_empty(), "resolving writes nothing");
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.7
    #[test]
    fn auto_link_pending_and_existing_value_wins_unless_outranked() {
        let graph = Held(BTreeMap::from([
            ("darcy", held("fitzwilliam darcy", true, "1777")),
            ("lizzy", held("elizabeth bennet", true, "1792")),
        ]));
        let mentions = [
            mention("Fitzwilliam Darcy", "1778"),
            mention("Elizabeth", "1792"),
            mention("Stranger", "1800"),
        ];
        let sink = Sink::default();
        let found = resolve_mentions(&graph, &ByName, &sink, &KNOBS, &mentions);
        let own = |index: usize| (index == 0).then(|| "mention-0".to_string());
        let held_values = |node: &str, property: &str| {
            graph
                .0
                .get(node)
                .and_then(|n| n.attributes.get(property).cloned())
        };
        let (outcomes, report) = apply_resolution(
            &ApplyContext {
                sink: &sink,
                knobs: &KNOBS,
                mentions: &mentions,
                mention_has_own_node: &own,
                held_values: &held_values,
                outranks: &|_, _, _| false,
                decision_ref: "decision:1",
            },
            &found,
        )
        .unwrap();
        assert_eq!(
            outcomes,
            vec![
                MentionOutcome::Linked {
                    node_id: "darcy".into()
                },
                MentionOutcome::Pending {
                    node_id: "lizzy".into()
                },
                MentionOutcome::Distinct,
            ]
        );
        assert_eq!(
            (
                report.linked,
                report.pending,
                report.distinct,
                report.conflicts
            ),
            (1, 1, 1, 1)
        );
        let links = sink.links.borrow();
        assert_eq!(
            (links[0].0.as_str(), links[0].1.as_str()),
            ("mention-0", "darcy")
        );
        assert!(matches!(links[0].2, LinkApproval::Policy { .. }));
        let conflicts = sink.conflicts.borrow();
        assert_eq!(conflicts[0].held_value, "1777", "the held value stays");
        assert_eq!(conflicts[0].offered_value, "1778");
        assert!(!conflicts[0].replaced);
        drop(conflicts);

        // An outranking source replaces the value, and the conflict record keeps the old one.
        let sink = Sink::default();
        apply_resolution(
            &ApplyContext {
                sink: &sink,
                knobs: &KNOBS,
                mentions: &mentions,
                mention_has_own_node: &own,
                held_values: &held_values,
                outranks: &|source, _, _| source == "documents",
                decision_ref: "decision:2",
            },
            &found,
        )
        .unwrap();
        assert!(sink.conflicts.borrow()[0].replaced);
        assert_eq!(sink.conflicts.borrow()[0].held_value, "1777");
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.8
    #[test]
    fn a_revoked_pair_is_never_linked_again() {
        let graph = Held(BTreeMap::from([(
            "darcy",
            held("fitzwilliam darcy", true, "1777"),
        )]));
        let sink = Sink {
            revoked: vec![("Fitzwilliam Darcy".into(), "darcy".into())],
            ..Sink::default()
        };
        let found = resolve_mentions(
            &graph,
            &ByName,
            &sink,
            &KNOBS,
            &[mention("Fitzwilliam Darcy", "1777")],
        );
        assert_eq!(found.mentions[0].candidates[0].probability, 0.0);
        let one = [mention("Fitzwilliam Darcy", "1777")];
        let (outcomes, _) = apply_resolution(
            &ApplyContext {
                sink: &sink,
                knobs: &KNOBS,
                mentions: &one,
                mention_has_own_node: &|_| Some("m".into()),
                held_values: &|_, _| None,
                outranks: &|_, _, _| false,
                decision_ref: "decision:3",
            },
            &found,
        )
        .unwrap();
        assert_eq!(outcomes, vec![MentionOutcome::Distinct]);
        assert!(sink.links.borrow().is_empty());
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.6
    #[test]
    fn union_dedupes_by_node_and_keeps_every_generator() {
        let merged = union_candidates([
            (CandidateGenerator::Blocking, vec!["b".into(), "a".into()]),
            (CandidateGenerator::FullText, vec!["a".into(), "c".into()]),
            (CandidateGenerator::Vector, vec!["a".into()]),
        ]);
        let ids: Vec<&str> = merged.iter().map(|c| c.node_id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b", "c"]);
        assert_eq!(merged[0].generators.len(), 3);
        assert_eq!(merged[1].generators.len(), 1);
    }
}
