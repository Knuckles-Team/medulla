use super::*;
use medulla_persistence_shardops::writer_reply::await_writer_reply;
#[cfg(feature = "security")]
use medulla_store::redb_store::audit_writer_unavailable;

impl RedbBackend {
    #[cfg(feature = "security")]
    pub async fn audit_read_event(
        &self,
        graph_fname: &str,
        verified_tenant: &str,
        seq: u64,
    ) -> Result<
        medulla_protocol_types_result_contract::result_contract::security::AuditEventProof,
        String,
    > {
        let graph = graph_fname.to_string();
        let tenant = verified_tenant.to_string();
        self.read_snapshot(graph_fname, move |shard, _| {
            medulla_store::redb_store::operation_audit_read(shard, &graph, &tenant, seq)
        })
        .await
    }
    /// One page of the verified tenant's operation-audit records of `graph_fname`.
    #[cfg(feature = "security")]
    pub async fn audit_list(
        &self,
        graph_fname: &str,
        verified_tenant: &str,
        op: Option<String>,
        request_id: Option<String>,
        after_seq: Option<u64>,
        limit: usize,
    ) -> Result<
        medulla_protocol_types_result_contract::result_contract::security::AuditListPage,
        String,
    > {
        let graph = graph_fname.to_string();
        let tenant = verified_tenant.to_string();
        self.read_snapshot(graph_fname, move |shard, _| {
            medulla_store::redb_store::operation_audit_list(
                shard,
                &graph,
                &tenant,
                op.as_deref(),
                request_id.as_deref(),
                after_seq,
                limit,
            )
        })
        .await
    }
    /// Append one operation audit event to the chain of a graph or to a read-audit chain, through
    /// the writer of the shard that holds it.
    ///
    /// The writer's own answer -- a receipt, or a refusal of the event -- is
    /// returned as it is. Every way of NOT getting an answer (the writer thread
    /// is gone, it dropped the reply, it stopped answering) is the one declared
    /// refusal `AUDIT_WRITER_UNAVAILABLE`: the caller is never told the event
    /// was appended, and a retry under the same request identity settles
    /// whether it was.
    #[cfg(feature = "security")]
    pub async fn audit_append(
        &self,
        scope: impl Into<medulla_store::redb_store::AuditScope>,
        event: medulla_store::redb_store::OperationAuditEvent,
    ) -> Result<
        medulla_protocol_types_result_contract::result_contract::security::AuditAppendReceipt,
        String,
    > {
        let scope = scope.into();
        let key = scope.key().to_string();
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        self.enqueue(
            &key,
            Cmd::AuditAppend {
                scope,
                event,
                reply,
            },
            "audit_append",
        )
        .await
        .map_err(audit_writer_unavailable)?;
        tokio::task::spawn_blocking(move || await_writer_reply(&rx, "audit_append"))
            .await
            .map_err(|error| audit_writer_unavailable(format!("join error: {error}")))?
            .map_err(audit_writer_unavailable)?
    }
    /// TEST-ONLY: flip a byte in the stored audit entry `(graph, seq)` to simulate
    /// tampering, so the verify path can prove detection. Routed through the owner
    /// thread (exclusive file lock).
    #[cfg(all(any(test, feature = "test-support"), feature = "security"))]
    pub fn test_tamper_audit_entry(&self, graph_fname: &str, seq: u64) -> Result<(), String> {
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        self.shard_for(graph_fname)
            .tx
            .send(Cmd::TestTamperAudit {
                graph: graph_fname.to_string(),
                seq,
                reply,
            })
            .map_err(|_| "redb writer thread is gone".to_string())?;
        await_writer_reply(&rx, "tamper")?
    }

    /// Verify ONE graph's tamper-evident hash-chained audit log (CONCEPT:MEDULLA-KG.sharding.row-level-security).
    /// Routed through the owner thread (exclusive file lock), which flushes pending
    /// writes first so the walk reflects the latest durable entries.
    #[cfg(feature = "security")]
    pub fn audit_verify_blocking(
        &self,
        graph_fname: &str,
    ) -> Result<
        medulla_protocol_types_result_contract::result_contract::security::AuditReport,
        String,
    > {
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        self.shard_for(graph_fname)
            .tx
            .send(Cmd::AuditVerify {
                graph: graph_fname.to_string(),
                reply,
            })
            .map_err(|_| "redb writer thread is gone".to_string())?;
        await_writer_reply(&rx, "audit_verify")?
    }

