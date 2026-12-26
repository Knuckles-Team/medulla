//! Offline operator commands of the `medulla-server` binary.
//!
//! They run instead of the service: the process parses the command, does the
//! work against a stopped engine's data directory, prints a report whose last
//! line is one JSON object, and exits with the report's status.

use std::path::PathBuf;

use medulla_persistence_ops::{
    store_upgrade,
    store_upgrade::{ApplyOptions, CatalogRebuildOptions, RebindOptions},
};

#[derive(clap::Subcommand, Debug)]
pub(super) enum OperatorCommand {
    /// Inspect or apply the registered offline store-format upgrades of a
    /// stopped engine's data directory.
    StoreUpgrade {
        #[command(subcommand)]
        verb: StoreUpgradeVerb,
    },
    /// Change the identity mode of a stopped engine's data directory
    /// (MEDULLA-IDENTITY-R003.7).
    #[cfg(feature = "security")]
    IdentityMode {
        #[command(subcommand)]
        verb: IdentityModeVerb,
    },
}

/// The one identity mode an anonymous store converts to.
#[cfg(feature = "security")]
#[derive(clap::ValueEnum, Clone, Copy, Debug)]
pub(super) enum TargetMode {
    /// Local accounts in the engine's identity store.
    Local,
}

#[cfg(feature = "security")]
#[derive(clap::Subcommand, Debug)]
pub(super) enum IdentityModeVerb {
    /// Convert an anonymous (`none`) store to local accounts, keeping all data. The
    /// engine must be stopped. The administrator's password is read as one line from
    /// stdin, never from an argument or the environment. Exit status: 0 done, 1 refused.
    Set {
        /// The engine's persistence directory.
        #[arg(env = "GRAPH_SERVICE_PERSIST_DIR", value_name = "DATA_DIR")]
        data_dir: PathBuf,
        /// The mode to convert to.
        #[arg(long, value_enum)]
        to: TargetMode,
        /// The bootstrap administrator's username.
        #[arg(long)]
        admin_username: String,
        /// Convert the store. Without it the command changes nothing, says which rows stay
        /// private to the local person and what has to be done next, and refuses.
        #[arg(long)]
        confirm: bool,
    },
}

