//! Object-store commit path, commit before ack
//! (MEDULLA-OBJECT-STORAGE-BACKEND-R003).
//!
//! Steps 2–4 of the served commit chain read as one fence: upload the
//! `BatchSegment` of the commit as an immutable, content-addressed segment;
//! put `manifests/<v+1>.json` create-only; then update `HEAD` with a
//! conditional put on its current version tag. Step 4 is the fence — the ack
//! is the store's confirmation of that conditional put, so a crash between
//! the segment upload and the `HEAD` update reopens at the prior version,
//! and a losing conditional put is `OBJECT_PUBLISH_STALE`: the local commit is
//! discarded. The next commit compares the graph version of the root with that
//! of the store. A root that did not move takes it; a root that another engine
//! moved refuses it, and every later one, until the store reads the root again.
//!
//! Reuses the `VersionManifest` / `ObjectHead` / `SegmentHeader` shapes of
//! the read path (`super::fetch`); the journal is cumulative: each manifest
//! names its snapshot segment and every batch segment after it in commit
//! order. Writes: one immutable segment, one immutable manifest, one
//! conditional `HEAD`.

use object_store::path::Path as ObjPath;
use object_store::{ObjectStore, ObjectStoreExt, PutMode, PutOptions};

use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_types_contract::object_root_machine::{
    ObjectRootEvent, ObjectRootState, OBJECT_ROOT_MACHINE,
};

use super::fetch::{ObjectHead, SegmentHeader, VersionManifest};
use crate::commit_name::CommitName;

/// What a root starts from.
#[derive(Debug, Clone, Default)]
pub struct RootBase {
    /// The row pages of a graph that already holds data, empty for one without.
    pub rows: Vec<u8>,
    /// The commit that left the graph at the version the rows stand for; `None` at version zero.
    pub commit: Option<CommitName>,
}

/// The graph a publish names, as the store that commits records it: its identity,
/// its authoritative version before the commit and the row pages of that one graph
/// (the origin object module's `rows`), which are read only when a root starts.
#[derive(Clone)]
pub struct GraphBootstrap<'a> {
    pub graph_name: String,
    pub graph_type: GraphType,
    /// The tenant the graph's catalog row records as its owner.
    pub owner: Option<String>,
    /// The incarnation the graph's catalog row records.
    pub incarnation_id: Option<String>,
    /// What the commit does to the root: it publishes a version, or deletes the graph.
    pub event: ObjectRootEvent,
    pub graph_version: u64,
    /// The graph version the root has, when this store wrote bookkeeping past it
    /// that was not published. The commit then begins the root anew.
    pub left_behind_at: Option<u64>,
    /// The id of the key that seals the stored values of the graph's table
    /// pages; `None` when at-rest encryption is off.
    pub seal_key_id: Option<String>,
    /// The commit itself, by which the root is known afterwards.
    pub commit: CommitName,
    /// Whether this store got to a version by the commit that the root names there.
    pub holds: &'a (dyn Fn(u64, &CommitName) -> Result<bool, CommitRefusal> + Sync),
    /// What a root of the graph starts from.
    pub base: &'a (dyn Fn() -> Result<RootBase, CommitRefusal> + Sync),
}

impl GraphBootstrap<'_> {
    /// Whether the graph is the one `prior` stands for, so that its batches go on.
    /// An identity a root does not record is no difference.
    fn continues(&self, prior: &VersionManifest) -> bool {
        fn same(root: &Option<String>, graph: &Option<String>) -> bool {
            root.is_none() || root == graph
        }
        prior.state == ObjectRootState::Live
            && prior.graph_name == self.graph_name
            && prior.graph_type == self.graph_type
            && same(&prior.owner, &self.owner)
            && same(&prior.incarnation_id, &self.incarnation_id)
            && self.left_behind_at.is_none()
    }

    /// What this commit does to the root `prior`, or why it belongs to another engine: a root
    /// that this store did not write last holds commits that this store does not have. The
    /// version alone does not tell: another copy of this store counts from the same one.
    fn event_on(&self, prior: &VersionManifest) -> Result<ObjectRootEvent, CommitRefusal> {
        match compare_root(
            prior,
            self.incarnation_id.as_deref(),
            self.left_behind_at.unwrap_or(self.graph_version),
        ) {
            RootComparison::Moved(detail) => Err(CommitRefusal::Diverged {
                detail: format!("{detail}. {MOVED_WHILE_OPEN}"),
            }),
            RootComparison::Same if !self.has_last_commit_of(prior)? => {
                Err(CommitRefusal::Diverged {
                    detail: format!(
                        "graph {} has a commit in the object root, at version {}, that is not in \
                         this store. {MOVED_WHILE_OPEN}",
                        prior.graph_name, prior.graph_version
                    ),
                })
            }
            RootComparison::Same | RootComparison::OfAnEarlierGraph => Ok(match self.event {
                ObjectRootEvent::Commit if !self.continues(prior) => ObjectRootEvent::Begin,
                event => event,
            }),
        }
    }
}

