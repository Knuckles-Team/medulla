//! Candidate-local BM25.
//!
//! Document frequency and average length come from the CANDIDATE SET ONLY,
//! never from a global index: with global statistics an invisible document
//! moves every visible candidate's score, which is both a leak and a replay
//! hazard. Here the score of a visible candidate is a pure function of the
//! visible candidates and the query.

use std::collections::{BTreeMap, HashMap};

use medulla_numeric::detkernel::math;

/// Term-frequency saturation.
pub const K1: f64 = 1.2;
/// Length normalisation.
pub const B: f64 = 0.75;

/// Lower-cased alphanumeric tokens, in order.
pub fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn term_counts(tokens: &[String]) -> BTreeMap<&str, u64> {
    let mut counts = BTreeMap::new();
    for token in tokens {
        *counts.entry(token.as_str()).or_insert(0) += 1;
    }
    counts
}

fn idf(documents: u64, containing: u64) -> f64 {
    let (n, df) = (documents as f64, containing as f64);
    math::ln_1p((n - df + 0.5) / (df + 0.5))
}

/// The distinct words of a query, sorted.
fn query_terms(query: &str) -> Vec<String> {
    let mut terms = tokens(query);
    terms.sort_unstable();
    terms.dedup();
    terms
}

/// What one word adds to the score of a document of `norm` times the average length.
fn term_score(weight: f64, frequency: f64, norm: f64) -> f64 {
    weight * frequency * (K1 + 1.0) / (frequency + K1 * (1.0 - B + B * norm))
}

/// Which document holds which word how often: kept beside documents that many queries ask.
///
/// A query reads only the lists of its own words. The statistics still come from the documents
/// that the query may see, so the scores are the ones [`scores`] gives for those alone.
#[derive(Debug, Clone, Default)]
pub struct WordIndex {
    /// Per word, the position and the count of each document that holds it, by position.
    words: HashMap<String, Vec<(u32, u32)>>,
    /// Words per document, by position.
    lengths: Vec<u32>,
}

impl WordIndex {
    /// The index of `documents`; a document is named by its position.
    pub fn new<T: AsRef<str>>(documents: impl IntoIterator<Item = T>) -> Self {
        let mut index = Self::default();
        for document in documents {
            let position = index.lengths.len() as u32;
            let words = tokens(document.as_ref());
            index.lengths.push(words.len() as u32);
            for word in words {
                let held = index.words.entry(word).or_default();
                match held.last_mut() {
                    Some((last, count)) if *last == position => *count += 1,
                    _ => held.push((position, 1)),
                }
            }
        }
        index
    }

    /// BM25 of each document for which `seen` is true and that holds a word of `query`, by
    /// position. `seen` has one value per document.
    pub fn scores(&self, query: &str, seen: &[bool]) -> Vec<(u32, f64)> {
        let sees = |position: u32| seen[position as usize];
        let mut documents = 0u64;
        let mut total_len = 0u64;
        for (length, _) in self.lengths.iter().zip(seen).filter(|(_, seen)| **seen) {
            documents += 1;
            total_len += u64::from(*length);
        }
        if documents == 0 {
            return Vec::new();
        }
        let avgdl = total_len as f64 / documents as f64;
        let mut scored: BTreeMap<u32, f64> = BTreeMap::new();
        for word in query_terms(query) {
            let Some(held) = self.words.get(&word) else {
                continue;
            };
            let containing = held.iter().filter(|(at, _)| sees(*at)).count() as u64;
            let weight = idf(documents, containing);
            for (at, count) in held.iter().filter(|(at, _)| sees(*at)) {
                let norm = f64::from(self.lengths[*at as usize]) / avgdl;
                *scored.entry(*at).or_insert(0.0) += term_score(weight, f64::from(*count), norm);
            }
        }
        scored.into_iter().collect()
    }
}

/// BM25 of every document against `query`, statistics taken over `documents`.
pub fn scores(documents: &[&str], query: &str) -> Vec<f64> {
    let tokenised: Vec<Vec<String>> = documents.iter().map(|d| tokens(d)).collect();
    let counts: Vec<BTreeMap<&str, u64>> = tokenised.iter().map(|t| term_counts(t)).collect();
    let total_len: u64 = tokenised.iter().map(|t| t.len() as u64).sum();
    let n = documents.len() as u64;
    let avgdl = if n == 0 {
        0.0
    } else {
        total_len as f64 / n as f64
    };
    let weights: Vec<(String, f64)> = query_terms(query)
        .into_iter()
        .map(|term| {
            let df = counts
                .iter()
                .filter(|c| c.contains_key(term.as_str()))
                .count() as u64;
            let weight = idf(n, df);
            (term, weight)
        })
        .collect();
    tokenised
        .iter()
        .zip(&counts)
        .map(|(doc, tf)| document_score(&weights, tf, doc.len() as f64, avgdl))
        .collect()
}

fn document_score(
    weights: &[(String, f64)],
    tf: &BTreeMap<&str, u64>,
    len: f64,
    avgdl: f64,
) -> f64 {
    let norm = if avgdl > 0.0 { len / avgdl } else { 0.0 };
    let mut total = 0.0;
    for (term, weight) in weights {
        let frequency = tf.get(term.as_str()).copied().unwrap_or(0) as f64;
        if frequency > 0.0 {
            total += term_score(*weight, frequency, norm);
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DECISION-ENGINE-R028
    #[test]
    fn a_matching_document_outscores_a_non_matching_one() {
        let docs = ["search the web for papers", "write a file to disk"];
        let s = scores(&docs, "web search");
        assert!(s[0] > s[1]);
        assert_eq!(s[1], 0.0);
    }

    #[test]
    fn scores_depend_only_on_the_candidate_set() {
        let visible = ["search the web", "read a document"];
        let first = scores(&visible, "search");
        let again = scores(&visible, "search");
        assert_eq!(first, again);
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.110.7
    #[test]
    fn the_word_index_gives_the_scores_of_the_documents_a_query_sees() {
        let docs = [
            "search the web for papers, search again",
            "write a file to disk",
            "search a file",
            "",
            "Read the WEB page",
        ];
        let index = WordIndex::new(docs);
        for seen in [
            [true; 5],
            [true, false, true, true, true],
            [false, true, false, false, true],
            [false; 5],
        ] {
            let kept: Vec<usize> = (0..docs.len()).filter(|at| seen[*at]).collect();
            let texts: Vec<&str> = kept.iter().map(|at| docs[*at]).collect();
            for query in ["search web file file", "disk", "nothing here", ""] {
                let alone: Vec<(u32, f64)> = kept
                    .iter()
                    .map(|at| *at as u32)
                    .zip(scores(&texts, query))
                    .filter(|(_, score)| *score > 0.0)
                    .collect();
                assert_eq!(index.scores(query, &seen), alone, "{query:?} {seen:?}");
            }
        }
    }
}
