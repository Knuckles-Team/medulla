//! `medulla-server restore` — rebuild a durable persist-dir from an MEDULLA-090 backup bundle (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore).
//!
//! Reads a backup bundle produced by the online backup path (`Method::Backup` /
//! `RedbBackend::backup`) — a directory of verbatim `graph-<n>.redb` shard
//! files + a `MANIFEST.json` — and rebuilds a fresh persist-dir from it, verbatim (value
//! blobs, encryption-at-rest ciphertext, and the KG-2.231 audit chain are copied
//! byte-for-byte). Mirrors the offline `migrate-shards` CLI (CONCEPT:MEDULLA-KG.sharding.atomic-shard-swap) — restore
//! delegates to that same verbatim-import engine.
//!
//! Run with NOTHING serving out of `--persist-dir` (redb holds an exclusive per-file
//! lock); `--persist-dir` must be empty of target shard files (it refuses to clobber).
//!
//! Point-in-time boundary (MEDULLA-DURABLE-KERNEL-R007.1): `--to-seq N` or
//! `--to-time <RFC3339>` (exactly one) names a typed
//! [`medulla_storage_recovery::recovery::archive::ReplayTarget`] the restore must replay to; the refusals
//! are typed ([`medulla_storage_recovery::recovery::archive::ArchiveRefusal`]) and happen before any
//! destination effect, so a refused restore writes no shard file. Without a
//! target the restore behaves exactly as before. `--archive` names the
//! durable-store backend spec the archive is bound to; only `directory://<bundle-dir>`
//! is accepted (the bundle directory itself carries the archive), anything
//! else refuses fail-closed.
//!
//! ```text
//! # Restore at the bundle's own shard count K (state K explicitly).
//! medulla-server restore --bundle /backups/medulla-2026-07-01 --persist-dir /var/lib/medulla --shards 1
//!
//! # Re-shard on restore: rebuild at a DIFFERENT K (each graph re-routed by MEDULLA-026).
//! medulla-server restore --bundle /backups/medulla-2026-07-01 --persist-dir /var/lib/medulla-k8 --shards 8
//!
//! # Point-in-time restore (exactly one of --to-seq / --to-time).
//! medulla-server restore --bundle /backups/medulla-2026-07-01 --persist-dir /var/lib/medulla \
//!     --shards 1 --archive directory:///backups/medulla-2026-07-01 --to-seq 90
//! ```

use std::path::Path;

use clap::Parser;

#[cfg(feature = "object-store")]
use medulla_persistence::backup_replay;
use medulla_persistence_shardops::backup;

/// The tenant name the archiver files every segment under
/// (`MEDULLA-ENGINE-PARITY-R016.1`).
#[cfg(feature = "object-store")]
const ARCHIVE_TENANT: &str = "engine";

/// The runtime the archive reads and the replay commits run on, as wide as the setting for the
/// cores says (MEDULLA-DURABLE-KERNEL-R957).
#[cfg(feature = "object-store")]
fn archive_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(medulla_resource::detect_capacity().reserved_cpus())
        .enable_all()
        .build()
        .unwrap_or_else(|error| {
            eprintln!("restore FAILED: runtime: {error}");
            std::process::exit(1);
        })
}

/// Exit on a refusal already serialized as JSON text; a plain failure keeps the
/// form on stderr.
#[cfg(feature = "object-store")]
fn refuse_text(error: &str) -> ! {
    if error.starts_with("{\"code\":") {
        println!("restore REFUSED: {error}");
        std::process::exit(2);
    }
    eprintln!("restore FAILED: {error}");
    std::process::exit(1);
}

#[derive(Parser, Debug)]
#[command(name = "medulla-server restore")]
#[command(
    about = "Rebuild a durable persist-dir from an MEDULLA-090 backup bundle (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore)"
)]
struct Args {
    /// Backup bundle directory (holds graph*.redb + MANIFEST.json).
    #[arg(long)]
    bundle: String,

    /// Destination persist dir to rebuild (must be free of target shard files).
    #[arg(long, env = "GRAPH_SERVICE_PERSIST_DIR")]
    persist_dir: String,

    /// Required target shard count K. Use the bundle's K for a 1:1 restore or a
    /// different K to re-shard through MEDULLA-026 `FNV-1a % K`.
    #[arg(long)]
    shards: usize,

