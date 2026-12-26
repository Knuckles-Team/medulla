macro_rules! persistence_graph_reads {
    ($next:ident { $($methods:tt)* }) => {
    $next! {
    $($methods)*
    fn read_graph_material_blocking(
        &self,
        graph_fname: &str,
    ) -> Result<Option<medulla_core::registry::GraphMaterial>, String> {
        Ok(self
            .read_graph_dump_blocking(graph_fname)?
            .map(|dump| medulla_core::registry::GraphMaterial {
                nodes: dump.nodes,
                edges: dump.edges,
                semantic: dump.semantic,
                schema_sources: Some(dump.schema_sources),
                incarnation_id: Some(dump.incarnation_id),
                source_snapshot_version: Some(dump.source_snapshot_version),
            }))
    }

    fn staging_dir(&self) -> Option<std::path::PathBuf> {
        self.persist_dir().map(|dir| dir.join("staging"))
    }

    async fn read_authoritative_graph_snapshot(
        &self,
        graph_fname: &str,
    ) -> Result<Option<(medulla_graph_core::graph::GraphSnapshot, u64)>, String> {
        let graph = graph_fname.to_string();
        let writer = self.shard_for(graph_fname);
        let tx = writer.tx.clone();
        let shard = writer
            .shard
            .upgrade()
            .ok_or_else(|| "redb writer thread is gone".to_string())?;
        let version_graph = graph_fname.to_string();
        let read = move || {
            let (reply, rx) = std::sync::mpsc::sync_channel(1);
            tx.send(Cmd::ReadGraphDump { graph, reply })
                .map_err(|_| "redb writer thread is gone".to_string())?;
            let dump = await_writer_reply(&rx, "authoritative snapshot")??;
            let version = read_mutation_graph_version_record(&shard, &version_graph)?;
            Ok::<_, String>((dump, version))
        };
        let (dump, version) = if self.catalog.is_some() {
            let routing = self.routing_epoch.clone().read_owned().await;
            tokio::task::spawn_blocking(move || {
                let _routing = routing;
                read()
            })
            .await
            .map_err(|e| format!("authoritative snapshot join error: {e}"))??
        } else {
            tokio::task::spawn_blocking(read)
                .await
                .map_err(|e| format!("authoritative snapshot join error: {e}"))??
        };
        dump.map(|dump| {
            let semantic_store = if dump.semantic.is_empty() {
                medulla_semantic_index::semantic::SemanticStore::default()
            } else {
                medulla_core::registry::load_vectors(&dump.name, &dump.semantic)
            };
            Ok((
                medulla_graph_core::graph::GraphSnapshot {
                    schema_version: medulla_graph_core::graph::GRAPH_SNAPSHOT_SCHEMA_VERSION,
                    schema_sources: dump.schema_sources,
                    nodes: dump
                        .nodes
                        .into_iter()
                        .map(|(id, properties)| (id, Arc::new(properties)))
                        .collect(),
                    edges: dump
                        .edges
                        .into_iter()
                        .map(|(source, target, properties)| (source, target, Arc::new(properties)))
                        .collect(),
                    ledger: Vec::new(),
                    semantic_store,
                },
                version,
            ))
        })
        .transpose()
    }

    /// SYNC bounded-page durable-material fetch (CONCEPT:MEDULLA-KG.sharding.paged-lazy-open, L38 "paged
    /// adjacency") — reuses [`Self::read_graph_dump_page_blocking`], a genuinely
    /// SOURCE-bounded scan (never collects the whole graph's rows into memory first,
    /// unlike the [`Self::read_graph_material_blocking`] override above / the
    /// default trait fallback), closing the honest limitation
    /// `docs/architecture/epistemic-os-hardening.md` names as open ledger item L38:
    /// "first access to a lazily-opened graph still fully rehydrates it".
    fn read_graph_material_page_blocking(
        &self,
        graph_fname: &str,
        cursor: Option<medulla_core::registry::MaterializeCursor>,
        page_size: usize,
    ) -> Result<Option<medulla_core::registry::MaterialPage>, String> {
        // Before its first row the graph gets the list entries it lacks, one piece for each page.
        // A page of a piece has no rows and no version, because writing the piece moves it.
        let pieces = cursor.as_ref().map_or(0, |cursor| cursor.entry_pieces);
        let at_the_start = cursor.is_none() || pieces > 0;
        if at_the_start && self.write_entry_piece_blocking(graph_fname)? {
            return Ok(Some(medulla_core::registry::MaterialPage {
                next_cursor: Some(medulla_core::registry::MaterializeCursor {
                    entry_pieces: pieces + 1,
                    ..Default::default()
                }),
                ..Default::default()
            }));
        }
        let (node_offset, edge_offset, node_after, edge_after) =
            cursor.map_or((0, 0, None, None), |cursor| {
                (
                    cursor.node_offset,
                    cursor.edge_offset,
                    cursor.node_after,
                    cursor.edge_after,
                )
            });
        Ok(self
            .read_graph_dump_page_blocking(
                graph_fname,
                node_offset,
                edge_offset,
                node_after,
                edge_after,
                page_size,
            )?
            .map(|page| {
                let next_cursor = if page.nodes_exhausted && page.edges_exhausted {
                    None
                } else {
                    Some(medulla_core::registry::MaterializeCursor {
                        node_offset: node_offset + page.nodes.len(),
                        edge_offset: if page.nodes_exhausted {
                            edge_offset + page.edges.len()
                        } else {
                            edge_offset
                        },
                        node_after: page.node_after,
                        edge_after: page.edge_after,
                        entry_pieces: 0,
                    })
                };
                medulla_core::registry::MaterialPage {
                    nodes: page.nodes,
                    edges: page.edges,
                    semantic: page.semantic,
                    schema_sources: page.schema_sources,
                    next_cursor,
                    incarnation_id: Some(page.incarnation_id),
                    source_snapshot_version: Some(page.source_snapshot_version),
                }
            }))
    }

    /// COMMIT-BEFORE-ACK (CONCEPT:MEDULLA-KG.backend.authoritative-dispatch). Enqueue the mutation with a completion
    /// oneshot and await its durable commit. Backpressure-NOT-drop: a full queue
    /// BLOCKS for capacity (`SyncSender::send`) instead of shedding the write. The enqueue
    /// + the blocking send both happen on the blocking pool so the Tokio worker is
    /// never parked on disk/lock pressure. Completion is signalled by the writer
    /// AFTER its group-commit `WriteTransaction` commits, so concurrent callers still
    /// coalesce into ONE fsync.
    }
    };
}

pub(crate) use persistence_graph_reads;