impl GraphBootstrap<'_> {
    /// Whether this store has the commit that the live root `prior` is at.
    fn has_last_commit_of(&self, prior: &VersionManifest) -> Result<bool, CommitRefusal> {
        match &prior.last_commit {
            Some(last) => (self.holds)(prior.graph_version, last),
            None => Ok(prior.graph_version == 0),
        }
    }
}

/// What a person can do when the root of a graph is not where the running engine left it.
const MOVED_WHILE_OPEN: &str = "Another engine committed there, or a commit of this engine landed \
    and its answer was lost. Make sure that no other engine writes there, then start this engine \
    again: it takes the commits of the root over and accepts writes to the graph again";

/// What the root of a graph is to a store that holds a graph of that name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RootComparison {
    /// The root is at the version the store last read or wrote.
    Same,
    /// The root belongs to a graph that was deleted, or that a release without retired roots
    /// deleted; the name is free.
    OfAnEarlierGraph,
    /// Another engine published, deleted or created the graph; says what.
    Moved(String),
}

/// Compare the root `head` with a store that holds the graph under `incarnation` and last had the
/// root at `version`.
pub fn compare_root(
    head: &VersionManifest,
    incarnation: Option<&str>,
    version: u64,
) -> RootComparison {
    let graph = &head.graph_name;
    let known = head.incarnation_id.as_deref();
    let of_another = matches!((known, incarnation), (Some(root), Some(own)) if root != own);
    match head.state {
        ObjectRootState::Retired if known.is_some() && known == incarnation => {
            RootComparison::Moved(format!("graph {graph} was deleted in the object root"))
        }
        ObjectRootState::Retired => RootComparison::OfAnEarlierGraph,
        ObjectRootState::Live if of_another && head.schema_version >= SCHEMA_WITH_RETIRED_ROOTS => {
            RootComparison::Moved(format!(
                "graph {graph} was deleted and created again in the object root"
            ))
        }
        ObjectRootState::Live if of_another => RootComparison::OfAnEarlierGraph,
        ObjectRootState::Live if head.graph_version != version => RootComparison::Moved(format!(
            "graph {graph} is at version {} in the object root, and this store expects {version}",
            head.graph_version
        )),
        ObjectRootState::Live => RootComparison::Same,
    }
}

fn hex_digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let out = hasher.finalize();
    out.iter().map(|b| format!("{b:02x}")).collect()
}

/// Manifest schema version written by the commit path.
const SCHEMA_VERSION: u32 = 3;

/// The first manifest schema whose writer retires the root of a deleted graph.
const SCHEMA_WITH_RETIRED_ROOTS: u32 = 3;

/// How many manifests of commits that stopped before `HEAD` one publish passes over.
const ORPHAN_MANIFESTS: u64 = 64;

/// Sanitize a logical name into a single object-store path segment.
fn path_segment(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect()
}

/// Typed refusal of one publish. `wire_code` is the literal the wire
/// boundary keeps stable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitRefusal {
    /// No `HEAD` document to fence on; publishing needs the bootstrapped
    /// manifest of the open path first.
    HeadMissing,
    /// The conditional put lost its fence: another publisher advanced
    /// `HEAD` (or took this manifest version) since it was read.
    PublishStale { version: u64 },
    /// Another engine moved the root of this graph since this store read it. Every commit to the
    /// graph is refused until the store reads the root again.
    Diverged { detail: String },
    /// The stored previous manifest no longer hashes to its stated digest.
    DigestMismatch { version: u64, key: String },
    /// The previous manifest is unreadable or not self-consistent.
    InvalidManifest { version: u64, detail: String },
    /// The remote object store failed for a reason outside this row.
    Remote { detail: String },
}

