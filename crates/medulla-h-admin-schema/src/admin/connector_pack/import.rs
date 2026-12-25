//! Closed, bounded ConnectorPack import validation and commit planning.

#[cfg(all(test, feature = "rdf"))]
use std::collections::BTreeSet;
use std::sync::Arc;

use medulla_catalog_types::{
    connector_pack::contract_version::PendingPackRelease,
    connector_pack::ConnectorPackImportRequest, connector_pack::PackImportResult,
};
#[cfg(test)]
use medulla_types_contract::contract::Digest256;
#[cfg(test)]
use sha2::{Digest, Sha256};

use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_server_api::request_scope::interruptible;
use medulla_server_api::request_scope::RequestCancel;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_blob::blob::engine_bodies::EngineBody;
use medulla_server_blob::blob::BlobCursors;

#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod annotations;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod catalog_attributes;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod concept_path;
#[cfg(feature = "rdf")]
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod contract_rdf;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod crosswalk;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod desired;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod external_schema;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod facts;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod front_matter;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod json;
#[cfg(feature = "rdf")]
pub mod nutrition;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod planning;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod release;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod seed_entries;
pub mod skill_files;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod skill_graph;
pub mod target_vocabulary;
/// The agent templates of a pack, derived from its prompts.
pub mod templates;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod validation;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod vocabulary;

#[cfg(test)]
use json::{json_size, parse_bounded_json, MAX_JSON_DEPTH};
use medulla_persistence_catalog_ledgers::connector_pack::commit::ConnectorPackCommitExt;
use medulla_persistence_catalog_ledgers::connector_pack::undecodable::ConnectorPackUndecodableExt;
#[cfg(all(test, feature = "rdf"))]
use medulla_rdf::pack::{declared_shape_iris, validate_ontology_imports};
use planning::{check_pack, prepare, CheckedPack, Prepared};
use release::{ClassUsage, Verdict};
#[cfg(test)]
use validation::section_bytes;
#[cfg(test)]
use validation::valid_skill_frontmatter;

/// How many packs this process has checked before the lock.
static CHECKED_BEFORE_LOCK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How many packs this process has checked before the lock of their tenant.
pub fn checked_before_lock() -> u64 {
    CHECKED_BEFORE_LOCK.load(std::sync::atomic::Ordering::Acquire)
}

/// Check a pack against itself, without the lock of the tenant (MEDULLA-TYPED-PACKS-R041.5):
/// the request and the archive come back with the result, for [`validate_and_commit`].
pub async fn check_before_lock(
    request: Box<ConnectorPackImportRequest>,
    archive: Vec<u8>,
) -> Result<(Box<ConnectorPackImportRequest>, CheckedArchive), String> {
    let cancel = medulla_server_api::request_scope::current();
    medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        let checked = interruptible(&cancel, || check_pack(&request, &archive))?;
        CHECKED_BEFORE_LOCK.fetch_add(1, std::sync::atomic::Ordering::Release);
        let checked = Some(checked);
        Ok((request, CheckedArchive { archive, checked }))
    })
    .await
    .map_err(|error| format!("connector pack check task failed: {error}"))?
}

/// The verified archive of an import and, when they ran before the lock, its checks.
pub struct CheckedArchive {
    /// The archive whose length and digest the index names.
    pub archive: Vec<u8>,
    /// The checks of the pack; `None` runs them in the import.
    pub checked: Option<CheckedPack>,
}

/// Validate, copy bodies and commit one import (EH-536).
///
/// The whole pipeline runs on ONE blocking thread that owns `pack_guard`, the
/// locks of the connector and of the tenant, so they are held exactly as long as
/// the work runs -- never released by a dropped future while a commit is still in
/// progress -- and it runs interruptibly: a cancelled request stops at its next
/// reasoning step or stage boundary, and dropping the guard then frees them for
/// the next pack operation.
pub async fn validate_and_commit(
    store: Arc<AgentLibraryStore>,
    blob: Arc<BlobCursors>,
    verified: &VerifiedRequestContext,
    request: ConnectorPackImportRequest,
    archive: CheckedArchive,
    pack_guard: impl Send + 'static,
    usage: Arc<dyn ClassUsage>,
) -> Result<PackImportResult, String> {
    let cancel = medulla_server_api::request_scope::current();
    let chunks = blob.store.clone();
    // The import record names the verified agent, which the projection commits as
    // (MEDULLA-TYPED-PACKS-R074.2).
    let importer = verified.agent_id().to_string();
    medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        let _held = pack_guard;
        let CheckedArchive { archive, checked } = archive;
        let source = ImportSource {
            request,
            importer: &importer,
            archive: &archive,
            checked,
        };
        run_import(&store, &*chunks, source, &cancel, &*usage, None)
    })
    .await
    .map_err(|error| format!("connector pack import task failed: {error}"))?
}

/// The request one import runs, the verified agent its record names, its archive and the checks
/// that ran already.
struct ImportSource<'a> {
    request: ConnectorPackImportRequest,
    importer: &'a str,
    archive: &'a [u8],
    checked: Option<CheckedPack>,
}