    /// Off-writer-thread read: hash each of `node_ids`' CURRENT durable content
    /// into a provenance leaf hash (CONCEPT:MEDULLA-KG.sharding.row-level-security, provenance anchoring). Lock-free
    /// MVCC snapshot read (mirrors `read_node_blocking`) — never touches the
    /// writer channel, so hashing a large window costs the writer thread nothing.
    #[cfg(feature = "security")]
    pub fn provenance_leaf_hashes_blocking(
        &self,
        graph_fname: &str,
        node_ids: &[String],
    ) -> Result<Vec<(String, medulla_kernel::audit::Hash)>, String> {
        let writer = self.shard_for(graph_fname);
        let shard = writer
            .shard
            .upgrade()
            .ok_or_else(|| "redb writer thread is gone".to_string())?;
        let crypto = medulla_store::redb_store::DurableCrypto::new(writer.cipher.as_ref());
        medulla_store::redb_store::provenance_leaf_hashes(&shard, graph_fname, node_ids, crypto)
    }

    /// Durably anchor an already-hashed provenance window (CONCEPT:MEDULLA-KG.sharding.row-level-security,
    /// provenance anchoring). Routed through the owner thread (exclusive file
    /// lock) since it may write; `Ok(None)` means the root was unchanged and
    /// nothing was written — the common case for an idle graph.
    #[cfg(feature = "security")]
    pub fn provenance_anchor_commit_blocking(
        &self,
        graph_fname: &str,
        root: medulla_kernel::audit::Hash,
        members: Vec<(String, medulla_kernel::audit::Hash)>,
    ) -> Result<Option<u64>, String> {
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        self.shard_for(graph_fname)
            .tx
            .send(Cmd::ProvenanceAnchorCommit {
                graph: graph_fname.to_string(),
                root,
                members,
                reply,
            })
            .map_err(|_| "redb writer thread is gone".to_string())?;
        await_writer_reply(&rx, "provenance_anchor_commit")?
    }

    /// Produce + verify a Merkle inclusion proof for one node against a prior
    /// provenance anchor (CONCEPT:MEDULLA-KG.sharding.row-level-security, provenance anchoring). Routed through
    /// the owner thread (exclusive file lock), which flushes pending writes first.
    #[cfg(feature = "security")]
    pub fn audit_prove_inclusion_blocking(
        &self,
        graph_fname: &str,
        node_id: &str,
        anchor_seq: Option<u64>,
    ) -> Result<
        medulla_protocol_types_result_contract::result_contract::security::MerkleInclusionReport,
        String,
    > {
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        self.shard_for(graph_fname)
            .tx
            .send(Cmd::AuditProveInclusion {
                graph: graph_fname.to_string(),
                node_id: node_id.to_string(),
                anchor_seq,
                reply,
            })
            .map_err(|_| "redb writer thread is gone".to_string())?;
        await_writer_reply(&rx, "audit_prove_inclusion")?
    }

    /// Read ONE graph's durable rows as a read-only materialization view
    /// (CONCEPT:MEDULLA-KG.storage.100m-tenant — tenant rehydration). Routed through the
    /// owner thread, which flushes pending writes first. This is not a transfer
    /// image; cross-store moves use [`Self::reshard_graph`]. `None` means the graph
    /// has no durable identity.
    pub fn read_graph_dump_blocking(&self, graph_fname: &str) -> Result<Option<GraphDump>, String> {
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        self.shard_for(graph_fname)
            .tx
            .send(Cmd::ReadGraphDump {
                graph: graph_fname.to_string(),
                reply,
            })
            .map_err(|_| "redb writer thread is gone".to_string())?;
        await_writer_reply(&rx, "read_graph_dump")?
    }

    /// Export ONE bounded page of one graph's durable rows for an offline copy
    /// (MEDULLA-OBJECT-STORAGE-BACKEND-R003.2). Resume with the `node_after` and
    /// `edge_after` positions the previous page returned; `None` means the graph has
    /// no durable rows. Unlike [`Self::export_graph_raw_for_snapshot`], which returns the
    /// whole graph at once, one call holds at most `page_size` rows of each family.
    pub fn export_graph_raw_page(
        &self,
        graph_fname: &str,
        node_after: Option<String>,
        edge_after: Option<(String, String, u32)>,
        page_size: usize,
    ) -> Result<Option<medulla_store_apply::redb_store::dump::GraphDumpPage>, String> {
        self.read_graph_dump_page_blocking(graph_fname, 0, 0, node_after, edge_after, page_size)
    }