    /// Durable-store backend spec the archive is bound to
    /// (MEDULLA-DURABLE-KERNEL-R007.1). Only `directory://<bundle-dir>` is
    /// accepted — the bundle directory itself carries the archive; anything
    /// else refuses fail-closed before any destination effect.
    #[arg(long, value_name = "BACKEND_SPEC")]
    archive: Option<String>,

    /// Replay to and including this sequence number (exactly one of
    /// `--to-seq`/`--to-time`).
    #[arg(long, value_name = "SEQ")]
    to_seq: Option<u64>,

    /// Replay to and including this RFC3339 UTC timestamp (exactly one of
    /// `--to-seq`/`--to-time`).
    #[arg(long, value_name = "RFC3339")]
    to_time: Option<String>,

    /// Restore a bundle whose records name files that it does not hold, and count these references.
    /// Without it such a bundle is refused (MEDULLA-DURABLE-KERNEL-R862.19).
    #[arg(long)]
    allow_dangling: bool,
}

impl Args {
    /// The command line that runs this restore again. It is stored in the marker and shown in a
    /// refusal, so it must hold no secret: `--archive` accepts only a local directory.
    fn command(&self) -> String {
        let mut words = vec![
            "medulla-server restore --bundle".to_string(),
            quoted(&self.bundle),
            "--persist-dir".to_string(),
            quoted(&self.persist_dir),
            format!("--shards {}", self.shards),
        ];
        if let Some(archive) = &self.archive {
            words.push(format!("--archive {}", quoted(archive)));
        }
        if let Some(sequence) = self.to_seq {
            words.push(format!("--to-seq {sequence}"));
        }
        if let Some(time) = &self.to_time {
            words.push(format!("--to-time {}", quoted(time)));
        }
        if self.allow_dangling {
            words.push("--allow-dangling".to_string());
        }
        words.join(" ")
    }
}

/// `word` as one word of a shell command.
fn quoted(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./:=+,@%".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        return word.to_string();
    }
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// The accepted `--archive` backend specs (R007.1): a `directory://` URL whose
/// path is the bundle directory (several leading slashes trimmed to one). Any
/// other form refuses: restore never guesses at a backend spec it cannot bind.
fn parse_archive_spec(spec: &str) -> Option<String> {
    spec.strip_prefix("directory://")
        .map(|rest| format!("/{}", rest.trim_start_matches('/')))
}

/// Exit with a typed, JSON refusal on stdout — the refusal is already
/// serialized before this returns, and nothing in the caller has touched the
/// destination (fail-closed by construction).
fn refuse_typed(refusal: &medulla_storage_recovery::recovery::archive::ArchiveRefusal) -> ! {
    let body = serde_json::to_string(refusal).unwrap_or_else(|_| format!("{refusal:?}"));
    println!("restore REFUSED: {body}");
    std::process::exit(2);
}

