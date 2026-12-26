//! The stratified sample of documents an ontology is induced from
//! (MEDULLA-INGEST-WORKER-R002.11).
//!
//! The sample is a choice, so the engine makes it and the SDK worker holds no sampling rule. It
//! is a deterministic function of the request and the documents in scope: documents group into
//! strata by media type and container, each stratum draws its share by a seeded digest order, and
//! each chosen document gives evenly spaced atoms.

use std::collections::{BTreeMap, BTreeSet};

use medulla_graph_core::graph::GraphCore;
use medulla_ingestion_types::knowledge_atom::{ATOM_NODE_TYPE, ATOM_OF};
use medulla_ingestion_types::ontology_sample::{
    sample_node_id, OntologySample, OntologySampleRequest, SampleStratum, SampleUnit,
};
use medulla_method_contract::contract::{Digest256, EngineErrorCode};

/// The wire code of a scope that resolves to no document.
pub const SAMPLE_SCOPE_EMPTY: &str = "SAMPLE_SCOPE_EMPTY";

/// A sample refusal: the wire code and its detail. Nothing was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleRefusal {
    /// The wire code.
    pub code: String,
    /// The detail.
    pub detail: String,
}

impl SampleRefusal {
    /// The wire error text `CODE: detail`.
    pub fn message(&self) -> String {
        format!("{}: {}", self.code, self.detail)
    }
}

/// One atom of a document, in document order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleAtom {
    /// The atom id.
    pub atom_id: String,
    /// The provenance key of the atom.
    pub provenance_key: String,
    /// The atom text.
    pub text: String,
}

/// One document of the scope with its atoms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleDocument {
    /// The Document node id.
    pub document_id: String,
    /// The normalized media type, or empty.
    pub media_type: String,
    /// The container the document sits in, or empty.
    pub container_id: String,
    /// The atoms, ordered by ordinal.
    pub atoms: Vec<SampleAtom>,
}

fn digest_order(seed: u64, document_id: &str) -> Result<String, SampleRefusal> {
    let framed = Digest256::framed(
        b"eg/ontology-sample",
        &[&seed.to_be_bytes()[..], document_id.as_bytes()],
    )
    .map_err(|error| SampleRefusal {
        code: "INTERNAL".to_string(),
        detail: error,
    })?;
    Ok(framed.to_hex())
}

/// `max(1, round(max_documents * size / scope))` per stratum; then the largest strata lose one
/// each until the quotas sum to `max_documents`.
fn quotas(strata: &[(&(String, String), usize)], scope: usize, max_documents: usize) -> Vec<usize> {
    let mut quota: Vec<usize> = strata
        .iter()
        .map(|(_, size)| {
            let share = (max_documents as f64 * *size as f64 / scope as f64).round() as usize;
            share.max(1).min(*size)
        })
        .collect();
    // Largest strata first, ties by key, so the trimming is deterministic.
    let mut order: Vec<usize> = (0..strata.len()).collect();
    order.sort_by(|a, b| {
        strata[*b]
            .1
            .cmp(&strata[*a].1)
            .then_with(|| strata[*a].0.cmp(strata[*b].0))
    });
    while quota.iter().sum::<usize>() > max_documents {
        let mut trimmed = false;
        for index in &order {
            if quota.iter().sum::<usize>() <= max_documents {
                break;
            }
            if quota[*index] > 1 {
                quota[*index] -= 1;
                trimmed = true;
            }
        }
        if !trimmed {
            // Every stratum is down to one document and there are still too many strata: the
            // smallest strata are not represented.
            for index in order.iter().rev() {
                if quota.iter().sum::<usize>() <= max_documents {
                    break;
                }
                quota[*index] = 0;
            }
        }
    }
    quota
}

