//! Which connector a class belongs to: the one whose namespace it is in, whichever pack came first
//! (MEDULLA-TYPED-PACKS-R106.26).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// How many classes of [`RefusedClasses`] are named.
pub const MAX_REFUSED_CLASSES: usize = 32;

/// A class that the ontology of a pack declares in the namespace of another connector. The catalog
/// of the pack does not say that it is a class; everything else of the pack stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RefusedClass {
    /// The IRI of the class.
    pub class: String,
    /// The connector that holds its namespace.
    pub held_by: String,
}

/// The refused classes of one pack.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RefusedClasses {
    /// How many there are.
    pub count: u64,
    /// The first [`MAX_REFUSED_CLASSES`] of them.
    pub classes: Vec<RefusedClass>,
}

impl RefusedClasses {
    /// Whether the pack declares no class of another connector.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

/// How the classes of one pack were judged against the connectors that existed then.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClassClaims {
    /// Each refused class with the connector that holds its namespace.
    pub refused: BTreeMap<String, String>,
    /// The namespaces of classes that neither the pack's connector nor another one holds. A
    /// connector that holds one of them makes the judgement outdated.
    pub open: BTreeSet<String>,
}

impl ClassClaims {
    /// Judge the `classes` that the pack of `connector` declares against all `connectors`.
    pub fn judge<'a>(
        connector: &str,
        classes: impl IntoIterator<Item = &'a str>,
        connectors: &[String],
    ) -> Self {
        let mut claims = Self::default();
        for class in classes {
            let Some(namespace) = namespace_of(class) else {
                continue;
            };
            if holds_namespace(connector, &namespace) {
                continue;
            }
            let holder = connectors
                .iter()
                .find(|other| holds_namespace(other, &namespace));
            if let Some(holder) = holder {
                claims.refused.insert(class.to_string(), holder.clone());
            } else {
                claims.open.insert(namespace);
            }
        }
        claims
    }

    /// What a status shows of the refused classes.
    pub fn refused_classes(&self) -> RefusedClasses {
        let named = self.refused.iter().take(MAX_REFUSED_CLASSES);
        RefusedClasses {
            count: self.refused.len() as u64,
            classes: named
                .map(|(class, held_by)| RefusedClass {
                    class: class.clone(),
                    held_by: held_by.clone(),
                })
                .collect(),
        }
    }
}

/// Whether `namespace` is that of `connector`: its whole name, or its first words. The letter case
/// of the name does not count.
pub fn holds_namespace(connector: &str, namespace: &str) -> bool {
    format!("{}-", connector.to_ascii_lowercase()).starts_with(&format!("{namespace}-"))
}

/// Where the vocabulary of the engine and those of its connectors are.
const ONTOLOGY_ROOT: &str = "https://knuckles-team.github.io/ontology/";
/// The parts of [`ONTOLOGY_ROOT`] that the ontology of the engine is made of. No connector holds
/// one, whatever its name.
const ENGINE_NAMESPACES: [&str; 16] = [
    "catalog",
    "concept",
    "concept-scheme",
    "connector-pack",
    "connector-seed",
    "core",
    "data-platform",
    "downtime-work",
    "identity-metadata",
    "infrastructure",
    "pillar",
    "placement",
    "reasoning",
    "sdd-spec",
    "swarm",
    "virtual-graph",
];

/// Whether `class` is in the engine's own vocabulary, where the pack of `connector` declares
/// none: under [`ONTOLOGY_ROOT`], and neither under `connector/` nor in a namespace there that
/// the connector holds.
pub fn is_of_the_engine(connector: &str, class: &str) -> bool {
    let Some(rest) = class.strip_prefix(ONTOLOGY_ROOT) else {
        return false;
    };
    let namespace = rest.split_once('#').map(|(namespace, _)| namespace);
    let of_the_connector = namespace.is_some_and(|namespace| {
        !ENGINE_NAMESPACES.contains(&namespace) && holds_namespace(connector, namespace)
    });
    !rest.starts_with("connector/") && !of_the_connector
}

/// The last part of the IRI before the class itself, in small letters.
fn namespace_of(class: &str) -> Option<String> {
    let rest = class
        .strip_prefix("https://")
        .or_else(|| class.strip_prefix("http://"))?;
    let (namespace, local) = rest.rsplit_once(['#', '/'])?;
    let namespace = namespace.rsplit('/').next().unwrap_or(namespace);
    (!local.is_empty()).then(|| namespace.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    // spec: MEDULLA-TYPED-PACKS-R106.26
    #[test]
    fn a_connector_declares_in_its_own_namespace_and_never_in_one_of_the_engine() {
        let class = |namespace: &str| format!("{ONTOLOGY_ROOT}{namespace}#Dashboard");
        assert!(!is_of_the_engine("demo-mcp", &class("demo")));
        assert!(!is_of_the_engine("demo-mcp", &class("connector/other")));
        assert!(!is_of_the_engine(
            "demo-mcp",
            "https://example.org/demo#Dashboard"
        ));
        assert!(is_of_the_engine("other-mcp", &class("demo")));
        assert!(is_of_the_engine("catalog-mcp", &class("catalog")));

        // The list is the one the ontology of the engine shows.
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../medulla-core/ontology");
        let mut shown = BTreeSet::new();
        for file in std::fs::read_dir(folder).unwrap() {
            let text = std::fs::read_to_string(file.unwrap().path()).unwrap_or_default();
            let after = text.split(ONTOLOGY_ROOT).skip(1);
            let named = after.filter_map(|rest| {
                let end = rest.find(|c: char| !(c.is_ascii_lowercase() || c == '-'))?;
                rest[end..]
                    .starts_with('#')
                    .then(|| rest[..end].to_string())
            });
            shown.extend(named);
        }
        assert_eq!(shown, ENGINE_NAMESPACES.map(String::from).into());
    }

    // spec: MEDULLA-TYPED-PACKS-R106.26
    #[test]
    fn a_class_belongs_to_the_connector_that_holds_its_namespace() {
        let own = "https://example.org/connector/demo#Order";
        let foreign = "https://example.org/connector/Orders#Order";
        let judge =
            |others: &[&str]| ClassClaims::judge("demo-mcp", [own, foreign], &names(others));

        let alone = judge(&["demo-mcp", "billing"]);
        assert!(alone.refused.is_empty() && alone.refused_classes().is_empty());
        assert_eq!(alone.open, BTreeSet::from(["orders".to_string()]));
        assert!(alone
            .open
            .iter()
            .any(|open| holds_namespace("ORDERS-API", open)));

        let taken = judge(&["demo-mcp", "ORDERS-API"]);
        assert!(taken.open.is_empty());
        let refused = taken.refused_classes();
        assert_eq!(refused.count, 1);
        assert_eq!(refused.classes[0].class, foreign);
        assert_eq!(refused.classes[0].held_by, "ORDERS-API");
        // A name that only begins with the same letters holds nothing.
        assert!(!holds_namespace("ordersystem", "orders"));
    }
}
