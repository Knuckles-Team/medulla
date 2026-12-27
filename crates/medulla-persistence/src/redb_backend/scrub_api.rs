//! The backend's side of the bounded background node-payload scrub (EH-384,
//! CONCEPT:MEDULLA-KG.storage.node-payload-scrub).
//!
//! One step runs one bounded pass per shard: the pass reads its cursor and
//! walks node payloads off the writer thread (an MVCC read, no write lock),
//! then the writer thread durably records the advanced cursor in a
//! control-only maintenance write. Findings are logged by name and counted by
//! cause on the storage-scrub metrics.

use super::*;
use medulla_persistence_shardops::writer_reply::await_writer_reply;
use medulla_store_apply::redb_store::scrub::load_scrub_cursor;
use medulla_store_apply::redb_store::scrub::scrub_pass;
use medulla_store_apply::redb_store::scrub::ScrubBudget;
use medulla_store_apply::redb_store::scrub::ScrubCursor;
use medulla_store_apply::redb_store::scrub::ScrubPass;
use medulla_types_contract::readiness_report::{note_scrubbed, ScrubbedPart};
use tokio::sync::oneshot;

impl RedbBackend {
    /// One bounded scrub pass on every shard, in shard order.
    pub async fn scrub_step(&self, budget: ScrubBudget) -> Result<Vec<ScrubPass>, String> {
        let mut passes = Vec::with_capacity(self.shards.len());
        for writer in &self.shards {
            passes.push(scrub_shard(writer, budget).await?);
        }
        Ok(passes)
    }
}

async fn scrub_shard(writer: &ShardWriter, budget: ScrubBudget) -> Result<ScrubPass, String> {
    let (start, pass) = writer
        .read_off_writer(None, move |shard, crypto| {
            let start = load_scrub_cursor(shard)?;
            let pass = scrub_pass(shard, crypto, &start, budget)?;
            Ok((start, pass))
        })
        .await?;
    let (done, persisted) = oneshot::channel();
    let cursor = pass.next.clone();
    writer
        .send_off_reactor(None, Cmd::ScrubCursorPut { cursor, done }, "storage scrub")
        .await?;
    persisted
        .await
        .map_err(|_| "redb writer dropped the storage scrub cursor completion".to_string())??;
    report(writer, &start, &pass);
    for graph in &pass.to_fold {
        fold(writer, graph).await?;
    }
    Ok(pass)
}

/// Fold one graph that the pass walked to its end. A graph that was removed meanwhile or that holds
/// a block that can not be opened is named in the log and stays as it is.
async fn fold(writer: &ShardWriter, graph: &str) -> Result<(), String> {
    let (done, folded) = std::sync::mpsc::sync_channel(1);
    let graph = graph.to_string();
    let command = Cmd::FoldRows {
        graph: graph.clone(),
        done,
    };
    writer
        .send_off_reactor(None, command, "storage scrub")
        .await?;
    let folded = tokio::task::spawn_blocking(move || await_writer_reply(&folded, "fold_rows"))
        .await
        .map_err(|error| error.to_string())??;
    if let Err(error) = folded {
        tracing::error!(
            shard = %writer.db_path,
            graph = %graph,
            "storage scrub: replaced values stay: {error}"
        );
    }
    Ok(())
}

/// Name every finding in the log and count the pass on the scrub metrics.
fn report(writer: &ShardWriter, start: &ScrubCursor, pass: &ScrubPass) {
    for finding in &pass.findings {
        tracing::error!(
            shard = %writer.db_path,
            graph = %finding.graph,
            node = %finding.key,
            cause = finding.cause.code(),
            "storage scrub: {finding}"
        );
    }
    let causes: Vec<&str> = pass.findings.iter().map(|f| f.cause.code()).collect();
    medulla_kernel::metrics::process().storage_scrub_pass(
        pass.scanned,
        &causes,
        pass.next.graph.is_none(),
    );
    let known = note_scrubbed(
        ScrubbedPart {
            file: &writer.db_path,
            from: (start.graph.as_deref(), start.after.as_deref()),
            to: (pass.next.graph.as_deref(), pass.next.after.as_deref()),
        },
        pass.findings
            .iter()
            .map(|finding| (finding.graph.as_str(), finding.key.as_str())),
        medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
    );
    medulla_kernel::metrics::process().set_unreadable_records(known);
}