/// Draw the sample of `documents` (every document of the scope) for `request`
/// (MEDULLA-INGEST-WORKER-R002.11). The request is validated first: a bound outside its range is
/// `INVALID_ARGUMENT`; no document is `SAMPLE_SCOPE_EMPTY`.
pub fn select_sample(
    request: &OntologySampleRequest,
    documents: &[SampleDocument],
) -> Result<OntologySample, SampleRefusal> {
    request.validate().map_err(|detail| SampleRefusal {
        code: EngineErrorCode::InvalidArgument.as_str().to_string(),
        detail,
    })?;
    if documents.is_empty() {
        return Err(SampleRefusal {
            code: SAMPLE_SCOPE_EMPTY.to_string(),
            detail: "the scope resolves to no document".to_string(),
        });
    }
    let mut by_stratum: BTreeMap<(String, String), Vec<&SampleDocument>> = BTreeMap::new();
    for document in documents {
        by_stratum
            .entry((document.media_type.clone(), document.container_id.clone()))
            .or_default()
            .push(document);
    }
    let sizes: Vec<(&(String, String), usize)> = by_stratum
        .iter()
        .map(|(key, docs)| (key, docs.len()))
        .collect();
    let max_documents = usize::try_from(request.max_documents).unwrap_or(usize::MAX);
    let quota = quotas(&sizes, documents.len(), max_documents);

    let mut chosen: Vec<&SampleDocument> = Vec::new();
    let mut strata = Vec::with_capacity(by_stratum.len());
    for ((key, docs), quota) in by_stratum.iter().zip(&quota) {
        let mut ordered: Vec<(String, &SampleDocument)> = Vec::with_capacity(docs.len());
        for document in docs {
            ordered.push((digest_order(request.seed, &document.document_id)?, document));
        }
        ordered.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.document_id.cmp(&b.1.document_id))
        });
        let taken = (*quota).min(ordered.len());
        strata.push(SampleStratum {
            media_type: key.0.clone(),
            container_id: key.1.clone(),
            documents: u32::try_from(docs.len()).unwrap_or(u32::MAX),
            chosen: u32::try_from(taken).unwrap_or(u32::MAX),
        });
        chosen.extend(
            ordered
                .into_iter()
                .take(taken)
                .map(|(_, document)| document),
        );
    }
    let chosen_total = chosen.len().max(1);
    let per_document = usize::try_from(request.max_units).unwrap_or(usize::MAX) / chosen_total;
    let mut units = Vec::new();
    for document in &chosen {
        let atoms = &document.atoms;
        let take = per_document.min(atoms.len());
        // Evenly spaced by ordinal: index `i * n / take`.
        for step in 0..take {
            let atom = &atoms[step * atoms.len() / take];
            units.push(SampleUnit {
                document_id: document.document_id.clone(),
                atom_id: atom.atom_id.clone(),
                provenance_key: atom.provenance_key.clone(),
                text: atom.text.clone(),
            });
        }
    }
    let atom_ids: Vec<&str> = units.iter().map(|unit| unit.atom_id.as_str()).collect();
    let joined = atom_ids.join("\n");
    let sample_id = Digest256::framed(
        b"eg/ontology-sample-id",
        &[request.canonical().as_slice(), joined.as_bytes()],
    )
    .map_err(|error| SampleRefusal {
        code: "INTERNAL".to_string(),
        detail: error,
    })?
    .to_hex();
    Ok(OntologySample {
        sample_id,
        units,
        strata,
    })
}

/// The properties of the node that stores a sample: type, request, chosen atom ids and strata.
pub fn sample_node(
    tenant: &str,
    request: &OntologySampleRequest,
    sample: &OntologySample,
) -> (String, serde_json::Value) {
    (
        sample_node_id(&sample.sample_id),
        serde_json::json!({
            "type": "OntologySample",
            medulla_types::tenant_identity::NODE_TENANT_PROPERTY: tenant,
            "sample_id": sample.sample_id,
            "request": request,
            "atom_ids": sample.units.iter().map(|unit| unit.atom_id.clone()).collect::<Vec<_>>(),
            "strata": sample.strata,
        }),
    )
}

fn decode(core: &GraphCore, node_id: &str) -> Option<serde_json::Value> {
    let bytes = core.get_node_properties(node_id)?;
    medulla_types::msgpack::decode_property_value(&bytes).ok()
}

fn text_of<'a>(value: &'a serde_json::Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(serde_json::Value::as_str))
}