#[derive(clap::Subcommand, Debug)]
pub(super) enum StoreUpgradeVerb {
    /// Check every store as the upgrade does before its first write, and list
    /// all problems. Changes no store. The engine must be stopped; a copied data
    /// directory needs `rebind` first. The last line but one is
    /// the result. Exit status: 0 ready, 3 ready but the release that wrote the
    /// directory can not open it again, 1 refused.
    Inspect {
        /// The engine's persistence directory.
        #[arg(env = "GRAPH_SERVICE_PERSIST_DIR", value_name = "DATA_DIR")]
        data_dir: PathBuf,
        /// Private local directory for the scratch copy; see `apply`.
        #[arg(long, value_name = "DIRECTORY")]
        staging_dir: Option<PathBuf>,
        /// Disk budget of one store's scratch copy; see `apply`.
        #[arg(long, value_name = "BYTES")]
        max_store_bytes: Option<u64>,
    },
    /// Run every applicable registered upgrade in place. The engine must be
    /// stopped. Every store is checked first; while one has a problem, no store
    /// is changed. Exit status: 0 done or nothing to do, 20 a store remains that
    /// this build neither opens nor upgrades, 30 a store could not be read and
    /// no upgrade admitted it, 1 refused or an upgrade failed.
    Apply {
        /// The engine's persistence directory.
        #[arg(env = "GRAPH_SERVICE_PERSIST_DIR", value_name = "DATA_DIR")]
        data_dir: PathBuf,
        /// Required: confirm that store files may be upgraded in place.
        #[arg(long)]
        confirm: bool,
        /// Private local directory for the scratch copy an inspection reads:
        /// mode 0700, inside a mode 0700 directory, not under /tmp. Defaults
        /// to one this command creates inside the data directory.
        #[arg(long, value_name = "DIRECTORY")]
        staging_dir: Option<PathBuf>,
        /// Disk budget of one store's scratch copy. Defaults to the store's
        /// size plus a quarter and 64 MiB.
        #[arg(long, value_name = "BYTES")]
        max_store_bytes: Option<u64>,
    },
    /// Copy one graph of a stopped engine's data directory to an object-store root with a
    /// verified whole-graph digest (MEDULLA-OBJECT-STORAGE-BACKEND-R003.2). Refuses
    /// `GRAPH_COPY_DIGEST_MISMATCH` (the destination is left empty) and
    /// `GRAPH_COPY_DESTINATION_NOT_EMPTY` (nothing is written). A build without the
    /// `graph-copy` feature refuses with `FEATURE_NOT_IN_BUILD`. Exit status: 0 done,
    /// 1 refused.
    ///
    /// The copy is not a full backup. It holds the rows of one graph, and not its record of
    /// finished requests, its read-audit chain, the observer log, the cross-shard decisions or
    /// the other stores.
    GraphCopy {
        /// The engine's persistence directory.
        #[arg(env = "GRAPH_SERVICE_PERSIST_DIR", value_name = "DATA_DIR")]
        data_dir: PathBuf,
        /// The graph to copy.
        graph: String,
        /// The tenant the graph's object keys carry.
        #[arg(long, default_value = "default")]
        tenant: String,
        /// The object root: a local directory, or `s3://bucket[/prefix]`.
        #[arg(long, value_name = "OBJECT_ROOT")]
        to: String,
        /// Required: confirm that the object root may be written.
        #[arg(long)]
        confirm: bool,
    },
    /// Print one line per owner-store layout, in registry order:
    /// `<snake_case layout name> <pinned layout digest>`
    /// (MEDULLA-OBJECT-STORAGE-BACKEND-R002.3). Read-only; opens no store.
    /// Exit status: 0.
    Layouts,
    /// Re-bind a data directory that was copied from another one. Each store
    /// binds to the device and inode of its file, so a copy refuses the ordinary
    /// open. The engine must be stopped. A store that already carries the root of
    /// its own path is skipped. Exit status: 0 done or nothing to do, 1 refused.
    Rebind {
        /// The copied data directory.
        #[arg(env = "GRAPH_SERVICE_PERSIST_DIR", value_name = "DATA_DIR")]
        data_dir: PathBuf,
        /// The data directory the copy was made from. Its stores are read only. Leave it out when
        /// the original is on another host or lost: every store of the copy must then have been
        /// closed cleanly, and all its pages and rows are checked first.
        #[arg(long, value_name = "SOURCE_DATA_DIR")]
        copied_from: Option<PathBuf>,
        /// The engine moves here: no engine starts on the source any more, and the engine here
        /// works at once. Without it the source can still run, so the engine here fires no
        /// schedule, delivers no event and hands out no work until an administrator releases it.
        #[arg(long, requires = "copied_from")]
        retire_source: bool,
        /// The data directory lies on a snapshot of a volume. Its files can keep their identity, so
        /// nothing else says that it is a copy. The engine here is held until an administrator
        /// releases it.
        #[arg(long, conflicts_with = "retire_source")]
        snapshot: bool,
        /// Required: confirm that the copied store roots may be rewritten.
        #[arg(long)]
        confirm: bool,
    },
    /// Write a missing or unusable `catalog.redb` again from the graph shard files
    /// (MEDULLA-DURABLE-KERNEL-R007.2). The engine must be stopped. Without `--confirm`
    /// it changes nothing and shows the placements it would write. The shard files are
    /// only read, and the old catalog file is moved aside. Exit status: 0 done, planned
    /// or nothing to do, 1 refused.
    CatalogRebuild {
        /// The engine's persistence directory.
        #[arg(env = "GRAPH_SERVICE_PERSIST_DIR", value_name = "DATA_DIR")]
        data_dir: PathBuf,
        /// The shard whose copy is used, for a graph that lies on more than one shard.
        #[arg(long, value_name = "GRAPH=SHARD", value_parser = graph_on)]
        graph_on: Vec<(String, u32)>,
        /// Write the catalog.
        #[arg(long)]
        confirm: bool,
    },
}

