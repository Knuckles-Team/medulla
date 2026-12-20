//! The catalog write guard (MEDULLA-TYPED-PACKS-R108.4).
//!
//! Two refusals run over the triples of one catalog write before it commits, so a
//! refused write changes nothing. The guard is pure: the caller supplies the
//! class hierarchy test, the markings the writer holds and the marking table of
//! person fields, and the guard decides.
//!
//! * `ASSET_CLASS_ORPHAN`: a catalog node typed with a `cat:` class that is not
//!   under `cat:Asset`.
//! * `FIELD_MARKED`: a field of a `cat:PersonAsset` node carries a marking the writer
//!   does not hold.
//!
//! A node with no owner is not refused here: [`crate::emit`] commits it flagged
//! `owner_missing`, and the stewardship report lists it.

use std::collections::BTreeSet;

use medulla_identity_core_types_relations::tenancy::Marking;

use crate::emit::{Object, Triple, ASSET_NODE_PREFIX, CAT, OWNER_MISSING_FLAG};

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
/// The wire code of an orphan asset class.
pub const ASSET_CLASS_ORPHAN: &str = "ASSET_CLASS_ORPHAN";
/// The wire code of a catalog batch over the size bound.
pub const CATALOG_BATCH_TOO_LARGE: &str = "CATALOG_BATCH_TOO_LARGE";
/// The wire code of a field the writer is not cleared for.
pub const FIELD_MARKED: &str = "FIELD_MARKED";

/// Why a catalog write was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CatalogGuardError {
    /// A catalog node is typed with a class that is not under `cat:Asset`.
    #[error("ASSET_CLASS_ORPHAN: node {node} has class {class}, which is not under cat:Asset")]
    AssetClassOrphan {
        /// The refused node.
        node: String,
        /// Its class IRI.
        class: String,
    },
    /// A catalog batch holds more triples than `catalog.onboard_batch_max_triples`.
    #[error("CATALOG_BATCH_TOO_LARGE: the batch holds {triples} triples, over the bound of {max}")]
    BatchTooLarge {
        /// Triples in the batch.
        triples: usize,
        /// The bound.
        max: usize,
    },
    /// A person field carries a marking the writer does not hold.
    #[error("FIELD_MARKED: field {predicate} of {node} carries marking {marking}, which the writer does not hold")]
    FieldMarked {
        /// The person node.
        node: String,
        /// The marked field.
        predicate: String,
        /// The marking the writer lacks.
        marking: String,
    },
}

impl CatalogGuardError {
    /// The registered `ServerErrorCode` token for this refusal.
    pub fn code(&self) -> &'static str {
        match self {
            Self::AssetClassOrphan { .. } => ASSET_CLASS_ORPHAN,
            Self::FieldMarked { .. } => FIELD_MARKED,
            Self::BatchTooLarge { .. } => CATALOG_BATCH_TOO_LARGE,
        }
    }
}

/// What the caller knows about the write: the class hierarchy, the writer's
/// clearance and the marking of each person field.
#[derive(Clone, Copy)]
pub struct CatalogGuardContext<'a> {
    /// True when the class IRI is `cat:Asset` or a subclass of it in the composed schema.
    pub is_asset_class: &'a dyn Fn(&str) -> bool,
    /// The markings the writer holds.
    pub held: &'a BTreeSet<Marking>,
    /// The marking of one field of a `cat:PersonAsset` node, when it has one.
    pub field_marking: &'a dyn Fn(&str) -> Option<Marking>,
}

/// Refuse a catalog batch of more than `max` triples. A write that declares no `cat:` asset node
/// is not a catalog batch and is never refused here. A batch declares an asset when any of its
/// triples types a subject with a `cat:`-prefixed class, wherever the subject's IRI lives
/// (MEDULLA-TYPED-PACKS-R106.4 names no subject restriction).
pub fn check_batch_size(triples: &[Triple], max: usize) -> Result<(), CatalogGuardError> {
    let declares_asset = triples.iter().any(|t| {
        t.predicate == RDF_TYPE && matches!(&t.object, Object::Iri(class) if class.starts_with(CAT))
    });
    if declares_asset && triples.len() > max {
        return Err(CatalogGuardError::BatchTooLarge {
            triples: triples.len(),
            max,
        });
    }
    Ok(())
}