fn ordinal_of(provenance_key: &str) -> u64 {
    provenance_key
        .rsplit(['#', ':', '-'])
        .next()
        .and_then(|tail| tail.parse().ok())
        .unwrap_or(0)
}

/// The container ids of the subtree under `container_id`, through the `source_path` prefix of
/// the `SourceContainer` nodes (MEDULLA-INGEST-WORKER-R904.5).
fn container_subtree(core: &GraphCore, container_id: &str) -> BTreeSet<String> {
    let containers: Vec<serde_json::Value> = core
        .get_nodes_by_label("SourceContainer", 0)
        .into_iter()
        .filter_map(|(_, blob)| medulla_types::msgpack::decode_property_value(&blob).ok())
        .collect();
    let mut found = BTreeSet::new();
    for root in containers
        .iter()
        .filter(|c| c.get("container_id").and_then(serde_json::Value::as_str) == Some(container_id))
    {
        let Some(path) = root.get("source_path").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let prefix = format!("{path}/");
        for container in &containers {
            let own = container
                .get("source_path")
                .and_then(serde_json::Value::as_str);
            if own == Some(path) || own.is_some_and(|own| own.starts_with(&prefix)) {
                if let Some(id) = container
                    .get("container_id")
                    .and_then(serde_json::Value::as_str)
                {
                    found.insert(id.to_string());
                }
            }
        }
    }
    found
}

/// The documents `request.scope` names, read from the request graph: the `Document` nodes of the
/// listed ids, or the `Document` nodes in a container's subtree, with the atoms that point at
/// each by `atom_of`. `visible` is the row-visibility check of the caller.
pub fn collect_documents(
    core: &GraphCore,
    request: &OntologySampleRequest,
    visible: &dyn Fn(&str) -> bool,
) -> Vec<SampleDocument> {
    let wanted: BTreeSet<&str> = request
        .scope
        .document_ids
        .iter()
        .map(String::as_str)
        .collect();
    let subtree = request
        .scope
        .container_id
        .as_deref()
        .map(|id| container_subtree(core, id));
    let mut documents = Vec::new();
    for (node_id, blob) in core.get_nodes_by_label("Document", 0) {
        let Ok(value) = medulla_types::msgpack::decode_property_value(&blob) else {
            continue;
        };
        let container = text_of(&value, &["container_id", "source_container"]).unwrap_or_default();
        let in_scope = match &subtree {
            Some(ids) => ids.contains(container),
            None => wanted.contains(node_id.as_str()),
        };
        if !in_scope || !visible(&node_id) {
            continue;
        }
        let media_type = text_of(&value, &["media_type", "content_type"])
            .and_then(|raw| raw.split(';').next())
            .map(|media| media.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let mut atoms: Vec<(u64, SampleAtom)> = core
            .get_predecessors(&node_id)
            .unwrap_or_default()
            .into_iter()
            .filter(|id| visible(id))
            .filter(|id| {
                core.get_edge_properties(id, &node_id).iter().any(|edge| {
                    medulla_types::msgpack::decode_edge_relationship(edge).as_deref()
                        == Some(ATOM_OF)
                })
            })
            .filter_map(|id| {
                let atom = decode(core, &id)?;
                if atom.get("type").and_then(serde_json::Value::as_str) != Some(ATOM_NODE_TYPE) {
                    return None;
                }
                let provenance_key = text_of(&atom, &["provenance_key"])?.to_string();
                Some((
                    ordinal_of(&provenance_key),
                    SampleAtom {
                        atom_id: text_of(&atom, &["atom_id"]).unwrap_or(&id).to_string(),
                        provenance_key,
                        text: text_of(&atom, &["text"])?.to_string(),
                    },
                ))
            })
            .collect();
        atoms.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.provenance_key.cmp(&b.1.provenance_key))
                .then_with(|| a.1.atom_id.cmp(&b.1.atom_id))
        });
        documents.push(SampleDocument {
            document_id: node_id,
            media_type,
            container_id: container.to_string(),
            atoms: atoms.into_iter().map(|(_, atom)| atom).collect(),
        });
    }
    documents
}
