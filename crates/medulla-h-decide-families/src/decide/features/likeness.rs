//! How like a question is to the texts that describe something, without a trained model
//! (MEDULLA-DECISION-ENGINE-R134.111.31).
//!
//! The likeness to one text is the share of the question that the text speaks of, each word by
//! its rarity among all texts, and to a small part the share of the text that the question speaks
//! of. A word that no text has weighs most, so a question about something else stays low however
//! many common words it shares.

use std::collections::{BTreeMap, BTreeSet};

use super::capability_text::content_words;

/// The part of the likeness that the share of the question makes; the share of the text makes the
/// rest and puts the closer of two texts first.
const QUESTION_PART: f64 = 0.85;

fn words(text: &str) -> BTreeSet<String> {
    content_words(text).into_iter().collect()
}

/// The best likeness of `question` to one of the texts of each entry, from 0 to 1, with the
/// position of that text. An entry that shares no word with the question has none.
pub fn likeness(question: &str, entries: &[Vec<&str>]) -> Vec<Option<(f64, usize)>> {
    let asked = words(question);
    let texts: Vec<Vec<BTreeSet<String>>> = entries
        .iter()
        .map(|entry| entry.iter().map(|text| words(text)).collect())
        .collect();
    let mut holders: BTreeMap<&str, u32> = BTreeMap::new();
    for entry in &texts {
        let all: BTreeSet<&str> = entry.iter().flatten().map(String::as_str).collect();
        for word in all {
            *holders.entry(word).or_default() += 1;
        }
    }
    let count = entries.len() as f64;
    let weight = |word: &str| {
        let holding = f64::from(holders.get(word).copied().unwrap_or(0));
        1.0 + ((count + 1.0) / (holding + 1.0)).ln()
    };
    let total = |set: &BTreeSet<String>| set.iter().map(|word| weight(word)).sum::<f64>();
    let whole = total(&asked);
    texts
        .iter()
        .map(|entry| {
            let mut best: Option<(f64, usize)> = None;
            for (at, text) in entry.iter().enumerate() {
                let shared: f64 = asked.intersection(text).map(|word| weight(word)).sum();
                if shared == 0.0 {
                    continue;
                }
                let score =
                    QUESTION_PART * shared / whole + (1.0 - QUESTION_PART) * shared / total(text);
                if best.is_none_or(|(have, _)| score > have) {
                    best = Some((score, at));
                }
            }
            best
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLOOR: f64 = 0.5;

    /// Eight workflows as an installation may have them, each with a summary and two questions.
    fn library() -> Vec<Vec<&'static str>> {
        vec![
            vec![
                "Compare the quarterly revenue of the business units with the plan",
                "How did revenue develop this quarter against the plan?",
                "Which business unit missed its revenue target?",
            ],
            vec![
                "Find the root cause of an incident from logs, metrics and recent deployments",
                "Why did the checkout service fail last night?",
                "Which deployment caused the outage?",
            ],
            vec![
                "Review a supplier contract for risks and deadlines",
                "Which clauses of this contract are risky?",
                "When can we cancel the contract with this supplier?",
            ],
            vec![
                "Plan the capacity of the cluster for the next months",
                "When does the cluster run out of memory?",
                "How many nodes do we need next year?",
            ],
            vec![
                "Answer a customer complaint with the history of the order",
                "Why has the order of this customer not arrived?",
                "What can we offer the customer for the late delivery?",
            ],
            vec![
                "Screen applicants for an open position",
                "Which applicants fit the open position best?",
                "Whom should we invite for an interview?",
            ],
            vec![
                "Check which services are affected by a security vulnerability",
                "Are we affected by this vulnerability?",
                "Which services use the vulnerable library?",
            ],
            vec![
                "Write the weekly report of a project from its tickets",
                "What did the project finish this week?",
                "Which tickets of the project are blocked?",
            ],
        ]
    }

    fn best(question: &str) -> Option<(usize, f64)> {
        let scores = likeness(question, &library());
        let mut found: Vec<(usize, f64)> = scores
            .iter()
            .enumerate()
            .filter_map(|(at, score)| score.map(|(score, _)| (at, score)))
            .collect();
        found.sort_by(|a, b| b.1.total_cmp(&a.1));
        let (first, second) = (found.first()?, found.get(1).map_or(0.0, |next| next.1));
        (first.1 >= FLOOR && first.1 - second >= 0.05).then_some(*first)
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.111.31
    #[test]
    fn a_question_in_other_words_finds_its_workflow() {
        for (question, workflow) in [
            ("How did the revenue develop against the plan?", 0),
            (
                "Did any business unit miss the revenue target this quarter?",
                0,
            ),
            ("What caused the outage of the checkout service?", 1),
            ("Are there risky clauses in the supplier contract?", 2),
            ("When will the cluster be out of memory?", 3),
            ("The order of a customer has not arrived, why?", 4),
            ("Which applicants should we interview for the position?", 5),
            ("Is any of our services affected by the vulnerability?", 6),
            ("Which tickets of the project are blocked this week?", 7),
        ] {
            let found = best(question);
            assert_eq!(
                found.map(|(at, _)| at),
                Some(workflow),
                "{question}: {found:?}"
            );
        }
        let same = best("Which deployment caused the outage?").unwrap();
        assert!((same.1 - 1.0).abs() < 1e-9, "{same:?}");
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.111.31
    #[test]
    fn a_question_about_something_else_finds_none() {
        for question in [
            "What will the weather be like tomorrow in the mountains?",
            "How many vacation days are left this quarter?",
            "Which restaurant near the office is open next Friday?",
            "Translate the user manual of the coffee machine",
            "Who won the match last night?",
            "Can you order new chairs for the office?",
            "What?",
            "",
        ] {
            assert_eq!(best(question), None, "{question}");
        }
        // One registration alone gives no stronger answer than many.
        let alone = [vec!["Which deployment caused the outage?"]];
        let other = likeness("Which outage insurance covers the office?", &alone)[0];
        assert!(other.is_some_and(|(score, _)| score < FLOOR), "{other:?}");
    }
}
