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
//! * every other row is left exactly as it is, also one whose name begins with
//!   the tenant prefix in another form. A caller may give a graph such a name,
//!   so it proves no owning tenant and none is recorded: the graph stays
//!   readable to the callers its stored grants admit, and to nobody else.
//!   The step names these graphs, and the store opens.
//!
//! The canonical form is the one the `tenant_graph_name`/`tenant__<slug>__<base>`
//! naming convention (agent-utilities' shard topology) is actually called
//! with: the two known bases are the packaged default (`__commons__`) and the
//! literal `"default"`, and the parse is deliberately conservative — a name
//! that does not end in one of those two known suffixes is never guessed at,
//! because a wrong slug boundary would record the wrong owning tenant.

use std::path::Path;

use super::report::StoreReport;

use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_storage_recovery::physical::read_only::open_read_only;
use medulla_storage_recovery::row_upgrade::problems::Problems;
use medulla_store::redb_store::shard::{Shard, ShardWrite};
use medulla_store::redb_store::store_read::{
    decode_meta_record, encode_meta_record, GraphMetaRecord,
};
use medulla_store::redb_store::store_types::GRAPH_META;
use redb::{ReadTransaction, ReadableDatabase, ReadableTable};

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

/// What one run of the step did to one graph shard store.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct OwnerRecords {
    /// The rows written with their owning tenant, or, in a plan, the rows that wait for it.
    pub recorded: usize,
    /// The graphs that wait for their owning tenant, in a plan.
    pub waiting: Vec<String>,
    /// The graphs whose name begins with the tenant prefix but proves no owning tenant.
    pub without_owner: Vec<String>,
}

/// The most graph names one report line spells out.
const NAMED_GRAPHS: usize = 20;

impl OwnerRecords {
    /// `report` with the note of the graphs that keep no owning tenant.
    pub(super) fn annotate(&self, mut report: StoreReport) -> StoreReport {
        if !self.waiting.is_empty() {
            report.detail = format!(
                "{}; the upgrade records the owning tenant of {}",
                report.detail,
                named(&self.waiting)
            );
        }
        if let Some(note) = self.without_owner_note() {
            report.detail = format!("{}; {note}", report.detail);
        }
        report
    }

    /// The report line of the graphs that keep no owning tenant; `None` when there is none.
    pub fn without_owner_note(&self) -> Option<String> {
        if self.without_owner.is_empty() {
            return None;
        }
        Some(format!(
            "no owning tenant is recorded for {}: the name does not prove one; the stored \
             grants still decide who reads the graph, and an administrator can grant access to it",
            named(&self.without_owner)
        ))
    }
}

/// The names of `graphs`, the ones past the limit as a count.
fn named(graphs: &[String]) -> String {
    let shown = graphs.len().min(NAMED_GRAPHS);
    let names = graphs[..shown].join(", ");
    match graphs.len() - shown {
        0 => names,
        hidden => format!("{names} and {hidden} more"),
    }
}

/// Record the owning tenant of every existing tenant graph of one graph
/// shard store from its canonical name, in ONE durable write. No row is
/// written when every tenant graph already records its owning tenant, or the
/// store holds none.
pub fn record_tenant_graph_owners(path: &Path) -> Result<OwnerRecords, String> {
    // Planned read-only: a writable open commits its own bookkeeping, so it would
    // change the bytes of a store that has nothing to record.
    let (rewrites, without_owner) = plan_owner_rewrites(path)?;
    let recorded = if rewrites.is_empty() {
        0
    } else {
        write_owner_records(&Shard::open(path)?, rewrites)?
    };
    Ok(OwnerRecords {
        recorded,
        waiting: Vec::new(),
        without_owner,
    })
}

/// What [`record_tenant_graph_owners`] would do to the store at `path`; nothing is written.
pub(super) fn planned_tenant_graph_owners(path: &Path) -> Result<OwnerRecords, String> {
    let (rewrites, without_owner) = plan_owner_rewrites(path)?;
    Ok(OwnerRecords {
        recorded: rewrites.len(),
        waiting: rewrites
            .into_iter()
            .map(|(_, record, _)| record.name)
            .collect(),
        without_owner,
    })
}