impl CommitRefusal {
    pub fn wire_code(&self) -> &'static str {
        match self {
            Self::PublishStale { .. } | Self::Diverged { .. } => "OBJECT_PUBLISH_STALE",
            Self::DigestMismatch { .. } => "OBJECT_SEGMENT_DIGEST_MISMATCH",
            Self::HeadMissing | Self::InvalidManifest { .. } | Self::Remote { .. } => {
                "OBJECT_HEAD_MISSING"
            }
        }
    }
}

/// Commit-path publisher over any `object_store` implementation. Steps 2–4
/// of MEDULLA-OBJECT-STORAGE-BACKEND-R003; step 1 (the local store commit)
/// and step 5 (the ack) stay with the calling backend.
#[derive(Debug, Clone)]
pub struct ObjectPublisher {
    store: std::sync::Arc<dyn ObjectStore>,
    root: String,
    /// Manifest schema version written by this publisher.
    schema_version: u32,
}

impl ObjectPublisher {
    pub fn new(store: std::sync::Arc<dyn ObjectStore>, root: impl Into<String>) -> Self {
        Self {
            store,
            root: root.into(),
            schema_version: SCHEMA_VERSION,
        }
    }

    fn head_path(&self, tenant: &str, graph: &str) -> ObjPath {
        ObjPath::from(format!(
            "{}/{}/{}/HEAD",
            self.root.trim_matches('/'),
            path_segment(tenant),
            path_segment(graph)
        ))
    }

    fn manifest_path(&self, tenant: &str, graph: &str, version: u64) -> ObjPath {
        ObjPath::from(format!(
            "{}/{}/{}/manifests/{version:020}.json",
            self.root.trim_matches('/'),
            path_segment(tenant),
            path_segment(graph)
        ))
    }

    fn segment_path(&self, tenant: &str, graph: &str, key: &str) -> ObjPath {
        ObjPath::from(format!(
            "{}/{}/{}/segments/{}.seg",
            self.root.trim_matches('/'),
            path_segment(tenant),
            path_segment(graph),
            key
        ))
    }

    async fn get(&self, path: &ObjPath) -> Result<Vec<u8>, CommitRefusal> {
        match self.store.get(path).await {
            Ok(result) => Ok(result
                .bytes()
                .await
                .map_err(|e| CommitRefusal::Remote {
                    detail: e.to_string(),
                })?
                .to_vec()),
            Err(object_store::Error::NotFound { .. }) => Err(CommitRefusal::HeadMissing),
            Err(e) => Err(CommitRefusal::Remote {
                detail: e.to_string(),
            }),
        }
    }

    async fn put_opts(
        &self,
        path: &ObjPath,
        bytes: Vec<u8>,
        options: PutOptions,
    ) -> Result<(), object_store::Error> {
        self.store
            .put_opts(path, bytes.into(), options)
            .await
            .map(|_| ())
    }

    /// Get the current `HEAD` plus the version tag its conditional put must
    /// fence on. An unsigned `None` means no `HEAD` document exists yet.
    async fn fence_head(
        &self,
        tenant: &str,
        graph: &str,
    ) -> Result<Option<(ObjectHead, object_store::UpdateVersion)>, CommitRefusal> {
        let path = self.head_path(tenant, graph);
        match self.store.get_opts(&path, Default::default()).await {
            Ok(result) => {
                let meta = result.meta.clone();
                let bytes = result.bytes().await.map_err(|e| CommitRefusal::Remote {
                    detail: e.to_string(),
                })?;
                let head: ObjectHead =
                    serde_json::from_slice(&bytes).map_err(|e| CommitRefusal::Remote {
                        detail: format!("HEAD decode: {e}"),
                    })?;
                Ok(Some((
                    head,
                    object_store::UpdateVersion {
                        e_tag: meta.e_tag,
                        version: meta.version,
                    },
                )))
            }
            Err(object_store::Error::NotFound { .. }) => Ok(None),
            Err(e) => Err(CommitRefusal::Remote {
                detail: e.to_string(),
            }),
        }
    }

