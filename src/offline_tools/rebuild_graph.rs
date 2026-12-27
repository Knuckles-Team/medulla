//! `medulla-server rebuild-graph`: build the orders, counts and labels of one graph anew from its
//! stored rows. Run it with the engine stopped, when a read refuses with `STORED_ROW_UNREADABLE`.
//!
//! ```text
//! medulla-server rebuild-graph --persist-dir /var/lib/medulla --graph main
//! ```
//!
//! It is one commit: the graph is whole afterwards, or as it was. A row that can not be read
//! itself is not mended, and the repair says so.

use std::path::Path;

use clap::Parser;

use medulla_persistence::redb_backend::RedbBackend;
use medulla_persistence_shardops::shard_migrate::discover_source_shards;

#[derive(Parser, Debug)]
#[command(name = "medulla-server rebuild-graph")]
#[command(about = "Build the orders, counts and labels of one graph anew from its stored rows")]
struct Args {
    /// The directory with the graph shards.
    #[arg(long, env = "GRAPH_SERVICE_PERSIST_DIR")]
    persist_dir: String,

    /// The stored name of the graph.
    #[arg(long)]
    graph: String,
}

pub(crate) fn run(argv: Vec<std::ffi::OsString>) {
    let args = Args::parse_from(argv);
    match rebuild(&args) {
        Ok(()) => println!("rebuild OK: {}", args.graph),
        Err(error) => {
            eprintln!("rebuild FAILED: {error}");
            std::process::exit(1);
        }
    }
}

fn rebuild(args: &Args) -> Result<(), String> {
    let shards = discover_source_shards(Path::new(&args.persist_dir))?.len();
    let runtime = tokio::runtime::Runtime::new().map_err(|error| error.to_string())?;
    let backend = RedbBackend::open_with_shards(args.persist_dir.clone(), 64, shards)?;
    let built = runtime.block_on(backend.rebuild_graph(&args.graph));
    let closed = backend.close();
    built.and(closed)
}
