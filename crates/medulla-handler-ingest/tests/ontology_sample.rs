//! The stratified ontology sample (MEDULLA-INGEST-WORKER-R002.11).

use std::collections::BTreeSet;

use medulla_handler_ingest_repository::ontology_sample::{
    select_sample, SampleAtom, SampleDocument, SAMPLE_SCOPE_EMPTY,
};
use medulla_ingestion_types::ontology_sample::{OntologySampleRequest, SampleScope};

const MEDIA: [&str; 3] = ["text/markdown", "text/plain", "application/epub+zip"];
const CONTAINERS: [&str; 4] = ["root", "root/a", "root/b", "root/c"];

fn corpus(count: usize) -> Vec<SampleDocument> {
    (0..count)
        .map(|n| SampleDocument {
            document_id: format!("doc-{n:04}"),
            // The strata are uneven: media type by n mod 3, container by a skewed rule.
            media_type: MEDIA[n % 3].to_string(),
            container_id: CONTAINERS[if n % 10 < 6 { 0 } else { 1 + n % 3 }].to_string(),
            atoms: (0..12)
                .map(|a| SampleAtom {
                    atom_id: format!("doc-{n:04}-atom-{a:02}"),
                    provenance_key: format!("doc-{n:04}#{a}"),
                    text: format!("Document {n} paragraph {a}."),
                })
                .collect(),
        })
        .collect()
}

fn request(max_documents: u32, max_units: u32, seed: u64) -> OntologySampleRequest {
    OntologySampleRequest {
        scope: SampleScope {
            container_id: Some("root".to_string()),
            document_ids: Vec::new(),
        },
        max_documents,
        max_units,
        seed,
    }
}

// spec: MEDULLA-INGEST-WORKER-R002.11
/// Verifies MEDULLA-INGEST-WORKER-R002.11: 1,000 documents over 3 media types and 4 containers give
/// equal output for an equal seed, a different sample for another seed, every stratum represented,
/// the document and unit caps held, and atoms evenly spaced by ordinal.
#[test]
fn stratified_sample_is_deterministic_and_bounded() {
    let documents = corpus(1_000);
    let first = select_sample(&request(20, 200, 7), &documents).unwrap();
    let second = select_sample(&request(20, 200, 7), &documents).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.sample_id.len(), 64);
    let other = select_sample(&request(20, 200, 8), &documents).unwrap();
    assert_ne!(first.sample_id, other.sample_id);

    // Every stratum of the scope is represented, and the document cap holds.
    let strata: BTreeSet<(&str, &str)> = documents
        .iter()
        .map(|d| (d.media_type.as_str(), d.container_id.as_str()))
        .collect();
    assert_eq!(first.strata.len(), strata.len());
    assert!(first.strata.iter().all(|stratum| stratum.chosen >= 1));
    let chosen: u32 = first.strata.iter().map(|stratum| stratum.chosen).sum();
    assert!(chosen <= 20, "{chosen} documents chosen");
    let drawn: BTreeSet<&str> = first.units.iter().map(|u| u.document_id.as_str()).collect();
    assert_eq!(drawn.len() as u32, chosen);

    // The unit cap holds, each chosen document gives floor(200 / chosen) units, and they are
    // evenly spaced by ordinal.
    assert!(first.units.len() <= 200);
    let per_document = 200 / chosen as usize;
    let one = &first.units[..per_document.min(12)];
    let ordinals: Vec<usize> = one
        .iter()
        .map(|u| {
            u.provenance_key
                .rsplit('#')
                .next()
                .unwrap()
                .parse()
                .unwrap()
        })
        .collect();
    let take = ordinals.len();
    assert_eq!(
        ordinals,
        (0..take).map(|step| step * 12 / take).collect::<Vec<_>>()
    );

    // A tight unit cap holds too.
    let tight = select_sample(&request(20, 7, 7), &documents).unwrap();
    assert!(tight.units.len() <= 7);

    // Bounds and scope are refused before any read.
    assert_eq!(
        select_sample(&request(0, 200, 7), &documents)
            .unwrap_err()
            .code,
        "INVALID_ARGUMENT"
    );
    assert_eq!(
        select_sample(&request(20, 2_001, 7), &documents)
            .unwrap_err()
            .code,
        "INVALID_ARGUMENT"
    );
    let both = OntologySampleRequest {
        scope: SampleScope {
            container_id: Some("root".to_string()),
            document_ids: vec!["doc-0001".to_string()],
        },
        ..request(20, 200, 7)
    };
    assert_eq!(
        select_sample(&both, &documents).unwrap_err().code,
        "INVALID_ARGUMENT"
    );
    assert_eq!(
        select_sample(&request(20, 200, 7), &[]).unwrap_err().code,
        SAMPLE_SCOPE_EMPTY
    );
}
