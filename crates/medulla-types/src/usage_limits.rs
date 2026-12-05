//! The usage query limit the engine publishes (MEDULLA-ORCH-VOCAB-R820.3).
//!
//! `UsageLiveLimits` answers the p95 of one `RunMetrics` query, the size of the run-trace set it
//! was measured under and the workload and boundary of that measurement. Every value comes from
//! engine configuration; a value that is unset is refused, never defaulted.

use serde::{Deserialize, Serialize};

/// The unit of `query_p95_ms`.
pub const USAGE_LIMITS_UNIT: &str = "ms";

/// The usage limits as the engine publishes them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct UsageLiveLimitsAnswer {
    /// Revision of the profile the limits belong to; above 0.
    pub profile_revision: u64,
    pub contract_revision: String,
    /// The workload the limit was measured under.
    pub workload: String,
    /// The size of the run-trace set the limit was measured under; above 0.
    pub dataset_rows: u64,
    /// The p95 of one `RunMetrics` query; positive and finite.
    pub query_p95_ms: f64,
    /// Always [`USAGE_LIMITS_UNIT`].
    pub unit: String,
    /// Where the measurement starts and stops.
    pub measurement_boundary: String,
}

/// The configured values the answer is built from; `None` or zero is unset.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsageLimitsConfig {
    pub profile_revision: u64,
    pub contract_revision: String,
    pub workload: Option<String>,
    pub measurement_boundary: Option<String>,
    pub dataset_rows: u64,
    pub query_p95_ms: f64,
}

/// Build the answer, or refuse `USAGE_LIMITS_UNSET` naming the knob that is not set.
pub fn answer_from(config: &UsageLimitsConfig) -> Result<UsageLiveLimitsAnswer, String> {
    let unset = |knob: &str| {
        format!("USAGE_LIMITS_UNSET: knob {knob} is not set; the engine publishes no default limit")
    };
    let text = |value: &Option<String>, knob: &str| match value.as_deref() {
        Some(text) if !text.trim().is_empty() => Ok(text.to_string()),
        _ => Err(unset(knob)),
    };
    if !(config.query_p95_ms.is_finite() && config.query_p95_ms > 0.0) {
        return Err(unset("usage.query_p95_ms"));
    }
    if config.dataset_rows == 0 {
        return Err(unset("usage.dataset_rows"));
    }
    let workload = text(&config.workload, "usage.workload")?;
    let measurement_boundary = text(&config.measurement_boundary, "usage.measurement_boundary")?;
    Ok(UsageLiveLimitsAnswer {
        profile_revision: config.profile_revision.max(1),
        contract_revision: config.contract_revision.clone(),
        workload,
        dataset_rows: config.dataset_rows,
        query_p95_ms: config.query_p95_ms,
        unit: USAGE_LIMITS_UNIT.to_string(),
        measurement_boundary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configured() -> UsageLimitsConfig {
        UsageLimitsConfig {
            profile_revision: 2,
            contract_revision: "usage-limits-1".into(),
            workload: Some("run-trace-metrics".into()),
            measurement_boundary: Some("handler entry to response".into()),
            dataset_rows: 100_000,
            query_p95_ms: 250.0,
        }
    }

    // spec: MEDULLA-ORCH-VOCAB-R820.3
    #[test]
    fn a_configured_profile_is_published_as_set() {
        let answer = answer_from(&configured()).unwrap();
        assert_eq!(answer.query_p95_ms, 250.0);
        assert_eq!(answer.dataset_rows, 100_000);
        assert_eq!(answer.unit, "ms");
        assert_eq!(answer.workload, "run-trace-metrics");
    }

    // spec: MEDULLA-ORCH-VOCAB-R820.3
    #[test]
    fn every_unset_value_refuses_by_name_and_nothing_is_defaulted() {
        type Break = fn(&mut UsageLimitsConfig);
        let cases: [(&str, Break); 5] = [
            ("usage.query_p95_ms", |c| c.query_p95_ms = 0.0),
            ("usage.query_p95_ms", |c| c.query_p95_ms = f64::NAN),
            ("usage.dataset_rows", |c| c.dataset_rows = 0),
            ("usage.workload", |c| c.workload = None),
            ("usage.measurement_boundary", |c| {
                c.measurement_boundary = Some("  ".into())
            }),
        ];
        for (knob, unset) in cases {
            let mut config = configured();
            unset(&mut config);
            let refused = answer_from(&config).unwrap_err();
            assert!(refused.starts_with("USAGE_LIMITS_UNSET"), "{refused}");
            assert!(refused.contains(knob), "{refused}");
        }
        assert!(answer_from(&UsageLimitsConfig::default()).is_err());
    }
}