pub(crate) fn run(argv: Vec<std::ffi::OsString>) {
    let args = Args::parse_from(argv);

    // Exactly one target (MEDULLA-DURABLE-KERNEL-R007.1): both absent or both
    // present refuse at parse time, typed, before the destination is touched.
    let target = match medulla_storage_recovery::recovery::archive::parse_replay_target(
        args.to_seq,
        args.to_time.clone(),
    ) {
        Ok(t) => t,
        Err(refusal) => refuse_typed(&refusal),
    };

    let archive_dir = match args.archive.as_deref() {
        Some(spec) => match parse_archive_spec(spec) {
            Some(dir) => Some(dir),
            None => refuse_typed(
                &medulla_storage_recovery::recovery::archive::ArchiveRefusal::UnsupportedArchiveBackend {
                    spec: spec.to_string(),
                },
            ),
        },
        None => None,
    };
    // The archive binding records where the replay target validates against;
    // `restore_bundle` re-reads the same bundle, so this is belt-and-braces
    // that refuses a spec pointing AWAY from `--bundle` before any effect.
    if let (Some(dir), bundle_path) = (&archive_dir, Path::new(&args.bundle)) {
        if Path::new(dir) != bundle_path {
            refuse_typed(
                &medulla_storage_recovery::recovery::archive::ArchiveRefusal::UnsupportedArchiveBackend {
                    spec: args.archive.clone().unwrap_or_default(),
                },
            );
        }
    }

    // The archive of `MEDULLA_ARCHIVE_BACKEND` (MEDULLA-ENGINE-PARITY-R016.2):
    // one variable names it, as for the archiver. With it set and a target
    // given, the target is checked against the archive's bounds BEFORE any
    // destination effect, the bundle restores verbatim with no bundle-only
    // bounds check, and the archived records past it are replayed to the target.
    // With the variable unset the restore is exactly the bundle-only one.
    #[cfg(feature = "object-store")]
    let mut archive_replay: Option<(
        medulla_storage_recovery::object::archive::ObjectArchive,
        medulla_storage_recovery::recovery::archive::ReplayTarget,
    )> = None;
    #[cfg(feature = "object-store")]
    let target = {
        let archive = match medulla_persistence::object_store_backend::archive_from_env() {
            Ok(archive) => archive,
            Err(error) => {
                eprintln!("restore FAILED: invalid archive backend: {error}");
                std::process::exit(1);
            }
        };
        match (archive, target) {
            (Some(archive), Some(target)) => {
                let bounds = match archive_runtime()
                    .block_on(backup_replay::archive_bounds(&archive, ARCHIVE_TENANT))
                {
                    Ok(bounds) => bounds,
                    Err(e) => refuse_text(&e),
                };
                if let Err(refusal) =
                    medulla_storage_recovery::recovery::archive::replay_to(&target, &bounds)
                {
                    refuse_typed(
                        &medulla_storage_recovery::recovery::archive::ArchiveRefusal::RecoveryTargetUnavailable {
                            detail: format!("{refusal:?}"),
                        },
                    );
                }
                archive_replay = Some((archive, target));
                None
            }
            (_, target) => target,
        }
    };

    let command = args.command();
    #[cfg(feature = "object-store")]
    let command = match archive_replay {
        Some(_) => format!("(set MEDULLA_ARCHIVE_BACKEND as before) {command}"),
        None => command,
    };
    // The replay is part of the restore: the server does not start on the directory before it ends
    // (MEDULLA-DURABLE-KERNEL-R862.13).
    let replay = |_: &backup::RestoreReport| -> Result<Option<(u64, u64)>, String> {
        #[cfg(feature = "object-store")]
        if let Some((archive, target)) = &archive_replay {
            println!("restore: the bundle is in place, replaying the archive");
            let report = archive_runtime().block_on(backup_replay::replay_archive(
                Path::new(&args.persist_dir),
                args.shards,
                archive,
                ARCHIVE_TENANT,
                target,
            ))?;
            return Ok(Some((report.segments_replayed, report.records_applied)));
        }
        Ok(None)
    };
    match backup::restore_bundle_then(
        Path::new(&args.bundle),
        Path::new(&args.persist_dir),
        backup::Asked {
            target_shards: args.shards,
            target,
            command: Some(&command),
            dangling: match args.allow_dangling {
                true => backup::DanglingReferences::Count,
                false => backup::DanglingReferences::Refuse,
            },
        },
        replay,
    ) {
        Ok((r, replayed)) => {
            let m = &r.manifest;
            let mig = &r.migration;
            println!(
                "restore OK: label_ref={} K={} -> {} shards | \
                 graphs={} nodes={} edges={} ledger={} semantic={} audit={} global={} \
                 admin_batches={} encrypted_recovery_plans={} xshard_decisions={}",
                m.label_ref,
                m.shard_count,
                r.restored_shards,
                mig.graphs,
                mig.nodes,
                mig.edges,
                mig.ledger,
                mig.semantic,
                mig.audit,
                mig.global,
                r.admin_mutations.batches,
                r.admin_mutations.encrypted_private_payloads,
                m.xshard_decisions,
            );
            println!("restore: {mig}");
            for notice in r.notices() {
                println!("restore NOTICE: {notice}");
            }
            if let Some((segments, records)) = replayed {
                println!("replay OK: segments={segments} records={records}");
            }
        }
        Err(e) => {
            // Fail-closed contract: a typed replay refusal (serialized JSON
            // with a `code` field) is reported as-is on stdout; every other
            // failure is printed as plain text on stderr.
            if e.starts_with("{\"code\":") {
                println!("restore REFUSED: {e}");
                std::process::exit(2);
            }
            eprintln!("restore FAILED: {e}");
            std::process::exit(1);
        }
    }
}
