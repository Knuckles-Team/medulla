//! The per-actor scope sets of the classification table (MEDULLA-PLACEMENT-R790.3).
//!
//! Every originator-caused actor of `specs/engine-identity-and-scope/research.md`
//! records the narrowed scope set its row names in the authority record captured
//! at enqueue ([`crate::JobAuthority`]). The sets live here — beside the record
//! they narrow — so the actor that captures a record and the bound test
//! (`crates/medulla-h-jobs/src/jobs/graph_tests.rs::every_background_actor_runs_as_a_job_with_its_originator`)
//! read the one source, and no actor carries a private copy that can drift.
//!
//! The sets are exactly the table's "scopes the job needs" column, and nothing
//! else: a scope the originator does not hold is refused at capture
//! ([`crate::JobAuthority::capture`]), and a scope the originator no longer holds
//! ends the job failed at the runner's re-check (MEDULLA-IDENTITY-R761.1).

/// The scopes the schedule tick's fired job needs (MEDULLA-PLACEMENT-R790.3, the
/// Schedule-tick row): the tick submits the fired window's `AnalyticsJob` Submit —
/// whose ledger row requires `jobs:write` — and writes the window's nodes as the
/// schedule owner, the `_owner` of the `Schedule` node the table names.
pub const SCHEDULE_TICK_SCOPES: &[&str] = &["work:submit", "jobs:write", "node:write"];

/// The scopes the paper intake registration needs (the Paper-intake row): read
/// and write on the commons graph, and nothing else.
pub const PAPER_INTAKE_SCOPES: &[&str] = &["node:read", "node:write"];

/// The policy-evolution scopes the planner promotion checks, one per step (the
/// Planner-promotion row): `Decide`, committing the `Promotion` record, moving
/// the champion pointer, writing the `PolicyEvaluation`, publishing the
/// `PlannerCostHead` revisions and publishing the one `FeatureSchema` pin.
pub const PLANNER_PROMOTION_SCOPES: &[&str] = &[
    "query:decide",
    "agent:decision-write",
    "admin:decision-head",
    "admin:policy-evaluation-write",
    "admin:decision-policy",
    "admin:decision-catalog",
];

/// The scopes the bundle import recovery needs (the Bundle-import-recovery row):
/// `kg:write` on the import's graphs. The row's note that the actor "carries
/// `graph:admin` today" is the capability policy's own requirement of
/// `DeleteGraph` (`medulla-capabilities` domains), which the recovery path
/// dispatches; the actor's own rights stop at the import's graphs.
pub const BUNDLE_IMPORT_RECOVERY_SCOPES: &[&str] = &["kg:write", "graph:admin"];

/// The scopes the impact watch's writeback needs (the Impact-watch row): the
/// watch writes the recomputed impact region as the writer of the `ImpactWatch`
/// node, its `_owner_id`, and nothing else.
pub const IMPACT_WATCH_SCOPES: &[&str] = &["mining:write"];

/// The scopes the attached poll's commit needs (the Attached-poll row): ingest
/// write and read on the capture graph, and nothing else.
pub const ATTACHED_POLL_SCOPES: &[&str] = &["ingest:write", "ingest:read"];

/// The scopes the repository enrich index follow-on needs (the Repository
/// enrich index follow-on row): the three scopes its envelope apply needs, and
/// nothing else. The originator is the principal that ran the `IndexRepository`
/// whose follow-on work item the consumer claims; the work item names it.
pub const REPOSITORY_ENRICH_SCOPES: &[&str] =
    &["graph:write", "ingest:write", "repository:enrich:commit"];

/// The scopes the connector-pack projection needs (the Connector-pack row):
/// read and write on the `pack__<connector>` graph the pack projects to.
pub const CONNECTOR_PACK_PROJECTION_SCOPES: &[&str] = &["kg:read", "kg:write"];

/// The scope the catalog of a connector pack is written with, as the agent that described the
/// pack: the scope of the served change envelope it goes through, and nothing else.
pub const CONNECTOR_CATALOG_SCOPES: &[&str] = &["ingest:write"];

/// The scopes the native-component projection needs: it writes the tenant's `component__<digest>`
/// graph through the same gateway commit as the connector-pack projection, so it holds the same
/// read and write set, as the principal that published the component revision.
pub const NATIVE_COMPONENT_PROJECTION_SCOPES: &[&str] = &["kg:read", "kg:write"];

/// The scopes the Agent Library projection needs (the Agent Library row):
/// ingest write and read, and nothing else.
pub const AGENT_LIBRARY_PROJECTION_SCOPES: &[&str] = &["ingest:write", "ingest:read"];

/// The scopes the retention cleanup step needs (the Retention-cleanup row):
/// the served `RetentionCleanupRun` method's own scope, and nothing else. The
/// originator is the operator who installed the policy, recorded on the policy.
pub const RETENTION_CLEANUP_SCOPES: &[&str] = &["retention:run"];

/// The scopes the sealed record expiry sweep needs (the Sealed-record-expiry
/// row): `record:retire`, the served `RetireSealedRecord` method's own scope,
/// and nothing else. The originator is the operator who installed the sealed
/// retention policy, named at install.
pub const SEALED_RETENTION_SCOPES: &[&str] = &["record:retire"];

