//! The policy under which the units of an indexed repository are enriched
//! (MEDULLA-INCREMENTAL-VIEWS-R018.8). It is read once when the server starts: a changed setting
//! takes effect with the next start, for the indexes that are committed after it.

/// What an operator allows: the policy, the model, and the units of compute one source may use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryEnrichmentPolicy {
    /// The SHA-256 of the policy, as hexadecimal digits.
    pub digest: String,
    /// The SHA-256 of the model that may be used.
    pub model_digest: String,
    /// The units one source starts with.
    pub budget_units: u64,
    /// The units one source may reach, top-ups included.
    pub max_total_units: u64,
    /// What one unit of content costs.
    pub unit_cost: u64,
}

impl RepositoryEnrichmentPolicy {
    /// The policy of `MEDULLA_REPOSITORY_ENRICHMENT_*`. None of its settings is no policy; a
    /// part of them, or an invalid one, refuses every index with the reason. A server reads them
    /// at its start and not again.
    pub fn from_env() -> Result<Option<Self>, String> {
        let names = [
            "MEDULLA_REPOSITORY_ENRICHMENT_POLICY_DIGEST",
            "MEDULLA_REPOSITORY_ENRICHMENT_MODEL_DIGEST",
            "MEDULLA_REPOSITORY_ENRICHMENT_BUDGET_UNITS",
            "MEDULLA_REPOSITORY_ENRICHMENT_UNIT_COST",
        ];
        let values: Vec<_> = names
            .iter()
            .map(|name| match std::env::var(name) {
                Ok(value) => Ok(Some(value)),
                Err(std::env::VarError::NotPresent) => Ok(None),
                Err(std::env::VarError::NotUnicode(_)) => {
                    Err("CONFLICT: repository enrichment policy is not UTF-8".to_string())
                }
            })
            .collect::<Result<_, _>>()?;
        if values.iter().all(Option::is_none) {
            return Ok(None);
        }
        if values.iter().any(Option::is_none) {
            return Err("CONFLICT: repository enrichment policy is incomplete".into());
        }
        let value = |index: usize| values[index].as_deref().unwrap_or_default();
        let valid_digest =
            |value: &str| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit());
        if !valid_digest(value(0)) || !valid_digest(value(1)) {
            return Err("CONFLICT: repository enrichment policy/model digest is invalid".into());
        }
        let budget_units = value(2)
            .parse::<u64>()
            .map_err(|_| "CONFLICT: repository enrichment budget is invalid")?;
        let unit_cost = value(3)
            .parse::<u64>()
            .map_err(|_| "CONFLICT: repository enrichment unit cost is invalid")?;
        if budget_units == 0 || unit_cost == 0 || unit_cost > budget_units {
            return Err("CONFLICT: repository enrichment budget is invalid".into());
        }
        // This ceiling is committed with the source policy revision. Changing
        // an environment variable later cannot authorize a larger top-up.
        let max_total_units = match std::env::var("MEDULLA_REPOSITORY_ENRICHMENT_MAX_BUDGET_UNITS")
        {
            Ok(value) => value
                .parse::<u64>()
                .map_err(|_| "CONFLICT: repository enrichment maximum budget is invalid")?,
            Err(std::env::VarError::NotPresent) => budget_units,
            Err(std::env::VarError::NotUnicode(_)) => {
                return Err("CONFLICT: repository enrichment maximum budget is not UTF-8".into());
            }
        };
        if max_total_units < budget_units {
            return Err("CONFLICT: repository enrichment maximum budget is below its seed".into());
        }
        Ok(Some(Self {
            digest: value(0).into(),
            model_digest: value(1).into(),
            budget_units,
            max_total_units,
            unit_cost,
        }))
    }
}