    async fn read_previous_manifest(
        &self,
        tenant: &str,
        graph: &str,
        version: u64,
    ) -> Result<VersionManifest, CommitRefusal> {
        let key = format!("manifests/{version:020}.json");
        let bytes = self
            .get(&self.manifest_path(tenant, graph, version))
            .await
            .map_err(|r| match r {
                CommitRefusal::HeadMissing => CommitRefusal::InvalidManifest {
                    version,
                    detail: format!("previous manifest {key} absent"),
                },
                other => other,
            })?;
        let manifest: VersionManifest =
            serde_json::from_slice(&bytes).map_err(|e| CommitRefusal::InvalidManifest {
                version,
                detail: format!("manifest decode: {e}"),
            })?;
        if manifest.version != version {
            return Err(CommitRefusal::InvalidManifest {
                version,
                detail: format!("manifest self-reports version {}", manifest.version),
            });
        }
        let stated = manifest
            .body_digest()
            .map_err(|e| CommitRefusal::Remote { detail: e })?;
        if manifest.digest != stated {
            return Err(CommitRefusal::DigestMismatch { version, key });
        }
        Ok(manifest)
    }

    /// Upload the snapshot a root of `root`'s graph starts from; a graph with no
    /// data has the implicit empty one. Returns it with the commit it stands for.
    async fn put_snapshot(
        &self,
        tenant: &str,
        graph: &str,
        root: &GraphBootstrap<'_>,
    ) -> Result<(SegmentHeader, Option<CommitName>), CommitRefusal> {
        let RootBase { rows, commit } = (root.base)()?;
        if rows.is_empty() {
            return Ok((SegmentHeader::empty(), commit));
        }
        let key = hex_digest(&rows);
        self.store
            .put(&self.segment_path(tenant, graph, &key), rows.into())
            .await
            .map_err(|e| CommitRefusal::Remote {
                detail: e.to_string(),
            })?;
        let header = SegmentHeader {
            key: key.clone(),
            sha256: key,
        };
        Ok((header, commit))
    }

    /// Bootstrap version zero of a graph that has no `HEAD`: its snapshot (empty
    /// for a graph with no data, its row pages otherwise), the manifest of
    /// version zero (create-only) and `HEAD` (create-only). The manifest records
    /// the graph's name, type and version. A `HEAD` that another bootstrap wrote
    /// first stays: the publish after this one compares it with this store. A manifest of
    /// version zero without a `HEAD` is what a bootstrap left that stopped between the two. No
    /// root names it, so this one takes its place.
    pub async fn bootstrap(
        &self,
        tenant: &str,
        graph: &str,
        bootstrap: &GraphBootstrap<'_>,
    ) -> Result<(), CommitRefusal> {
        let (snapshot, base_commit) = self.put_snapshot(tenant, graph, bootstrap).await?;
        let mut manifest = VersionManifest {
            schema_version: self.schema_version,
            tenant: tenant.to_string(),
            graph: graph.to_string(),
            version: 0,
            parent_version: None,
            graph_name: bootstrap.graph_name.clone(),
            graph_type: bootstrap.graph_type,
            owner: bootstrap.owner.clone(),
            incarnation_id: bootstrap.incarnation_id.clone(),
            state: OBJECT_ROOT_MACHINE.initial,
            graph_version: bootstrap.graph_version,
            seal_key_id: bootstrap.seal_key_id.clone(),
            last_commit: base_commit.clone(),
            base_commit,
            snapshot,
            batches: Vec::new(),
            digest: String::new(),
        };
        manifest.digest = manifest
            .body_digest()
            .map_err(|e| CommitRefusal::Remote { detail: e })?;
        let create = || PutOptions {
            mode: PutMode::Create,
            ..PutOptions::default()
        };
        let remote = |e: serde_json::Error| CommitRefusal::Remote {
            detail: e.to_string(),
        };
        let created = |result: Result<(), object_store::Error>| match result {
            Ok(()) | Err(object_store::Error::AlreadyExists { .. }) => Ok(()),
            Err(other) => Err(CommitRefusal::Remote {
                detail: other.to_string(),
            }),
        };
        let first = self.manifest_path(tenant, graph, 0);
        let bytes = serde_json::to_vec(&manifest).map_err(remote)?;
        match self.put_opts(&first, bytes.clone(), create()).await {
            Err(object_store::Error::AlreadyExists { .. }) => {
                if self.fence_head(tenant, graph).await?.is_some() {
                    return Ok(());
                }
                self.replace_left_manifest(&first, bytes).await?;
            }
            other => created(other)?,
        }
        let head = ObjectHead {
            version: 0,
            manifest: format!("manifests/{:020}.json", 0),
        };
        created(
            self.put_opts(
                &self.head_path(tenant, graph),
                serde_json::to_vec(&head).map_err(remote)?,
                create(),
            )
            .await,
        )
    }