/// The scopes the delivery recovery needs (the Delivery-recovery row): `node:write`
/// for the recovery commit — it is a `BatchUpdate`, whose ledger row requires
/// `node:write` — and `lane:read` for the lane-lease status read, the served
/// `DevelopmentLaneStatus`'s own ledger row, and nothing else. The engine's scope
/// registry has no `delivery:write` scope; the row never holds `kg:admin`. The
/// originator is the sender of the delivery whose assignment lost its lease,
/// named by the delivery record's mandate.
pub const DELIVERY_RECOVERY_SCOPES: &[&str] = &["node:write", "lane:read"];

/// The authority record of one actor for `originator` in `tenant`, naming exactly the
/// row's `needed` scope set, sorted and de-duplicated (MEDULLA-PLACEMENT-R790.1.1).
///
/// The record makes no hold claim: at enqueue a background actor holds no verified context of
/// its originator, so there is nothing to compare the needed set with. The hold is decided
/// when the job runs, by the runner's re-check of what the originator holds then
/// ([`crate::JobAuthority::recheck`], MEDULLA-IDENTITY-R761.1). An empty originator or tenant
/// is still refused.
pub fn actor_authority(
    originator: &str,
    tenant: &str,
    needed: &[&str],
) -> Result<crate::JobAuthority, crate::JobAuthorityRefusal> {
    if originator.is_empty() || tenant.is_empty() {
        return Err(crate::JobAuthorityRefusal::NoOriginator);
    }
    let mut scopes: Vec<String> = needed.iter().map(|scope| (*scope).to_string()).collect();
    scopes.sort();
    scopes.dedup();
    Ok(crate::JobAuthority {
        originator: originator.to_string(),
        tenant: tenant.to_string(),
        scopes,
        delegation: Vec::new(),
        run: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-PLACEMENT-R790.1.1
    #[test]
    fn an_actor_record_runs_only_while_its_originator_holds_every_needed_scope() {
        use crate::JobAuthorityVerdict;
        let record = actor_authority("agent:owner", "tenant-a", DELIVERY_RECOVERY_SCOPES).unwrap();
        assert_eq!(record.scopes, ["lane:read", "node:write"]);
        let held = |scopes: &[&str]| -> Vec<String> {
            scopes.iter().map(|scope| (*scope).to_string()).collect()
        };
        // The record is only the needed set: what the originator holds is decided at run time.
        assert_eq!(
            record.recheck(true, &held(&["lane:read", "node:write"])),
            JobAuthorityVerdict::Mint
        );
        assert_eq!(
            record.recheck(true, &held(&["node:write"])),
            JobAuthorityVerdict::Narrowed
        );
        assert_eq!(
            record.recheck(true, &held(&[])),
            JobAuthorityVerdict::Revoked
        );
        assert_eq!(
            record.recheck(false, &held(&["lane:read", "node:write"])),
            JobAuthorityVerdict::Revoked
        );
        assert_eq!(
            actor_authority("", "tenant-a", DELIVERY_RECOVERY_SCOPES),
            Err(crate::JobAuthorityRefusal::NoOriginator)
        );
        assert_eq!(
            actor_authority("agent:owner", "", DELIVERY_RECOVERY_SCOPES),
            Err(crate::JobAuthorityRefusal::NoOriginator)
        );
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn the_actor_scope_sets_are_the_classification_tables_and_nothing_else() {
        assert_eq!(
            SCHEDULE_TICK_SCOPES,
            &["work:submit", "jobs:write", "node:write"]
        );
        assert_eq!(PAPER_INTAKE_SCOPES, &["node:read", "node:write"]);
        assert_eq!(PLANNER_PROMOTION_SCOPES.len(), 6);
        assert_eq!(BUNDLE_IMPORT_RECOVERY_SCOPES, &["kg:write", "graph:admin"]);
        assert_eq!(IMPACT_WATCH_SCOPES, &["mining:write"]);
        assert_eq!(ATTACHED_POLL_SCOPES, &["ingest:write", "ingest:read"]);
        assert_eq!(
            REPOSITORY_ENRICH_SCOPES,
            &["graph:write", "ingest:write", "repository:enrich:commit"]
        );
        assert_eq!(CONNECTOR_PACK_PROJECTION_SCOPES, &["kg:read", "kg:write"]);
        assert_eq!(NATIVE_COMPONENT_PROJECTION_SCOPES, &["kg:read", "kg:write"]);
        assert_eq!(
            AGENT_LIBRARY_PROJECTION_SCOPES,
            &["ingest:write", "ingest:read"]
        );
        assert_eq!(RETENTION_CLEANUP_SCOPES, &["retention:run"]);
        assert_eq!(SEALED_RETENTION_SCOPES, &["record:retire"]);
        assert_eq!(DELIVERY_RECOVERY_SCOPES, &["node:write", "lane:read"]);
        // Every set names domains, and the captured record stores the sorted,
        // de-duplicated set with the originator and tenant the actor names.
        let record = actor_authority("principal:sha256:test", "tenant-a", SCHEDULE_TICK_SCOPES)
            .expect("the row's set captures");
        assert_eq!(record.originator, "principal:sha256:test");
        assert_eq!(record.tenant, "tenant-a");
        let mut sorted = record.scopes.clone();
        sorted.sort();
        assert_eq!(record.scopes, sorted);
        assert_eq!(record.scopes.len(), 3);
        // An empty originator or tenant is refused: the record names no one.
        assert!(actor_authority("", "tenant-a", PAPER_INTAKE_SCOPES).is_err());
        assert!(actor_authority("principal:sha256:test", "", PAPER_INTAKE_SCOPES).is_err());
    }
}
