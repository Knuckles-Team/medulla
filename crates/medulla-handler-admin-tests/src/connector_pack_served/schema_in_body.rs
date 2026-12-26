//! A schema may stand inside the body of its own entry, and nowhere else
//! (MEDULLA-TYPED-PACKS-R106.15).

use medulla_catalog_types::connector_pack::{
    paginate, PackEntry, PackImportResult, PackSection, PackViolationCode,
};
use medulla_method_contract::contract::Digest256;
use sha2::{Digest, Sha256};

use medulla_handler_admin_test_harness::connector_pack_served::{
    bind, build_pack, import, ok, tool, Content, Served, ADMIN,
};

const CONNECTOR: &str = "schema-in-body";
const SCHEMA: &str = r#"{"properties":{"q":{"type":"string"}},"type":"object"}"#;
const EXAMPLE: &str = r#"{"type":"object","x":1}"#;

/// A tool whose body holds its schema, a second object, and no section for either.
fn told(name: &str) -> Content {
    let mut content = tool(CONNECTOR, name, "A tool.");
    let body = format!(
        r#"{{"description":"A tool.","example":{EXAMPLE},"input_schema":{SCHEMA},"name":"{name}"}}"#
    );
    content.body = body.into_bytes();
    content.input_schema = None;
    content
}

/// The section of `text` where the body of `entry` holds it, `more` bytes longer.
fn inside(archive: &[u8], entry: &PackEntry, text: &str, more: usize) -> PackSection {
    let start = usize::try_from(entry.body.offset).unwrap();
    let length = usize::try_from(entry.body.length).unwrap();
    let body = std::str::from_utf8(&archive[start..start + length]).unwrap();
    let at = start + body.find(text).unwrap();
    let bytes = &archive[at..at + text.len() + more];
    PackSection {
        offset: at as u64,
        length: bytes.len() as u64,
        sha256: Digest256::from_bytes(Sha256::digest(bytes).into()),
        chunks: Vec::new(),
    }
}

/// The codes the import refuses the pack with once `change` placed the schema of its first tool.
async fn codes(
    served: &Served,
    change: impl Fn(&[u8], &PackEntry, &PackEntry) -> PackSection,
) -> Vec<PackViolationCode> {
    let (mut index, archive) = build_pack(CONNECTOR, &[told("first"), told("second")]);
    let mut entries: Vec<PackEntry> = index
        .pages
        .iter()
        .flat_map(|page| page.entries.iter().cloned())
        .collect();
    let first = change(&archive, &entries[0], &entries[1]);
    entries[1].input_schema = Some(inside(&archive, &entries[1], SCHEMA, 0));
    entries[0].input_schema = Some(first);
    index.pages = paginate(entries).unwrap();
    index.pack_digest = medulla_catalog_types::connector_pack::digest::pack_digest(&index).unwrap();
    match ok("import", import(served, &(index, archive), None).await) {
        PackImportResult::Rejected { violations, .. } => {
            violations.iter().map(|violation| violation.code).collect()
        }
        PackImportResult::Imported { .. } => Vec::new(),
        other => panic!("the import answered {other:?}"),
    }
}

// spec: MEDULLA-TYPED-PACKS-R106.15
#[tokio::test]
async fn a_schema_stands_in_the_body_of_its_own_tool_only() {
    let served = Served::new();
    bind(&served, CONNECTOR, ADMIN).await;
    // In the body of the other tool, whose bytes are the same.
    let of_another = codes(&served, |archive, _, second| {
        inside(archive, second, SCHEMA, 0)
    });
    assert!(of_another
        .await
        .contains(&PackViolationCode::MalformedSections));
    // From its own body into the next section.
    let over_the_end = codes(&served, |archive, first, _| {
        let tail = usize::try_from(first.body.length).unwrap();
        inside(archive, first, SCHEMA, tail)
    });
    assert!(over_the_end
        .await
        .contains(&PackViolationCode::MalformedSections));
    let of_other_bytes = codes(&served, |archive, first, _| PackSection {
        sha256: Digest256::from_bytes([7; 32]),
        ..inside(archive, first, SCHEMA, 0)
    });
    assert_eq!(
        of_other_bytes.await,
        [PackViolationCode::PackDigestMismatch]
    );
    // Another object of the body than the schema it names.
    let of_an_example = codes(&served, |archive, first, _| {
        inside(archive, first, EXAMPLE, 0)
    });
    assert_eq!(of_an_example.await, [PackViolationCode::MalformedBody]);
    let accepted = codes(&served, |archive, first, _| {
        inside(archive, first, SCHEMA, 0)
    });
    assert_eq!(accepted.await, []);
}