fn run_import(
    store: &AgentLibraryStore,
    chunks: &dyn medulla_server_blob::blob::ChunkStore,
    source: ImportSource<'_>,
    cancel: &RequestCancel,
    usage: &dyn ClassUsage,
    approval: Option<&PendingPackRelease>,
) -> Result<PackImportResult, String> {
    let ImportSource {
        request,
        importer,
        archive,
        checked,
    } = source;
    let prior = store.connector_pack_members_with(
        &request.context.tenant_id,
        &request.index.connector,
        medulla_persistence_catalog_ledgers::connector_pack::undecodable::UndecodableRows::Replace,
    )?;
    let prepared = interruptible(cancel, || {
        let checked = checked.unwrap_or_else(|| check_pack(&request, archive));
        prepare(
            store,
            chunks,
            &request,
            importer,
            archive,
            prior.clone(),
            checked,
        )
    })??;
    let prepared = match prepared {
        Prepared::Rejected(result) => return Ok(result),
        Prepared::Ready(ready) => *ready,
    };
    // MEDULLA-TYPED-PACKS-R819.1: a mapping may target only the vocabularies the pack lists, and
    // no class the importer may not declare.
    check_declared_classes(&request, &prepared, usage)?;
    // The release contract check runs before any body is copied or row written
    // (MEDULLA-TYPED-PACKS-R107.3): a breaking or in-use release stops here.
    let release = match interruptible(cancel, || {
        release::judge(
            store,
            chunks,
            &request,
            release::JudgeInputs {
                archive,
                ready: &prepared,
                prior_members: &prior,
            },
            usage,
            approval,
        )
    })?? {
        Verdict::Refused(result) => return Ok(result),
        Verdict::Apply(applied) => applied,
    };
    let bodies = prepared
        .body_inputs
        .iter()
        .map(|(sha256, body)| EngineBody {
            sha256: *sha256,
            body: body.clone(),
        })
        .collect::<Vec<_>>();
    still_wanted(cancel)?;
    let stored = chunks.put_engine_bodies(
        &request.context.tenant_id,
        &bodies,
        request.context.created_at_ms,
    )?;
    let plan = prepared.finish(request, stored, release)?;
    // The last point an abandoned import can stop: past it the commit is atomic.
    still_wanted(cancel)?;
    store.commit_connector_pack(plan)
}

fn check_declared_classes(
    request: &ConnectorPackImportRequest,
    prepared: &planning::ReadyPlan,
    usage: &dyn ClassUsage,
) -> Result<(), String> {
    let mappings: Vec<&medulla_catalog_types::connector_pack::ConnectorSchemaMapping> = prepared
        .members()
        .iter()
        .filter_map(|member| member.schema_mappings.as_ref())
        .flat_map(|by_name| by_name.values())
        .collect();
    let asked = usage.class_of_graph().filter(|asked| {
        let mappings = mappings.iter().copied();
        medulla_persistence_catalog_ledgers::connector_pack::maps_to_class(mappings, asked.class)
    });
    if let Some(refused) = asked.and_then(|asked| usage.refusal(asked)) {
        return Err(refused);
    }
    let listed = &request.index.target_vocabulary;
    if listed.is_empty() && !target_vocabulary::names_absolute_terms(&mappings) {
        return Ok(());
    }
    let tenant = usage.tenant_ontologies(&request.context.tenant_id)?;
    target_vocabulary::check(listed, &mappings, &tenant)
}

/// Install the pack staged behind an applied change request: the staged import runs through the
/// one import path with the release approved, so the whole pack (members, ontology, shapes)
/// becomes the connector's head (MEDULLA-TYPED-PACKS-R107.6). `context` is the activation's
/// bound mutation context.
pub fn commit_staged(
    store: &AgentLibraryStore,
    chunks: &dyn medulla_server_blob::blob::ChunkStore,
    context: medulla_agent_types::agent_library::AgentLibraryMutationContext,
    held: &PendingPackRelease,
    importer: &str,
    cancel: &RequestCancel,
    usage: &dyn ClassUsage,
) -> Result<PackImportResult, String> {
    let staged = held.staged.as_ref().ok_or_else(|| {
        "PACK_RELEASE_NOT_HELD: the held release staged no pack contents".to_string()
    })?;
    let (mut request, archive) = release::read_staged(chunks, &context.tenant_id, staged)?;
    request.context = context;
    let source = ImportSource {
        request,
        importer,
        archive: &archive,
        checked: None,
    };
    run_import(store, chunks, source, cancel, usage, Some(held))
}

