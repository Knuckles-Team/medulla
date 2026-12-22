//! MEDULLA-IDENTITY-R765.6: the one content upgrade step that records the
//! owning tenant of every existing tenant graph from its canonical name.
//!
//! This is the one and only read of a graph name for ownership in the
//! engine — the hard cutover of the owner decision 2026-12-15. After this
//! step no code consults a graph name for an owner (MEDULLA-IDENTITY-R765.2
//! removes both name parsers); the census of that row exempts exactly this
//! step's single name read.
//!
//! The step walks every `graph_meta` row of one graph shard store once:
//!
//! * a row that already records its owning tenant is skipped, so a second
//!   run is a no-op and an interrupted run resumes by completing the records;
//! * a row whose name is a canonical `tenant__<slug>__<base>` form records
//!   the owning tenant: the row's kind becomes `GraphType::Tenant` and its
//!   `owner` field the slug, the (kind, id) record of
//!   MEDULLA-IDENTITY-R765.1, written with the row's existing identity
//!   (name, incarnation, schema sources, import marker) preserved;
//! * a row whose name claims the tenant prefix but is not one of the
//!   canonical forms refuses the step rather than guessing an owning
//!   tenant; a name that is not a tenant graph at all is left as it is.
//!
//! The canonical form is the one the `tenant_graph_name`/`tenant__<slug>__<base>`
//! naming convention (agent-utilities' shard topology) is actually called
//! with: the two known bases are the packaged default (`__commons__`) and the
//! literal `"default"`, and the parse is deliberately conservative — a name
//! that does not end in one of those two known suffixes is never guessed at,
//! because a wrong slug boundary would record the wrong owning tenant.

use std::path::Path;

use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_storage_recovery::physical::read_only::open_read_only;
use medulla_store::redb_store::shard::{Shard, ShardWrite};
use medulla_store::redb_store::store_read::{
    decode_meta_record, encode_meta_record, GraphMetaRecord,
};
use medulla_store::redb_store::store_types::GRAPH_META;
use redb::{ReadableDatabase, ReadableTable};

/// The canonical name prefix of a tenant graph. The one string this step
/// reads a graph name for; MEDULLA-IDENTITY-R765.2's census exempts it here
/// and nowhere else.
const TENANT_NAME_PREFIX: &str = "tenant__";

/// The two bases the `tenant__<slug>__<base>` convention is actually called
/// with in the real corpus: the packaged default and the literal `"default"`.
const KNOWN_BASES: [&str; 2] = ["__commons__", "default"];

/// The owning tenant slug of a canonical tenant graph name, mirroring the
/// conservative known-bases parse of the removed name parser exactly: only
/// the two known suffixes are recognised, and an empty slug is not one.
fn canonical_tenant_slug(name: &str) -> Option<String> {
    let rest = name.strip_prefix(TENANT_NAME_PREFIX)?;
    for base in KNOWN_BASES {
        let suffix = format!("__{base}");
        if let Some(slug) = rest.strip_suffix(suffix.as_str()) {
            if !slug.is_empty() {
                return Some(slug.to_string());
            }
        }
    }
    None
}

/// Record the owning tenant of every existing tenant graph of one graph
/// shard store from its canonical name, in ONE durable write. Returns the
/// number of rows written: zero means the step was a no-op (every tenant
/// graph already records its owning tenant, or the store holds none).
///
/// A name that claims the tenant prefix without a canonical form refuses the
/// step: the store keeps its records and the engine refuses to open, because
/// guessing an owning tenant from a malformed name is exactly what this row
/// retires.
pub fn record_tenant_graph_owners(path: &Path) -> Result<usize, String> {
    // Planned read-only: a writable open commits its own bookkeeping, so it would
    // change the bytes of a store that has nothing to record.
    let rewrites = plan_owner_rewrites(path)?;
    if rewrites.is_empty() {
        return Ok(0);
    }
    write_owner_records(&Shard::open(path)?, rewrites)
}