    /// Put `manifest` in the place of the one a stopped bootstrap left at `path`. The put is
    /// conditional on what was read there. When another bootstrap is faster, its `HEAD` and the
    /// comparison of the publish decide.
    async fn replace_left_manifest(
        &self,
        path: &ObjPath,
        manifest: Vec<u8>,
    ) -> Result<(), CommitRefusal> {
        let remote = |error: object_store::Error| CommitRefusal::Remote {
            detail: error.to_string(),
        };
        let left = self.store.get(path).await.map_err(remote)?;
        let seen = object_store::UpdateVersion {
            e_tag: left.meta.e_tag.clone(),
            version: left.meta.version.clone(),
        };
        if left.bytes().await.map_err(remote)? == manifest {
            return Ok(());
        }
        let options = PutOptions {
            mode: PutMode::Update(seen),
            ..PutOptions::default()
        };
        match self.put_opts(path, manifest, options).await {
            Ok(()) | Err(object_store::Error::Precondition { .. }) => Ok(()),
            Err(error) => Err(remote(error)),
        }
    }

    /// Steps 2–4: upload this commit's `BatchSegment` as an immutable,
    /// content-addressed segment, put the next manifest create-only, then
    /// conditionally update `HEAD`. Returns the `HEAD` as the fence confirmed
    /// it, carrying the new version the caller may ack after step 4. A commit that
    /// moves the graph version passes it as `graph_version`; any other commit
    /// carries the prior manifest's. The
    /// `batch_segment` bytes are the encoded segment payload verified in
    /// place; the caller holds the already-durable local copy.
    ///
    /// The manifest names the graph as `root` does, never as the prior manifest
    /// does: a graph that was deleted and created again under one name is another
    /// graph, with an owner of its own. Its first commit starts a new root, from
    /// its own snapshot and without the batches of the graph before it. A commit
    /// that deletes the graph leaves a retired root, which holds no data.
    pub async fn publish(
        &self,
        tenant: &str,
        graph: &str,
        batch_segment: &[u8],
        graph_version: Option<u64>,
        root: &GraphBootstrap<'_>,
    ) -> Result<ObjectHead, CommitRefusal> {
        let (prior_head, fence) = match self.fence_head(tenant, graph).await? {
            Some(pair) => pair,
            None => return Err(CommitRefusal::HeadMissing),
        };
        let prior_version = prior_head.version;
        let prior = self
            .read_previous_manifest(tenant, graph, prior_version)
            .await?;

        let event = root.event_on(&prior)?;

        // Step 2: the batch segment is immutable and content-addressed; a
        // byte-identical existing object is the same object.
        let segment_key = hex_digest(batch_segment);
        self.store
            .put(
                &self.segment_path(tenant, graph, &segment_key),
                batch_segment.to_vec().into(),
            )
            .await
            .map_err(|e| CommitRefusal::Remote {
                detail: e.to_string(),
            })?;

        let segment = SegmentHeader {
            key: segment_key.clone(),
            sha256: segment_key,
        };
        let state = prior
            .state
            .apply(event)
            .map_err(|refused| CommitRefusal::Remote {
                detail: refused.to_string(),
            })?;
        let ((snapshot, base_commit), batches, seal_key_id, base_version) = match event {
            ObjectRootEvent::Retire => (
                (SegmentHeader::empty(), None),
                Vec::new(),
                None,
                root.graph_version,
            ),
            ObjectRootEvent::Commit => {
                let mut batches = prior.batches;
                batches.push(segment);
                (
                    (prior.snapshot, prior.base_commit),
                    batches,
                    prior.seal_key_id,
                    prior.graph_version,
                )
            }
            ObjectRootEvent::Begin => (
                self.put_snapshot(tenant, graph, root).await?,
                vec![segment],
                root.seal_key_id.clone(),
                root.graph_version,
            ),
        };

        // Step 3: the next manifest, create-only. Losing this put before the
        // `HEAD` fence still leaves `HEAD` unchanged — the unacked commit
        // stays absent from the root. A commit that stopped before its `HEAD`
        // left its manifest behind. The number is then passed over: only
        // the fence of step 4 decides which manifest becomes the root.
        let mut manifest = VersionManifest {
            schema_version: self.schema_version,
            tenant: tenant.to_string(),
            graph: graph.to_string(),
            version: prior_version,
            parent_version: Some(prior_version),
            graph_name: root.graph_name.clone(),
            graph_type: root.graph_type,
            owner: root.owner.clone(),
            incarnation_id: root.incarnation_id.clone(),
            state,
            graph_version: graph_version.unwrap_or(base_version),
            seal_key_id,
            base_commit,
            last_commit: (event != ObjectRootEvent::Retire).then(|| root.commit.clone()),
            snapshot,
            batches,
            digest: String::new(),
        };
        let mut placed = false;
        for next_version in prior_version + 1..=prior_version + 1 + ORPHAN_MANIFESTS {
            manifest.version = next_version;
            manifest.digest = manifest
                .body_digest()
                .map_err(|e| CommitRefusal::Remote { detail: e })?;
            let bytes = serde_json::to_vec(&manifest).map_err(|e| CommitRefusal::Remote {
                detail: e.to_string(),
            })?;
            let create = PutOptions {
                mode: PutMode::Create,
                ..PutOptions::default()
            };
            let path = self.manifest_path(tenant, graph, next_version);
            match self.put_opts(&path, bytes, create).await {
                Ok(()) => {
                    placed = true;
                    break;
                }
                Err(
                    object_store::Error::AlreadyExists { .. }
                    | object_store::Error::Precondition { .. },
                ) => {}
                Err(other) => {
                    return Err(CommitRefusal::Remote {
                        detail: other.to_string(),
                    })
                }
            }
        }
        if !placed {
            return Err(CommitRefusal::PublishStale {
                version: prior_version,
            });
        }
        let next_version = manifest.version;
        let manifest_key = format!("manifests/{next_version:020}.json");

        // Step 4: the fence. A conditional put on the `HEAD` version tag
        // read above; a losing put means another publisher advanced the
        // graph and this node's local commit must be discarded.
        let head = ObjectHead {
            version: next_version,
            manifest: manifest_key.clone(),
        };
        let head_bytes = serde_json::to_vec(&head).map_err(|e| CommitRefusal::Remote {
            detail: e.to_string(),
        })?;
        if let Err(e) = self
            .put_opts(
                &self.head_path(tenant, graph),
                head_bytes,
                PutOptions {
                    mode: PutMode::Update(fence),
                    ..PutOptions::default()
                },
            )
            .await
        {
            // The put can land while its answer is lost, and a client that asks again then loses
            // against itself. This publish alone made the manifest that `HEAD` would name.
            if let Ok(Some((now, _))) = self.fence_head(tenant, graph).await {
                if now == head {
                    return Ok(head);
                }
            }
            return Err(match e {
                object_store::Error::Precondition { .. }
                | object_store::Error::AlreadyExists { .. } => CommitRefusal::PublishStale {
                    version: prior_version,
                },
                other => CommitRefusal::Remote {
                    detail: other.to_string(),
                },
            });
        }

        Ok(ObjectHead {
            version: next_version,
            manifest: manifest_key,
        })
    }
}