fn still_wanted(cancel: &RequestCancel) -> Result<(), String> {
    if cancel.is_cancelled() {
        return Err(medulla_server_api::request_scope::CANCELLED.to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapping(
        class: &str,
        field: &str,
    ) -> medulla_catalog_types::connector_pack::ConnectorSchemaMapping {
        medulla_catalog_types::connector_pack::ConnectorSchemaMapping {
            ontology_class: class.to_string(),
            fields: std::collections::BTreeMap::from([("host".to_string(), field.to_string())]),
            datatypes: std::collections::BTreeMap::new(),
            entity_iri_prefix: None,
        }
    }

    fn tenant_vocabularies() -> target_vocabulary::TenantVocabularies {
        std::collections::BTreeMap::from([(
            "http://tenant.example/ont".to_string(),
            std::collections::BTreeSet::from([
                "http://tenant.example/ont#Server".to_string(),
                "http://tenant.example/ont#hostname".to_string(),
            ]),
        )])
    }

    // spec: MEDULLA-TYPED-PACKS-R819.1
    #[test]
    fn a_listed_tenant_vocabulary_validates_and_an_unlisted_one_refuses() {
        let server = mapping(
            "http://tenant.example/ont#Server",
            "http://tenant.example/ont#hostname",
        );
        let tenant = tenant_vocabularies();
        let listed = vec!["http://tenant.example/ont".to_string()];
        assert_eq!(
            target_vocabulary::check(&listed, &[&server], &tenant),
            Ok(())
        );
        // A term of an imported vocabulary the pack does not list refuses, naming the term.
        let err = target_vocabulary::check(&[], &[&server], &tenant).unwrap_err();
        assert!(err.starts_with("PACK_MAPPING_TARGET_UNKNOWN:"), "{err}");
        assert!(err.contains("http://tenant.example/ont#Server"), "{err}");
        // A listed IRI that is not imported refuses.
        let missing = vec!["http://tenant.example/other".to_string()];
        let err = target_vocabulary::check(&missing, &[&server], &tenant).unwrap_err();
        assert!(err.starts_with("PACK_VOCABULARY_NOT_IMPORTED:"), "{err}");
        // Core terms and local names are not tenant terms: no vocabulary is needed.
        let core = mapping("Document", "identifier");
        assert_eq!(target_vocabulary::check(&[], &[&core], &tenant), Ok(()));
        assert!(!target_vocabulary::names_absolute_terms(&[&core]));
        assert!(target_vocabulary::names_absolute_terms(&[&server]));
    }

    // spec: MEDULLA-TYPED-PACKS-R001.2
    #[test]
    fn section_ranges_are_checked_without_wrapping() {
        let bytes = b"abcdef";
        let valid = medulla_catalog_types::connector_pack::PackSection {
            offset: 1,
            length: 3,
            sha256: Digest256::from_bytes(Sha256::digest(b"bcd").into()),
            chunks: Vec::new(),
        };
        assert_eq!(section_bytes(bytes, &valid).unwrap(), b"bcd");
        let overflow = medulla_catalog_types::connector_pack::PackSection {
            offset: u64::MAX,
            length: 2,
            sha256: valid.sha256,
            chunks: Vec::new(),
        };
        assert!(section_bytes(bytes, &overflow).is_err());
    }

    #[test]
    fn skill_frontmatter_refuses_yaml_expansion_features() {
        assert!(valid_skill_frontmatter(
            b"---\nname: demo\ndescription: bounded skill\n---\n# Demo\n",
            "demo"
        ));
        assert!(!valid_skill_frontmatter(
            b"---\nname: demo\ndescription: &shared unsafe\n---\n",
            "demo"
        ));
        assert!(!valid_skill_frontmatter(
            b"---\nname: another\ndescription: bounded skill\n---\n",
            "demo"
        ));
    }

    #[test]
    fn json_budget_rejects_excess_depth() {
        let mut value = serde_json::Value::Null;
        for _ in 0..=MAX_JSON_DEPTH {
            value = serde_json::Value::Array(vec![value]);
        }
        assert!(json_size(&value, 0).is_err());
        assert!(parse_bounded_json(br#"{"a":1,"a":2}"#).is_err());
        assert!(parse_bounded_json(br#"{"a":1,"nested":{"a":2}}"#).is_ok());
    }

    #[cfg(feature = "rdf")]
    #[test]
    fn ontology_imports_are_closed_over_pack_entries() {
        let allowed = BTreeSet::from(["ontology://demo/base.ttl"]);
        let accepted = "@prefix owl: <http://www.w3.org/2002/07/owl#> . <urn:demo> owl:imports <ontology://demo/base.ttl> .";
        let refused = "@prefix owl: <http://www.w3.org/2002/07/owl#> . <urn:demo> owl:imports <https://remote.example/ontology.ttl> .";
        assert!(
            validate_ontology_imports(accepted, "ontology://demo/current.ttl", &allowed).is_ok()
        );
        assert!(
            validate_ontology_imports(refused, "ontology://demo/current.ttl", &allowed).is_err()
        );
    }

    #[cfg(feature = "rdf")]
    #[test]
    fn duplicate_named_shapes_can_be_detected_across_files() {
        let ttl = "@prefix sh: <http://www.w3.org/ns/shacl#> . <urn:shape> a sh:NodeShape .";
        assert_eq!(
            declared_shape_iris(ttl),
            BTreeSet::from(["urn:shape".to_string()])
        );
    }
}