/// Every `graph_meta` row that needs an owner record, with the slug to
/// record. Rows that already record an owner are skipped; rows that are not
/// tenant graphs by name are left as they are; a malformed tenant name
/// refuses the whole step before anything is written.
fn plan_owner_rewrites(path: &Path) -> Result<Vec<(String, GraphMetaRecord, String)>, String> {
    let store = open_read_only(path, None)?;
    let read = store.database().begin_read().map_err(|e| e.to_string())?;
    let catalog = read.open_table(GRAPH_META).map_err(|e| e.to_string())?;
    let mut rewrites = Vec::new();
    for row in catalog.iter().map_err(|e| e.to_string())? {
        let (key, value) = row.map_err(|e| e.to_string())?;
        let graph = key.value().to_string();
        let record = decode_meta_record(&graph, value.value())?;
        if record.owner.is_some() {
            // The entry already records its owning tenant: skipped, which
            // is what makes a second run a no-op.
            continue;
        }
        match canonical_tenant_slug(&record.name) {
            Some(slug) => rewrites.push((graph, record, slug)),
            None if record.name.starts_with(TENANT_NAME_PREFIX) => {
                return Err(format!(
                    "graph '{}' names a tenant graph but is not one of the canonical \
                     `tenant__<slug>__<base>` forms; the owner upgrade refuses it rather \
                     than guessing an owning tenant",
                    record.name
                ));
            }
            // Not a tenant graph by name: its record stays exactly as it is.
            None => {}
        }
    }
    Ok(rewrites)
}

