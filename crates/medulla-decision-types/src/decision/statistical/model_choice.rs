//! The model and the reasoning setting a `route` question chose as one option
//! (MEDULLA-DECISION-ENGINE-R039.4).

use serde::{Deserialize, Serialize};

use medulla_decision_statistical_types::decision::numeric::QuantisedValue;
use medulla_method_contract::reasoning::ReasoningSetting;

/// Where an expected cost comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ExpectedCostBasis {
    /// The mean cost of a call in the usage ledger of the tenant.
    Observed,
    /// The cost the profile of the model declares.
    Declared,
}

/// The chosen model with the one setting it is called with. An expected value
/// that is not known is absent and never zero.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ModelChoice {
    /// The chosen option of the question.
    pub option_id: String,
    /// The model profile the option names; absent when the tenant has none for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_profile: Option<String>,
    /// The revision of the profile that was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_digest: Option<String>,
    /// The setting, the wish it follows from and the reason.
    pub reasoning: ReasoningSetting,
    /// Every value the model takes and the policy allows, from the least to the most.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_values: Vec<String>,
    /// What the ranking expects of this option.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_quality: Option<QuantisedValue>,
    /// The expected cost of one call, in micro-units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_cost_micros: Option<u64>,
    /// Where the expected cost comes from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_basis: Option<ExpectedCostBasis>,
    /// The declared 95th percentile of the duration of one call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_ms: Option<u32>,
}