/// Parse `GRAPH=SHARD`; a graph name may itself hold an equals sign.
fn graph_on(value: &str) -> Result<(String, u32), String> {
    let (graph, shard) = value
        .rsplit_once('=')
        .ok_or_else(|| "expected GRAPH=SHARD".to_string())?;
    let shard = shard
        .parse()
        .map_err(|_| format!("{shard} is not a shard number"))?;
    Ok((graph.to_string(), shard))
}

/// Run an offline operator command instead of the service, when the command
/// line asked for one. Returns only when it did not.
pub(super) fn exit_if_requested(command: Option<OperatorCommand>) {
    if let Some(command) = command {
        std::process::exit(command.run());
    }
}

impl OperatorCommand {
    /// Run the command, print its report, and return the exit status.
    pub(super) fn run(self) -> i32 {
        medulla_semantic_index::unreadable::as_engine("operator command", || self.run_named())
    }

    fn run_named(self) -> i32 {
        let verb = match self {
            Self::StoreUpgrade { verb } => verb,
            #[cfg(feature = "security")]
            Self::IdentityMode { verb } => return run_identity_mode(verb),
        };
        if matches!(verb, StoreUpgradeVerb::Layouts) {
            for line in store_upgrade::layouts_listing() {
                println!("{line}");
            }
            return store_upgrade::EXIT_NOTHING_TO_DO;
        }
        let report = match verb {
            StoreUpgradeVerb::Inspect {
                data_dir,
                staging_dir,
                max_store_bytes,
            } => store_upgrade::inspect(
                &data_dir,
                &ApplyOptions {
                    staging_dir,
                    max_store_bytes,
                    progress: Some(|line| eprintln!("{line}")),
                    refused_settings: refused_settings(
                        std::env::var("MEDULLA_RAFT_NODE_ID").ok().as_deref(),
                    ),
                    ..ApplyOptions::default()
                },
            ),
            StoreUpgradeVerb::Apply {
                data_dir,
                confirm,
                staging_dir,
                max_store_bytes,
            } => store_upgrade::apply(
                &data_dir,
                &ApplyOptions {
                    confirm,
                    staging_dir,
                    max_store_bytes,
                    progress: Some(|line| eprintln!("{line}")),
                    ..ApplyOptions::default()
                },
            ),
            #[cfg(feature = "graph-copy")]
            StoreUpgradeVerb::GraphCopy {
                data_dir,
                graph,
                tenant,
                to,
                confirm,
            } => store_upgrade::graph_copy::graph_copy(
                &data_dir,
                &store_upgrade::graph_copy::GraphCopyOptions {
                    graph,
                    tenant,
                    to,
                    confirm,
                },
            ),
            #[cfg(not(feature = "graph-copy"))]
            StoreUpgradeVerb::GraphCopy { data_dir, .. } => store_upgrade::Report::not_in_build(
                "graph-copy",
                &data_dir,
                format!(
                    "{}: this build has no `graph-copy` feature; nothing was read or written; run \
                     a build with the feature",
                    crate::ignored_settings::FEATURE_NOT_IN_BUILD
                ),
            ),
            StoreUpgradeVerb::Layouts => return store_upgrade::EXIT_NOTHING_TO_DO,
            StoreUpgradeVerb::Rebind {
                data_dir,
                copied_from,
                retire_source,
                snapshot,
                confirm,
            } => store_upgrade::rebind(
                &data_dir,
                &RebindOptions {
                    copied_from,
                    retire_source,
                    snapshot,
                    confirm,
                },
            ),
            StoreUpgradeVerb::CatalogRebuild {
                data_dir,
                graph_on,
                confirm,
            } => store_upgrade::catalog_rebuild(
                &data_dir,
                &CatalogRebuildOptions { graph_on, confirm },
            ),
        };
        finish(&report)
    }
}

/// Print the report of a store command; the result is the exit status of the process.
fn finish(report: &store_upgrade::Report) -> i32 {
    print!("{}", report.render());
    if let Some(error) = &report.error {
        eprintln!("error: store-upgrade {} refused: {error}", report.verb);
    }
    report.exit_code
}