/// The one durable write of the planned records, through the same admitted
/// maintenance lane the engine's own graph_meta writers use: every rewrite
/// commits with the row's existing identity preserved and the kind/id record
/// of MEDULLA-IDENTITY-R765.1 written.
fn write_owner_records(
    shard: &Shard,
    rewrites: Vec<(String, GraphMetaRecord, String)>,
) -> Result<usize, String> {
    let op_id = "graph_meta/tenant-owner-upgrade";
    let (group, batches) = shard.admit_maintenance(&[], op_id)?;
    let write = ShardWrite::open(shard, &group, &[], &batches)?;
    let result = (|| {
        let mut meta = write
            .control()
            .open_table(GRAPH_META)
            .map_err(|e| e.to_string())?;
        for (graph, record, slug) in &rewrites {
            let encoded = encode_meta_record(
                &record.name,
                GraphType::Tenant,
                &record.incarnation_id,
                record.schema_sources.as_ref(),
                record.importing.as_deref(),
                Some(slug),
            )?;
            meta.insert(graph.as_str(), encoded.as_slice())
                .map_err(|e| e.to_string())?;
        }
        Ok(rewrites.len())
    })();
    let finished = write.finish();
    match (result, finished) {
        (Ok(_), Ok(())) => shard.commit_drain(group, &batches, 0)?,
        (Err(error), _) | (Ok(_), Err(error)) => {
            shard.mutations().abort_group(group)?;
            return Err(error);
        }
    }
    Ok(rewrites.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-IDENTITY-R765.6
    #[test]
    fn the_canonical_parse_is_conservative_and_records_the_slug() {
        // Both bases the convention is actually called with, for the same
        // tenant, parse to the same slug.
        assert_eq!(
            canonical_tenant_slug("tenant__homelab____commons__"),
            Some("homelab".to_string())
        );
        assert_eq!(
            canonical_tenant_slug("tenant__homelab__default"),
            Some("homelab".to_string())
        );
        // A name that does not end in a known base is never guessed at.
        assert_eq!(canonical_tenant_slug("tenant__notes"), None);
        assert_eq!(canonical_tenant_slug("tenant____default"), None);
        assert_eq!(canonical_tenant_slug("tenant__"), None);
        assert_eq!(canonical_tenant_slug("plain-graph"), None);
        assert_eq!(canonical_tenant_slug("__commons__"), None);
    }

    fn file_digest(path: &Path) -> Vec<u8> {
        use sha2::{Digest, Sha256};
        Sha256::digest(std::fs::read(path).unwrap()).to_vec()
    }

    // spec: MEDULLA-IDENTITY-R765.6
    #[test]
    fn the_owner_upgrade_records_every_tenant_graph_once_and_is_a_no_op_on_the_second_run() {
        use medulla_store::redb_store::sanitize;
        use medulla_store::redb_store::store_read::write_graph_meta_with_incarnation;
        use std::collections::HashMap;

        /// The store of a deployment that predates the recorded ownership: every
        /// graph_meta row as the engine's own durable writer left it, without an
        /// owner field.
        fn plant_store(path: &Path, graphs: &[(&str, GraphType, &str)]) {
            let shard = Shard::open(path).unwrap();
            for (name, graph_type, incarnation) in graphs {
                write_graph_meta_with_incarnation(
                    &shard,
                    &sanitize(name),
                    name,
                    *graph_type,
                    incarnation,
                )
                .unwrap();
            }
        }

        fn rows_of(path: &Path) -> HashMap<String, GraphMetaRecord> {
            let shard = Shard::open(path).unwrap();
            let control = shard.control_read().unwrap();
            let catalog = control.open_owner_table(GRAPH_META).unwrap();
            let mut rows = HashMap::new();
            for row in catalog.iter().unwrap() {
                let (key, value) = row.unwrap();
                let record = decode_meta_record(key.value(), value.value()).unwrap();
                rows.insert(record.name.clone(), record);
            }
            rows
        }

        let directory = medulla_direct_state::direct_state::private_local_tempdir();
        let path = directory.path().join("graph-0.redb");
        // The canonical `tenant__<slug>__<base>` forms of two tenants — the
        // packaged-default base and the literal `"default"` — plus one graph that
        // is not a tenant graph at all and must be left as it is.
        let planted = [
            (
                "tenant__acme__default",
                GraphType::Agent,
                "incarnation:acme",
            ),
            (
                "tenant__bravo____commons__",
                GraphType::Agent,
                "incarnation:bravo",
            ),
            ("plain-graph", GraphType::Global, "incarnation:plain"),
        ];
        plant_store(&path, &planted);

        // The upgrade records every existing tenant graph from its canonical
        // name, once: the two tenant graphs are rewritten with their owning
        // tenant, the non-tenant graph is not.
        assert_eq!(record_tenant_graph_owners(&path).unwrap(), 2);
        let rows = rows_of(&path);
        let acme = rows.get("tenant__acme__default").unwrap();
        assert_eq!(acme.graph_type, GraphType::Tenant);
        assert_eq!(acme.owner.as_deref(), Some("acme"));
        assert_eq!(
            acme.incarnation_id, "incarnation:acme",
            "the row's durable identity is preserved"
        );
        let bravo = rows.get("tenant__bravo____commons__").unwrap();
        assert_eq!(bravo.graph_type, GraphType::Tenant);
        assert_eq!(bravo.owner.as_deref(), Some("bravo"));
        let plain = rows.get("plain-graph").unwrap();
        assert_eq!(plain.graph_type, GraphType::Global);
        assert_eq!(plain.owner, None, "a non-tenant graph keeps its record");

        // The second run is a no-op: every entry already records its owning
        // tenant, so the store is left byte-identical.
        let before = file_digest(&path);
        assert_eq!(record_tenant_graph_owners(&path).unwrap(), 0);
        assert_eq!(file_digest(&path), before, "the second run writes nothing");

        // A name that claims the tenant prefix without a canonical form refuses
        // the step rather than guessing an owning tenant: the store keeps its
        // records byte-identical.
        let corrupt = directory.path().join("graph-corrupt.redb");
        plant_store(
            &corrupt,
            &[("tenant__broken", GraphType::Agent, "incarnation:broken")],
        );
        let before = file_digest(&corrupt);
        let error = record_tenant_graph_owners(&corrupt).unwrap_err();
        assert!(error.contains("tenant__broken"), "{error}");
        assert_eq!(
            file_digest(&corrupt),
            before,
            "a refused step writes nothing"
        );
    }
}