/// Check the triples of one catalog write. The first refusal wins and nothing is
/// written by this function either way.
pub fn check_catalog_write(
    triples: &[Triple],
    context: &CatalogGuardContext<'_>,
) -> Result<(), CatalogGuardError> {
    let person = format!("{CAT}PersonAsset");
    let persons: BTreeSet<&str> = triples
        .iter()
        .filter(|t| t.predicate == RDF_TYPE && t.object == Object::Iri(person.clone()))
        .map(|t| t.subject.as_str())
        .collect();
    for triple in triples {
        if triple.predicate != RDF_TYPE || !triple.subject.starts_with(ASSET_NODE_PREFIX) {
            continue;
        }
        if let Object::Iri(class) = &triple.object {
            if class.starts_with(CAT) && !(context.is_asset_class)(class) {
                return Err(CatalogGuardError::AssetClassOrphan {
                    node: triple.subject.clone(),
                    class: class.clone(),
                });
            }
        }
    }
    for triple in triples {
        if triple.predicate == RDF_TYPE || !persons.contains(triple.subject.as_str()) {
            continue;
        }
        if let Some(marking) = (context.field_marking)(&triple.predicate) {
            if !context.held.contains(&marking) {
                return Err(CatalogGuardError::FieldMarked {
                    node: triple.subject.clone(),
                    predicate: triple.predicate.clone(),
                    marking: marking.as_str().to_string(),
                });
            }
        }
    }
    Ok(())
}