    /// The row pages of one graph's graph-scoped owner tables other than `nodes` and
    /// `edges` (MEDULLA-OBJECT-STORAGE-BACKEND-R003.2): the pages a graph copy writes
    /// after the node and edge pages so the copy is complete.
    pub fn export_graph_table_rows(
        &self,
        graph_fname: &str,
    ) -> Result<Vec<medulla_storage_recovery::tables::TableRows>, String> {
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        self.shard_for(graph_fname)
            .tx
            .send(Cmd::ReadGraphTableRows {
                graph: graph_fname.to_string(),
                reply,
            })
            .map_err(|_| "redb writer thread is gone".to_string())?;
        await_writer_reply(&rx, "read_graph_table_rows")?
    }

    /// Write the next piece of the list entries that a graph lacks. Answers whether it lacked one.
    pub(crate) fn write_entry_piece_blocking(&self, graph_fname: &str) -> Result<bool, String> {
        let writer = self.shard_for(graph_fname);
        let shard = writer
            .shard
            .upgrade()
            .ok_or_else(|| "redb writer thread is gone".to_string())?;
        let crypto = medulla_store::redb_store::DurableCrypto::new(writer.cipher.as_ref());
        let next =
            medulla_store_apply::redb_store::list_entries::survey(&shard, graph_fname, crypto)?;
        // The writer thread owns the store file, so nothing else may keep it open.
        drop(shard);
        let Some(piece) = next else {
            return Ok(false);
        };
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        writer
            .tx
            .send(Cmd::WriteEntryPiece {
                graph: graph_fname.to_string(),
                piece: Box::new(piece),
                reply,
            })
            .map_err(|_| "redb writer thread is gone".to_string())?;
        await_writer_reply(&rx, "write_entry_piece")??;
        Ok(true)
    }

    /// Read ONE bounded page of one graph's durable rows (CONCEPT:MEDULLA-KG.sharding.paged-lazy-open, L38 "paged
    /// adjacency") — the memory-bounded sibling of [`Self::read_graph_dump_blocking`]
    /// backing [`PersistenceBackend::read_graph_material_page_blocking`] below.
    ///
    /// The first page comes from the writer, which commits what waits. Each later one is read
    /// beside the writer, so the writes of others go on while a large graph is loaded. Every page
    /// names the version it was read at.
    pub(crate) fn read_graph_dump_page_blocking(
        &self,
        graph_fname: &str,
        node_offset: usize,
        edge_offset: usize,
        node_after: Option<String>,
        edge_after: Option<(String, String, u32)>,
        page_size: usize,
    ) -> Result<Option<medulla_store_apply::redb_store::dump::GraphDumpPage>, String> {
        use medulla_store_apply::redb_store::dump::{read_graph_dump_page, PageCursorRef};

        let writer = self.shard_for(graph_fname);
        if node_after.is_some() || edge_after.is_some() {
            let shard = writer
                .shard
                .upgrade()
                .ok_or_else(|| "redb writer thread is gone".to_string())?;
            let crypto = medulla_store::redb_store::DurableCrypto::new(writer.cipher.as_ref());
            let edge_after = edge_after.as_ref();
            let cursor = PageCursorRef {
                node_offset,
                edge_offset,
                node_after: node_after.as_deref(),
                edge_after: edge_after.map(|(from, to, n)| (from.as_str(), to.as_str(), *n)),
                page_size,
            };
            return read_graph_dump_page(&shard, graph_fname, crypto, cursor);
        }
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        writer
            .tx
            .send(Cmd::ReadGraphDumpPage {
                graph: graph_fname.to_string(),
                query: Box::new(PageQuery {
                    node_offset,
                    edge_offset,
                    node_after,
                    edge_after,
                    page_size,
                }),
                reply,
            })
            .map_err(|_| "redb writer thread is gone".to_string())?;
        await_writer_reply(&rx, "read_graph_dump_page")?
    }
}
