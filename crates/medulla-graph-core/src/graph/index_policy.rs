//! The bounded-index policy of one [`GraphCore`], read once at composition
//! (MEDULLA-CONTRACT-R076.1): the process environment is consulted by
//! [`IndexPolicy::from_env`] and by nothing on a query path, so a test injects
//! a policy instead of mutating the environment.

/// Default cap on the number of distinct property keys ever indexed.
pub const DEFAULT_MAX_INDEXED_PROPERTIES: usize = 32;
/// Default cap on the number of distinct JSONPaths ever indexed
/// (CONCEPT:MEDULLA-KG.compute.json-deep-indexing).
pub const DEFAULT_MAX_INDEXED_JSON_PATHS: usize = 64;

/// How many property keys and JSONPaths a graph indexes, and which it indexes eagerly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexPolicy {
    /// Cap on distinct indexed property keys (`MEDULLA_MAX_INDEXED_PROPERTIES`).
    pub max_properties: usize,
    /// Property keys indexed eagerly on the first build (`MEDULLA_INDEXED_PROPERTIES`).
    pub property_seeds: Vec<String>,
    /// Cap on distinct indexed JSONPaths (`MEDULLA_MAX_INDEXED_JSON_PATHS`).
    pub max_json_paths: usize,
    /// JSONPaths indexed eagerly on the first build (`MEDULLA_INDEXED_JSON_PATHS`).
    pub json_path_seeds: Vec<String>,
}

impl Default for IndexPolicy {
    /// The built-in defaults with no seeds; it never reads the environment.
    fn default() -> Self {
        Self {
            max_properties: DEFAULT_MAX_INDEXED_PROPERTIES,
            property_seeds: Vec::new(),
            max_json_paths: DEFAULT_MAX_INDEXED_JSON_PATHS,
            json_path_seeds: Vec::new(),
        }
    }
}

impl IndexPolicy {
    /// Resolve the policy from the process environment. A composition root calls this
    /// once; `0`, an empty value or a malformed one falls back to the default rather
    /// than disabling the index.
    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Resolve the policy from an injected variable lookup.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Self {
        let limit = |key: &str, default: usize| {
            lookup(key)
                .and_then(|raw| raw.trim().parse::<usize>().ok())
                .filter(|value| *value > 0)
                .unwrap_or(default)
        };
        let seeds = |key: &str| {
            lookup(key)
                .map(|raw| {
                    raw.split(',')
                        .map(str::trim)
                        .filter(|k| !k.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        Self {
            max_properties: limit(
                "MEDULLA_MAX_INDEXED_PROPERTIES",
                DEFAULT_MAX_INDEXED_PROPERTIES,
            ),
            property_seeds: seeds("MEDULLA_INDEXED_PROPERTIES"),
            max_json_paths: limit(
                "MEDULLA_MAX_INDEXED_JSON_PATHS",
                DEFAULT_MAX_INDEXED_JSON_PATHS,
            ),
            json_path_seeds: seeds("MEDULLA_INDEXED_JSON_PATHS"),
        }
    }
}