/// The `owner_missing` flag triples for the asset nodes of one write that name
/// no owner.
///
/// An asset node is declared in the write by an `rdf:type` triple of a `cat:`
/// class on a minted asset subject. When the write carries no `cat:hasOwner` for
/// it and no `owner_missing` flag, the node commits flagged `owner_missing`, as
/// [`crate::emit::emit_asset`] does, so the stewardship report lists it. The
/// write is never refused for a missing owner.
pub fn flag_ownerless(triples: &[Triple]) -> Vec<Triple> {
    let has_owner = format!("{CAT}hasOwner");
    let flag = format!("{CAT}flag");
    let mut declared: BTreeSet<&str> = BTreeSet::new();
    for triple in triples {
        let typed_cat = matches!(&triple.object, Object::Iri(class) if class.starts_with(CAT));
        if triple.predicate == RDF_TYPE
            && typed_cat
            && triple.subject.starts_with(ASSET_NODE_PREFIX)
        {
            declared.insert(triple.subject.as_str());
        }
    }
    let settled: BTreeSet<&str> = triples
        .iter()
        .filter(|t| {
            t.predicate == has_owner
                || (t.predicate == flag && t.object == Object::Literal(OWNER_MISSING_FLAG.into()))
        })
        .map(|t| t.subject.as_str())
        .collect();
    declared
        .difference(&settled)
        .map(|subject| Triple {
            subject: (*subject).to_string(),
            predicate: flag.clone(),
            object: Object::Literal(OWNER_MISSING_FLAG.to_string()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marking(value: &str) -> Marking {
        Marking::new(value).expect("valid marking")
    }

    fn typed(subject: &str, class: &str) -> Triple {
        Triple {
            subject: subject.to_string(),
            predicate: RDF_TYPE.to_string(),
            object: Object::Iri(class.to_string()),
        }
    }

    fn field(subject: &str, predicate: &str) -> Triple {
        Triple {
            subject: subject.to_string(),
            predicate: predicate.to_string(),
            object: Object::Literal("value".to_string()),
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R108.4
    #[test]
    fn orphan_class_and_marked_person_field_are_refused_and_held_marking_passes() {
        let held: BTreeSet<Marking> = [marking("internal")].into();
        let email = format!("{CAT}email");
        let is_asset = |class: &str| {
            class == format!("{CAT}ProductAsset") || class == format!("{CAT}PersonAsset")
        };
        let field_marking = |predicate: &str| (predicate == email).then(|| marking("pii"));
        let context = CatalogGuardContext {
            is_asset_class: &is_asset,
            held: &held,
            field_marking: &field_marking,
        };
        let product = format!("{ASSET_NODE_PREFIX}product:p1");
        let person = format!("{ASSET_NODE_PREFIX}person:alice");

        let ok = vec![typed(&product, &format!("{CAT}ProductAsset"))];
        assert_eq!(check_catalog_write(&ok, &context), Ok(()));

        let orphan = vec![typed(&product, &format!("{CAT}Widget"))];
        let error = check_catalog_write(&orphan, &context).unwrap_err();
        assert_eq!(error.code(), ASSET_CLASS_ORPHAN);

        let marked = vec![
            typed(&person, &format!("{CAT}PersonAsset")),
            field(&person, &email),
        ];
        let error = check_catalog_write(&marked, &context).unwrap_err();
        assert_eq!(error.code(), FIELD_MARKED);

        let cleared_held: BTreeSet<Marking> = [marking("pii")].into();
        let cleared = CatalogGuardContext {
            held: &cleared_held,
            ..context
        };
        assert_eq!(check_catalog_write(&marked, &cleared), Ok(()));

        let unmarked = vec![
            typed(&person, &format!("{CAT}PersonAsset")),
            field(&person, &format!("{CAT}displayName")),
        ];
        assert_eq!(check_catalog_write(&unmarked, &context), Ok(()));
    }

    // spec: MEDULLA-TYPED-PACKS-R106.4
    #[test]
    fn an_oversize_catalog_batch_is_refused_wherever_the_asset_iri_lives() {
        let product = format!("{CAT}ProductAsset");
        let under_the_mint = vec![
            typed(&format!("{ASSET_NODE_PREFIX}product:p1"), &product),
            field(
                &format!("{ASSET_NODE_PREFIX}product:p1"),
                &format!("{CAT}hasOwner"),
            ),
        ];
        let elsewhere = vec![
            typed("https://example.org/asset:p1", &product),
            field("https://example.org/asset:p1", &format!("{CAT}hasOwner")),
        ];
        let no_asset = vec![
            field("urn:x:node", &format!("{CAT}displayName")),
            field("urn:x:node", &format!("{CAT}columnName")),
        ];
        let too_large = || CatalogGuardError::BatchTooLarge { triples: 2, max: 1 };
        assert_eq!(check_batch_size(&under_the_mint, 1), Err(too_large()));
        assert_eq!(check_batch_size(&elsewhere, 1), Err(too_large()));
        assert_eq!(check_batch_size(&no_asset, 1), Ok(()));
    }

    // spec: MEDULLA-TYPED-PACKS-R108.4
    #[test]
    fn a_node_with_no_owner_is_flagged_and_an_owned_or_flagged_node_is_left_alone() {
        let ownerless = format!("{ASSET_NODE_PREFIX}product:p1");
        let owned = format!("{ASSET_NODE_PREFIX}product:p2");
        let flagged = format!("{ASSET_NODE_PREFIX}product:p3");
        let product = format!("{CAT}ProductAsset");
        let triples = vec![
            typed(&ownerless, &product),
            typed(&owned, &product),
            Triple {
                subject: owned.clone(),
                predicate: format!("{CAT}hasOwner"),
                object: Object::Iri("urn:owner:a".to_string()),
            },
            typed(&flagged, &product),
            Triple {
                subject: flagged.clone(),
                predicate: format!("{CAT}flag"),
                object: Object::Literal(OWNER_MISSING_FLAG.to_string()),
            },
            typed("urn:other:node", &product),
        ];
        let added = flag_ownerless(&triples);
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].subject, ownerless);
        assert_eq!(added[0].predicate, format!("{CAT}flag"));
        assert_eq!(added[0].object, Object::Literal(OWNER_MISSING_FLAG.into()));
    }
}