/// The settings of this environment with which the server refuses to start
/// (MEDULLA-DURABLE-KERNEL-R070): this version runs as one server.
fn refused_settings(raft_node_id: Option<&str>) -> Vec<String> {
    raft_node_id
        .filter(|value| !value.trim().is_empty())
        .map(|_| {
            "MEDULLA_RAFT_NODE_ID is set: this version runs as one server and cannot join a \
             replicated deployment; remove the MEDULLA_RAFT_* settings"
                .to_string()
        })
        .into_iter()
        .collect()
}

/// Run `identity-mode set`: read the password from stdin, convert, print the report.
#[cfg(feature = "security")]
fn run_identity_mode(verb: IdentityModeVerb) -> i32 {
    let IdentityModeVerb::Set {
        data_dir,
        to: TargetMode::Local,
        admin_username,
        confirm,
    } = verb;
    let mut line = String::new();
    // Without the confirmation the command only says what it would do and needs no password.
    let read = if confirm {
        std::io::stdin().read_line(&mut line)
    } else {
        Ok(0)
    };
    if let Err(error) = read {
        eprintln!("error: identity-mode set could not read the password from stdin: {error}");
        return 1;
    }
    let password = line.trim_end_matches(['\n', '\r']).to_string();
    let report = medulla_server::identity_mode_offline::set_local(
        &data_dir,
        &admin_username,
        medulla_identity_core_types::identity::Secret::new(password),
        confirm,
    );
    print!("{}", report.render());
    if let Some(error) = &report.error {
        eprintln!("error: identity-mode {} refused: {error}", report.verb);
    }
    report.exit_code
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    /// The real command line of the server binary.
    type Cli = super::super::Args;

    #[test]
    fn the_documented_command_lines_parse() {
        let inspect = Cli::try_parse_from(["server", "store-upgrade", "inspect", "/data"]).unwrap();
        assert!(matches!(
            inspect.command,
            Some(OperatorCommand::StoreUpgrade {
                verb: StoreUpgradeVerb::Inspect { .. }
            })
        ));
        let apply = Cli::try_parse_from(["server", "store-upgrade", "apply", "/data", "--confirm"])
            .unwrap();
        assert!(matches!(
            apply.command,
            Some(OperatorCommand::StoreUpgrade {
                verb: StoreUpgradeVerb::Apply { confirm: true, .. }
            })
        ));
        let rebind = Cli::try_parse_from([
            "server",
            "store-upgrade",
            "rebind",
            "/copy",
            "--copied-from",
            "/data",
            "--confirm",
        ])
        .unwrap();
        assert!(matches!(
            rebind.command,
            Some(OperatorCommand::StoreUpgrade {
                verb: StoreUpgradeVerb::Rebind { confirm: true, .. }
            })
        ));
        let rebuild = Cli::try_parse_from([
            "server",
            "store-upgrade",
            "catalog-rebuild",
            "/data",
            "--graph-on",
            "a=b=2",
        ])
        .unwrap();
        assert!(matches!(
            rebuild.command,
            Some(OperatorCommand::StoreUpgrade {
                verb: StoreUpgradeVerb::CatalogRebuild { confirm: false, graph_on, .. }
            }) if graph_on == [("a=b".to_string(), 2)]
        ));
        #[cfg(feature = "security")]
        {
            let set = Cli::try_parse_from([
                "server",
                "identity-mode",
                "set",
                "/data",
                "--to",
                "local",
                "--admin-username",
                "admin",
                "--confirm",
            ])
            .unwrap();
            assert!(matches!(
                set.command,
                Some(OperatorCommand::IdentityMode {
                    verb: IdentityModeVerb::Set { confirm: true, .. }
                })
            ));
        }
        assert!(Cli::try_parse_from(["server"]).unwrap().command.is_none());
    }

    #[test]
    fn apply_without_confirmation_is_refused_before_anything_is_opened() {
        let command = OperatorCommand::StoreUpgrade {
            verb: StoreUpgradeVerb::Apply {
                data_dir: PathBuf::from("/nonexistent-store-upgrade-directory"),
                confirm: false,
                staging_dir: None,
                max_store_bytes: None,
            },
        };
        assert_eq!(command.run(), store_upgrade::EXIT_FAILED);
    }

    /// A directory with an Agent Library that waits for its upgrade. An inspection refuses to
    /// stage below the system temporary directory.
    fn waiting_store() -> tempfile::TempDir {
        let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        std::fs::create_dir_all(&parent).unwrap();
        let dir = tempfile::tempdir_in(parent).unwrap();
        medulla_storage::create_predecessor_owner_file(
            &dir.path().join("agent_library.redb"),
            medulla_storage::PhysicalStoreIdentity::new(
                medulla_persistence_shardops::durable_stores::AGENT_LIBRARY_PHYSICAL_STORE,
            )
            .unwrap(),
            &medulla_storage::AGENT_LIBRARY_BEFORE_MCP_CATALOG,
        )
        .unwrap();
        dir
    }

    // spec: MEDULLA-DURABLE-KERNEL-R070
    #[test]
    fn apply_exits_zero_only_when_every_store_is_upgraded() {
        let apply = |dir: &std::path::Path| {
            let dir = dir.to_str().unwrap();
            Cli::try_parse_from(["server", "store-upgrade", "apply", dir, "--confirm"])
                .unwrap()
                .command
                .unwrap()
                .run()
        };
        let dir = waiting_store();
        let library = dir.path().join("agent_library.redb");
        let waiting = std::fs::read(&library).unwrap();

        let full_disk = ApplyOptions {
            confirm: true,
            available_bytes: Some(|_| Ok(0)),
            ..ApplyOptions::default()
        };
        let report = store_upgrade::apply(dir.path(), &full_disk);
        assert!(report.render().contains("bytes of free space"));
        assert_eq!(finish(&report), store_upgrade::EXIT_FAILED);

        let damaged = dir.path().join("kv.redb");
        std::fs::write(&damaged, b"these bytes are no store").unwrap();
        assert_eq!(apply(dir.path()), store_upgrade::EXIT_UNDETERMINED);
        std::fs::remove_file(damaged).unwrap();

        let blob = dir
            .path()
            .join(medulla_storage::BLOB_BEFORE_HOLDERS.file_name);
        medulla_storage::create_predecessor_owner_file(
            &blob,
            medulla_storage::PhysicalStoreIdentity::new("test:blob").unwrap(),
            &medulla_storage::BLOB_BEFORE_HOLDERS,
        )
        .unwrap();
        assert_eq!(apply(dir.path()), store_upgrade::EXIT_BLOCKED);
        std::fs::remove_file(blob).unwrap();
        assert_eq!(std::fs::read(&library).unwrap(), waiting);

        assert_eq!(apply(dir.path()), store_upgrade::EXIT_NOTHING_TO_DO);
        assert_ne!(std::fs::read(&library).unwrap(), waiting);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R070
    #[test]
    fn a_replicated_deployment_is_a_problem_of_the_check() {
        assert!(refused_settings(None).is_empty());
        assert!(refused_settings(Some(" ")).is_empty());
        let data_dir = tempfile::tempdir().unwrap();
        let options = ApplyOptions {
            refused_settings: refused_settings(Some("1")),
            ..ApplyOptions::default()
        };
        let report = store_upgrade::inspect(data_dir.path(), &options);
        assert_eq!(report.exit_code, store_upgrade::EXIT_FAILED);
        assert!(report.render().contains("MEDULLA_RAFT_NODE_ID is set"));
    }

    // spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002.3
    #[test]
    fn layouts_verb_prints_every_pinned_digest() {
        let parsed = Cli::try_parse_from(["server", "store-upgrade", "layouts"]).unwrap();
        assert!(matches!(
            parsed.command,
            Some(OperatorCommand::StoreUpgrade {
                verb: StoreUpgradeVerb::Layouts
            })
        ));
        let lines = store_upgrade::layouts_listing();
        assert_eq!(lines.len(), medulla_storage::ALL_LAYOUTS.len());
        for (line, layout) in lines.iter().zip(medulla_storage::ALL_LAYOUTS) {
            let (name, digest) = line.split_once(' ').unwrap();
            assert_eq!(name, layout.canonical_name());
            assert_eq!(digest, medulla_storage::pinned_layout_digest(layout));
        }
        let command = OperatorCommand::StoreUpgrade {
            verb: StoreUpgradeVerb::Layouts,
        };
        assert_eq!(command.run(), store_upgrade::EXIT_NOTHING_TO_DO);
    }
}
