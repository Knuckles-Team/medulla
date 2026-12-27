//! Forecaster track records (EH-525): a fitted decision head is a probabilistic
//! forecaster, and each independently evaluated execution of a decision it made is one
//! resolved forecast — the head's calibrated probability for the executed option,
//! against whether that option succeeded. The records are scored with proper scoring
//! rules ([`crate::calibration::proper`]); the reputation view reports them per head.

use std::collections::BTreeMap;

use medulla_decision_types::decision::statistical::head::DecisionHeadBody;

use super::features::FeatureMatrix;
use super::head_eval::{read_head, HeadReading};
use medulla_decision_stats_records::decision::refusal::RefusalResult;
use medulla_numeric::detkernel::StatResult;
use medulla_numeric::{
    calibration::binary_proper_scores, calibration::BinCount, calibration::ProbabilityFloor,
    calibration::ProperScores,
};
use medulla_numeric_risk::SampleGate;

/// The head's probability for `executed` over `matrix`, re-read from the record's own
/// inputs; `None` when the head scores without probabilities (a weighted-features head),
/// the row is out of the head's distribution, or `executed` is not a candidate.
pub fn executed_forecast(
    head: &DecisionHeadBody,
    matrix: &FeatureMatrix,
    executed: &str,
) -> RefusalResult<Option<f64>> {
    let HeadReading::InDistribution(evaluated) = read_head(head, matrix)? else {
        return Ok(None);
    };
    let Some(probabilities) = evaluated.probabilities else {
        return Ok(None);
    };
    Ok(matrix
        .candidate_ids
        .iter()
        .position(|c| c == executed)
        .map(|index| probabilities[index]))
}

/// A forecaster's track record: its proper scores, or `None` below the gate.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackRecord {
    pub forecaster: String,
    pub n: u64,
    /// Forecasts whose option succeeded.
    pub successes: u64,
    pub scores: Option<ProperScores>,
}

/// The resolved forecasts of each forecaster, while the log is walked: a probability and an
/// outcome each, never a record.
#[derive(Default)]
pub struct Forecasts(BTreeMap<String, (Vec<f64>, Vec<bool>)>);

impl Forecasts {
    /// Add one resolved forecast of `forecaster`.
    pub fn add(&mut self, forecaster: &str, probability: f64, success: bool) {
        if !self.0.contains_key(forecaster) {
            self.0.insert(forecaster.to_string(), Default::default());
        }
        if let Some((probabilities, outcomes)) = self.0.get_mut(forecaster) {
            probabilities.push(probability);
            outcomes.push(success);
        }
    }

    /// Score every forecaster, in forecaster order; below `gate` a forecaster gets no scores
    /// (a small record is not a track record).
    pub fn track_records(self, gate: SampleGate) -> StatResult<Vec<TrackRecord>> {
        let floor = ProbabilityFloor::new(1e-6)?;
        let bins = BinCount::new(10)?;
        self.0
            .into_iter()
            .map(|(forecaster, (probabilities, outcomes))| {
                let n = probabilities.len() as u64;
                let scores = gate
                    .admits(n)
                    .then(|| binary_proper_scores(&probabilities, &outcomes, floor, bins))
                    .transpose()?;
                Ok(TrackRecord {
                    forecaster,
                    n,
                    successes: outcomes.iter().filter(|&&y| y).count() as u64,
                    scores,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_are_scored_per_forecaster_and_gated() {
        let mut forecasts = Forecasts::default();
        forecasts.add("h1", 0.9, true);
        forecasts.add("h1", 0.8, true);
        forecasts.add("h1", 0.3, false);
        forecasts.add("h2", 0.6, true);
        let records = forecasts
            .track_records(SampleGate::new(2).unwrap())
            .unwrap();
        assert_eq!(records.len(), 2);
        let h1 = records[0].scores.unwrap();
        let brier = (0.01 + 0.04 + 0.09) / 3.0;
        assert!((h1.brier - brier).abs() < 1e-12);
        assert_eq!(records[1].n, 1);
        assert!(
            records[1].scores.is_none(),
            "one forecast is below the gate"
        );
    }
}
