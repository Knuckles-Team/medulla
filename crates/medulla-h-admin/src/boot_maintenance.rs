//! Post-bind boot maintenance (MEDULLA-DURABLE-KERNEL-R006.4, G9): the boot work
//! that is RAM re-hydration / crash-window residual closing, NOT a serving
//! precondition — the materialized-view reload and the time-series startup
//! reconciliation.
//!
//! Pre-G9 both ran on the pre-listener critical path (`start_raft_and_
//! matview_reload`, the tail of `recover_durable_catalog`): there they queued
//! behind background maintenance holding the `ServerState` write lock (the
//! connector-pack-projection drain opened the agent-library store under it)
//! and made the listeners — the only thing that marks the engine up — wait
//! minutes on a large store, with nothing logged for the whole interval.
//! They now run as background tasks spawned AFTER the primary listeners have
//! bound (`server_startup::serve_transports` places the hook right after the
//! bind), so the pre-listener path never waits on them, and each logs its
//! start and completion (counts + elapsed) — a multi-minute pass must never
//! again be invisible in the log.

#[cfg(all(feature = "redb", feature = "tsdb"))]
use medulla_persistence::AsRedb;
use std::sync::Arc;
#[cfg(any(
    feature = "compute-dist",
    feature = "matview",
    all(feature = "redb", feature = "tsdb"),
))]
use std::time::Instant;

use tokio::sync::RwLock;

use medulla_server_api::state::ServerState;

/// The task-registry entry of one maintenance job (MEDULLA-OBSERVE-R003.6).
#[cfg(any(feature = "redb", feature = "compute-dist", feature = "matview"))]
fn maintenance_task(name: &str) -> medulla_observe::registry::tasks::TaskSpec {
    medulla_observe::registry::tasks::TaskSpec {
        name: name.to_string(),
        owner: "boot-maintenance".to_string(),
        kind: medulla_observe::registry::tasks::TaskKind::Maintenance,
    }
}

/// Spawn the post-bind maintenance tasks. Called from `serve_transports`
/// after the primary listener(s) have bound — the one boot point where
/// "the engine is up" is already true.
pub async fn spawn_post_bind_maintenance(state: Arc<RwLock<ServerState>>) {
    // Both tasks are feature-gated; without either there is nothing to do.
    let _ = &state;
    // MEDULLA-OBSERVE-R008.2: the reports of the boots before this one load before any step of
    // this boot is recorded, and this boot's report is stored once its boot tasks have ended.
    #[cfg(feature = "redb")]
    load_previous_startup_reports(&state).await;
    // The last step of a store upgrade; a store that no upgrade marked has nothing to rewrite.
    if let Some(data_dir) = medulla_h_admin_content::namespace_migration::pending(&state).await {
        medulla_h_admin_content::namespace_migration::spawn(state.clone(), data_dir);
    }
    #[cfg(any(feature = "compute-dist", feature = "matview"))]
    spawn_matview_reload(state.clone());
    #[cfg(all(feature = "redb", feature = "tsdb"))]
    spawn_time_series_reconcile(state.clone()).await;
    #[cfg(feature = "redb")]
    spawn_startup_report_persist(state);
}

/// The tasks whose end closes the boot report.
#[cfg(feature = "redb")]
pub const BOOT_TASKS: [&str; 3] = [
    medulla_h_admin_content::namespace_migration::TASK_NAME,
    "matview-reload",
    "time-series-reconcile",
];

/// How often the persist task checks that the boot tasks have ended.
#[cfg(feature = "redb")]
const BOOT_POLL: std::time::Duration = std::time::Duration::from_millis(250);

/// Load the stored reports of the earlier boots into the process-wide startup report. A build
/// without a persist directory has none; a store that cannot be read is logged and the boot
/// goes on without a history.
#[cfg(feature = "redb")]
async fn load_previous_startup_reports(state: &Arc<RwLock<ServerState>>) {
    let store = {
        let guard = state.read().await;
        if guard.persist_dir.is_none() {
            return;
        }
        medulla_persistence::observe_startup_store::shared_observe_startup_store(&guard)
    };
    match store.and_then(|store| store.list()) {
        Ok(previous) => medulla_observe::startup().load_previous(previous),
        Err(error) => tracing::warn!(%error, "the earlier startup reports could not be read"),
    }
}

/// Store this boot's report once the boot tasks have ended, keeping the newest
/// `observe.startup_reports_kept` (one write per boot). The task is registered as
/// `startup-report`.
#[cfg(feature = "redb")]
fn spawn_startup_report_persist(state: Arc<RwLock<ServerState>>) {
    medulla_observe::spawn::spawn(maintenance_task("startup-report"), async move {
        let mut polls = 0_u64;
        while medulla_observe::global()
            .live()
            .iter()
            .any(|row| BOOT_TASKS.contains(&row.name.as_str()))
        {
            polls += 1;
            medulla_observe::spawn::progress(
                medulla_observe::registry::tasks::ProgressCursor::Counter(polls),
                polls,
            );
            tokio::time::sleep(BOOT_POLL).await;
        }
        let store = {
            let guard = state.read().await;
            if guard.persist_dir.is_none() {
                return Ok(());
            }
            medulla_persistence::observe_startup_store::shared_observe_startup_store(&guard)?
        };
        let report = medulla_observe::startup().finish();
        let keep = medulla_observe::settings::startup_reports_kept();
        medulla_server_api::api::dispatch_support::blocking_task("startup report", move || {
            store.put(&report, keep)
        })
        .await
        .map_err(|error| format!("INTERNAL: {error}"))
    });
}