/// Every graph record of a shard can be read; the error names the ones that can not.
pub(super) fn check_graph_records(read: &ReadTransaction) -> Result<(), String> {
    plan_in(read).map(drop)
}

/// The rows that need an owner record, each with the slug to record.
type OwnerRewrites = Vec<(String, GraphMetaRecord, String)>;

/// Every `graph_meta` row that needs an owner record, and the names that begin with the tenant
/// prefix without proving an owner. Rows that already record an owner are skipped.
fn plan_owner_rewrites(path: &Path) -> Result<(OwnerRewrites, Vec<String>), String> {
    let store = open_read_only(path, None)?;
    let read = store.database().begin_read().map_err(|e| e.to_string())?;
    plan_in(&read)
}

fn plan_in(read: &ReadTransaction) -> Result<(OwnerRewrites, Vec<String>), String> {
    let catalog = read.open_table(GRAPH_META).map_err(|e| e.to_string())?;
    let (mut rewrites, mut without_owner) = (Vec::new(), Vec::new());
    let mut problems = Problems::default();
    for row in catalog.iter().map_err(|e| e.to_string())? {
        let (key, value) = row.map_err(|e| e.to_string())?;
        let graph = key.value().to_string();
        let record = match decode_meta_record(&graph, value.value()) {
            Ok(record) => record,
            Err(error) => {
                problems.add(format!(
                    "the record of graph {graph} is unreadable: {error}"
                ));
                continue;
            }
        };
        if record.owner.is_some() {
            // The entry already records its owning tenant: skipped, which
            // is what makes a second run a no-op.
            continue;
        }
        match canonical_tenant_slug(&record.name) {
            Some(slug) => rewrites.push((graph, record, slug)),
            None if record.name.starts_with(TENANT_NAME_PREFIX) => without_owner.push(record.name),
            None => {}
        }
    }
    problems.into_result()?;
    Ok((rewrites, without_owner))
}

/// The one durable write of the planned records, through the same admitted
/// maintenance lane the engine's own graph_meta writers use: every rewrite
/// commits with the row's existing identity preserved and the kind/id record
/// of MEDULLA-IDENTITY-R765.1 written.
fn write_owner_records(shard: &Shard, rewrites: OwnerRewrites) -> Result<usize, String> {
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
                    None,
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
        assert_eq!(record_tenant_graph_owners(&path).unwrap().recorded, 2);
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
        assert_eq!(
            record_tenant_graph_owners(&path).unwrap(),
            OwnerRecords::default()
        );
        assert_eq!(file_digest(&path), before, "the second run writes nothing");

        // Every other name keeps its record: one the engine or a host builds from a tenant id,
        // one with a base of its own, an empty slug, and the reserved graphs. Nothing is
        // written, and the names that begin with the tenant prefix are reported.
        let other = directory.path().join("graph-other.redb");
        let names = [
            "tenant__local",
            "tenant__acme__notes",
            "tenant____default",
            "tenant__",
            "__commons__",
            "__control__",
            "__anything__",
            "team:tenant__acme__default",
        ];
        let planted: Vec<_> = names.map(|name| (name, GraphType::Agent, name)).into();
        plant_store(&other, &planted);
        let before = file_digest(&other);
        for _ in 0..2 {
            let mut done = record_tenant_graph_owners(&other).unwrap();
            assert_eq!(done.recorded, 0);
            let note = done.without_owner_note().unwrap();
            assert!(note.contains("tenant__local"), "{note}");
            done.without_owner.sort();
            assert_eq!(
                done.without_owner,
                [
                    "tenant__",
                    "tenant____default",
                    "tenant__acme__notes",
                    "tenant__local"
                ]
            );
        }
        assert_eq!(file_digest(&other), before, "the step writes nothing");
        let rows = rows_of(&other);
        for name in names {
            let row = rows.get(name).unwrap();
            assert_eq!(
                (row.graph_type, row.owner.as_deref()),
                (GraphType::Agent, None)
            );
        }
    }
}