/// Re-hydrate the in-RAM materialized-view index from the durable tier as a
/// background task (CONCEPT:MEDULLA-KG.storage.feature). No correctness
/// requirement to precede serving, and it must never hold the pre-listener
/// path up (MEDULLA-DURABLE-KERNEL-R006.4).
#[cfg(any(feature = "compute-dist", feature = "matview"))]
fn spawn_matview_reload(state: Arc<RwLock<ServerState>>) {
    // A registered task (MEDULLA-OBSERVE-R003.6): `Introspect tasks` shows the reload while it
    // runs and how it ended.
    medulla_observe::spawn::spawn(maintenance_task("matview-reload"), async move {
        let started = Instant::now();
        let step = medulla_observe::startup().step("matview_reload", "");
        tracing::info!("post-bind maintenance: materialized-view reload started");
        let txn = medulla_server_ops::api::query_txn::txn_seam(&state).await;
        let reloaded = match txn {
            Some(txn) => txn.reload_matviews(&state).await,
            None => Err("INTERNAL: transaction seam is not installed".to_string()),
        };
        // The shadow checks of incremental plan views run on their own tick from here on
        // (MEDULLA-INCREMENTAL-VIEWS-R008.3).
        #[cfg(feature = "matview")]
        {
            if let Some(txn) = medulla_server_ops::api::query_txn::txn_seam(&state).await {
                if let Err(error) = txn.spawn_shadow_checks(state.clone()) {
                    tracing::warn!("matview shadow checks not started: {error}");
                }
            }
        }
        match reloaded {
            Ok(0) => {
                step.skipped("no materialized views to reload");
                tracing::info!(
                    "post-bind maintenance: materialized-view reload finished in {:.3}s \
                     (0 view(s) reloaded)",
                    started.elapsed().as_secs_f64()
                )
            }
            Ok(n) => {
                step.ok();
                tracing::info!(
                    "post-bind maintenance: reloaded {n} materialized view(s) from redb in \
                     {:.3}s (CONCEPT:MEDULLA-KG.storage.feature)",
                    started.elapsed().as_secs_f64()
                )
            }
            Err(e) => {
                step.failed("MATVIEW_RELOAD_FAILED");
                tracing::warn!("materialized-view reload skipped: {e}")
            }
        }
    });
}

/// Close the time-series crash-window residual as a background task
/// (CONCEPT:MEDULLA-KG.backend.ts-startup-reconcile, L16): a crash strictly
/// BETWEEN the two MEDULLA-P0-4 commits can leave the authoritative shard ahead
/// of the served `series.redb`. That is residual closing, not a serving
/// precondition — run it after the listeners bind (MEDULLA-DURABLE-KERNEL-R006.4).
/// The shard scan is synchronous redb I/O, so it runs off the reactor through
/// the usual blocking-task boundary.
#[cfg(all(feature = "redb", feature = "tsdb"))]
async fn spawn_time_series_reconcile(state: Arc<RwLock<ServerState>>) {
    // Snapshot the backend and served store under the read lock; the pass
    // itself needs no state at all.
    let (backend, series) = {
        let guard = state.read().await;
        (guard.persistence.clone(), guard.tsdb_store.clone())
    };
    let Some(backend) = backend else {
        return;
    };
    let Some(series) = series else {
        return;
    };
    medulla_observe::spawn::spawn(maintenance_task("time-series-reconcile"), async move {
        let started = Instant::now();
        let step = medulla_observe::startup().step("time_series_reconcile", "");
        tracing::info!(
            "post-bind maintenance: time-series startup reconciliation started \
             (CONCEPT:MEDULLA-KG.backend.ts-startup-reconcile)"
        );
        if backend.as_redb().is_none() {
            tracing::info!(
                "post-bind maintenance: time-series startup reconciliation \
                 skipped (no redb backend)"
            );
            step.skipped("no redb backend");
            return;
        }
        // The redb lookup is repeated INSIDE the blocking closure (it borrows
        // from the owned backend, which must be moved into the 'static
        // closure); the `None` arm is unreachable after the check above.
        let report = match medulla_server_api::api::dispatch_support::blocking_task(
            "time-series startup reconciliation",
            move || {
                let Some(redb) = backend.as_redb() else {
                    return Err("no redb persistence backend".to_string());
                };
                redb.reconcile_time_series_sync(&series)
            },
        )
        .await
        {
            Ok(report) => report,
            Err(error) => {
                tracing::error!(
                    code = "TS_STARTUP_RECONCILE_FAILED",
                    %error,
                    elapsed_ms = started.elapsed().as_millis() as u64,
                    "time-series startup reconciliation failed; the crash-window residual \
                     stays open until the next boot"
                );
                step.failed("TS_STARTUP_RECONCILE_FAILED");
                return;
            }
        };
        // Logged even when the work was zero — a zero-work boot used to log
        // nothing at all, and a slow one used to log nothing either
        // (MEDULLA-DURABLE-KERNEL-R006.4/.5).
        tracing::info!(
            series_examined = report.series_examined,
            series_reconciled = report.series_reconciled,
            points_replayed = report.points_replayed,
            projection_cursors_written = report.projection_cursors_written,
            elapsed_ms = started.elapsed().as_millis() as u64,
            "post-bind maintenance: time-series startup reconciliation complete"
        );
        step.ok();
    });
}
