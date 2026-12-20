//! The durable branch registry (MEDULLA-BRANCH-MERGE-R001).
//!
//! One kernel-owned owner file, `branch_registry.redb`, of layout
//! `OwnerLayout::BranchRegistry`. A branch is one registry row; it copies no
//! graph data. Every create is one admitted, ledgered, fenced and
//! version-bumping mutation through the store's own `MutationKernel`, and the
//! existence check runs inside that same write transaction, so two racing
//! creates of one name cannot both land.

use std::path::Path;
use std::sync::Arc;

use medulla_mutation_types::branch::{
    branch_commit_id, Branch, BranchCommit, BranchMutationRefusal, BranchRef,
};
use medulla_source_types_machine::source_path_grant::PathGrant;
use medulla_types_contract::contract::ServerErrorCode;
use redb::{ReadableTable, ReadableTableMetadata};

/// The owner file name under the persist dir.
pub const BRANCH_REGISTRY_FILE: &str = "branch_registry.redb";
/// The physical authority of [`BRANCH_REGISTRY_FILE`].
pub const BRANCH_REGISTRY_PHYSICAL_STORE: &str = "epistemic-graph:branch-registry";
const BRANCH_REGISTRY_SCOPE_RESOURCE: &str = "branch-registry";
const BRANCH_REGISTRY_SCOPE_INCARNATION: &str = "branch-registry:v1";

type Durable = medulla_store::sidecar_store::SidecarStore<medulla_storage::BranchRegistryOwner>;

/// Why a create wrote nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchCreateError {
    /// A refusal the caller can act on.
    Refused(ServerErrorCode),
    /// The store itself failed.
    Store(String),
}

impl From<String> for BranchCreateError {
    fn from(error: String) -> Self {
        Self::Store(error)
    }
}

/// The branch registry owner file.
pub struct BranchRegistry {
    durable: Durable,
}

impl std::fmt::Debug for BranchRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BranchRegistry").finish_non_exhaustive()
    }
}

fn encode(branch: &Branch) -> Result<Vec<u8>, String> {
    rmp_serde::to_vec_named(branch).map_err(|error| error.to_string())
}

fn decode_commit(bytes: &[u8]) -> Result<BranchCommit, String> {
    rmp_serde::from_slice(bytes).map_err(|error| error.to_string())
}

fn decode(bytes: &[u8]) -> Result<Branch, String> {
    rmp_serde::from_slice(bytes).map_err(|error| error.to_string())
}

impl BranchRegistry {
    /// Open (or create) `branch_registry.redb` under `persist_dir`.
    pub fn open(persist_dir: &str) -> Result<Self, String> {
        let path = Path::new(persist_dir).join(BRANCH_REGISTRY_FILE);
        let durable = Durable::open(
            &path,
            BRANCH_REGISTRY_PHYSICAL_STORE,
            BRANCH_REGISTRY_SCOPE_RESOURCE,
            BRANCH_REGISTRY_SCOPE_INCARNATION,
            medulla_kernel::store_authority::process_authority(),
        )?;
        Ok(Self { durable })
    }

    /// The registry row of `branch`, if one exists.
    pub fn get(&self, branch: &BranchRef) -> Result<Option<Branch>, String> {
        let read = self.durable.read()?;
        let table = read
            .open_owner_table(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)?;
        let row = table
            .get(branch.registry_key().as_str())
            .map_err(|error| error.to_string())?;
        row.map(|value| decode(value.value())).transpose()
    }

    /// Write one new registry row. Refuses `BRANCH_EXISTS`, writing nothing,
    /// when the name already has a row (deleted or not).
    pub fn create(&self, branch: &Branch) -> Result<(), BranchCreateError> {
        let key = BranchRef {
            tenant: branch.tenant.clone(),
            graph: branch.graph.clone(),
            name: branch.name.clone(),
        }
        .registry_key();
        let bytes = encode(branch)?;
        let mut exists = false;
        let outcome = self.durable.maintain("branch_create", |owner| {
            let mut table = owner
                .open_table(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)?;
            if table
                .get(key.as_str())
                .map_err(|error| error.to_string())?
                .is_some()
            {
                exists = true;
                return Err(ServerErrorCode::BranchExists.as_str().to_string());
            }
            table
                .insert(key.as_str(), bytes.as_slice())
                .map(|_| ())
                .map_err(|error| error.to_string())
        });
        match outcome {
            Ok(()) => Ok(()),
            Err(_) if exists => Err(BranchCreateError::Refused(ServerErrorCode::BranchExists)),
            Err(error) => Err(BranchCreateError::Store(error)),
        }
    }
}

/// Row key of one commit: `commit:` cannot collide with a registry key, which
/// starts with a decimal length.
fn commit_row_key(branch: &BranchRef, commit_id: &str) -> String {
    format!("commit:{}:{commit_id}", branch.registry_key())
}

/// Row key of the batch-to-commit index that makes a replay return the
/// original commit.
fn batch_row_key(branch: &BranchRef, batch_id: &str) -> String {
    format!("batch:{}:{batch_id}", branch.registry_key())
}

/// The facts of one branch-scoped mutation that become a commit.
#[derive(Debug, Clone)]
pub struct BranchCommitInput {
    /// The client batch id; a replay of it returns the original commit.
    pub batch_id: String,
    /// The engine version that produced the commit.
    pub engine_version: u64,
    /// Digest of the manifest the commit applies.
    pub manifest_digest: String,
    /// The principal that made the change.
    pub actor: String,
    /// Commit time, epoch milliseconds.
    pub created_at_ms: u64,
    /// The record the commit carries (a branch write's mutation, R006), if any.
    pub payload: Option<Vec<u8>>,
}

/// Row key of the payload a commit carries (a source changeset,
/// MEDULLA-SCM-R002): `payload:` cannot collide with `commit:` or `batch:`.
fn payload_row_key(branch: &BranchRef, commit_id: &str) -> String {
    format!("payload:{}:{commit_id}", branch.registry_key())
}

/// Row key of the full tree snapshot stored at a commit (MEDULLA-SCM-R004):
/// `tree:` cannot collide with `commit:`, `batch:` or `payload:`.
fn checkpoint_row_key(branch: &BranchRef, commit_id: &str) -> String {
    format!("tree:{}:{commit_id}", branch.registry_key())
}

/// Row key of one history index row (MEDULLA-SCM-R005.1): `hist:` cannot
/// collide with `commit:`, `batch:`, `payload:` or `tree:`. `relative` is built
/// only by the key functions of `medulla_compute::source_history`.
fn history_row_key(branch: &BranchRef, relative: &str) -> String {
    format!("hist:{}:{relative}", branch.registry_key())
}

/// Row key of one path grant (MEDULLA-SCM-R007): `grant:` cannot collide with
/// `commit:`, `batch:`, `payload:`, `tree:` or `hist:`. Every variable part is
/// length-prefixed, so no part can forge another.
fn grant_row_key(tenant: &str, repo: &str, principal: &str, prefix: &str) -> String {
    format!(
        "{}{}:{prefix}",
        grant_row_prefix(tenant, repo),
        grant_principal_part(principal)
    )
}

fn grant_row_prefix(tenant: &str, repo: &str) -> String {
    format!("grant:{}:{tenant}/{}:{repo}:", tenant.len(), repo.len())
}

fn grant_principal_part(principal: &str) -> String {
    format!("{}:{principal}", principal.len())
}

/// What a commit builder returns: the commit facts plus the payload that
/// commits atomically with the head advance.
#[derive(Debug, Clone)]
pub struct CommitPlan {
    /// The engine version that produced the commit.
    pub engine_version: u64,
    /// Digest of the manifest the commit applies.
    pub manifest_digest: String,
    /// The principal that made the change.
    pub actor: String,
    /// Commit time, epoch milliseconds.
    pub created_at_ms: u64,
    /// The payload committed atomically with the head advance, if any.
    pub payload: Option<Vec<u8>>,
    /// The full tree snapshot committed with the commit, written every
    /// `tree_checkpoint_interval` changesets (MEDULLA-SCM-R004).
    pub checkpoint: Option<Vec<u8>>,
    /// The history index rows `(relative key, value)` committed with the
    /// commit (MEDULLA-SCM-R005.1).
    pub history_rows: Vec<(String, Vec<u8>)>,
}

/// Reads the payload of an earlier commit inside the append transaction.
pub type PayloadReader<'a> = &'a dyn Fn(&str) -> Result<Option<Vec<u8>>, String>;

/// Reads one history index row by relative key inside the append transaction
/// (MEDULLA-SCM-R005.1).
pub type HistoryReader<'a> = &'a dyn Fn(&str) -> Result<Option<Vec<u8>>, String>;

/// Why an append wrote nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppendError {
    /// The branch refused or the store failed.
    Branch(BranchCreateError),
    /// The commit builder refused; the text is the ready refusal message.
    Rejected(String),
}

/// A branch head with every commit reachable from it (MEDULLA-BRANCH-MERGE-R003).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeView {
    /// The head commit id; a base pointer when the branch has no commit.
    pub head: String,
    /// The head's generation; 0 for a base pointer.
    pub generation: u64,
    /// Every commit row reachable from the head, in this branch's namespace.
    pub commits: Vec<BranchCommit>,
}

/// Why a head move wrote nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadMoveError {
    /// A branch refusal decided before any write.
    Branch(BranchMutationRefusal),
    /// The target head moved past the head the merge was classified against.
    Stale,
    /// The store itself failed.
    Store(String),
}

/// How a merge publication moves the target head (MEDULLA-BRANCH-MERGE-R007).
#[derive(Debug, Clone)]
pub enum MergeHeadMove {
    /// Fast-forward: the head becomes the source head and no commit is written.
    FastForward,
    /// A two-parent merge commit (the target head first, the source head
    /// second). `replay_key` is `(source_head, target_head, merge_base)`.
    Merge {
        /// The replay key `(source_head, target_head, merge_base)`.
        replay_key: String,
        /// The merge commit to write.
        input: BranchCommitInput,
    },
}

/// What one merge publication writes into the registry, in one transaction.
#[derive(Debug, Clone)]
pub struct MergeWrite {
    /// How the target head moves.
    pub head_move: MergeHeadMove,
    /// History index rows (relative keys) copied into the target when it lacks
    /// them; a row the target already holds is left as it is.
    pub history_rows: Vec<(String, Vec<u8>)>,
}

/// The commit a branch write produced and whether it already existed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppendedCommit {
    /// The commit the write produced.
    pub commit: BranchCommit,
    /// Whether the commit already existed (an idempotent replay).
    pub replayed: bool,
}

fn branch_refusal(row: &Branch, caller_tenant: &str) -> Option<BranchMutationRefusal> {
    if row.tenant != caller_tenant {
        Some(BranchMutationRefusal::BranchTenantDenied)
    } else if row.deleted {
        Some(BranchMutationRefusal::BranchDeleted)
    } else {
        None
    }
}

impl BranchRegistry {
    /// The live branch of `branch` for `caller_tenant`, or the typed refusal
    /// that is decided before any graph change (MEDULLA-BRANCH-MERGE-R002).
    pub fn resolve_live(
        &self,
        branch: &BranchRef,
        caller_tenant: &str,
    ) -> Result<Result<Branch, BranchMutationRefusal>, String> {
        Ok(match self.get(branch)? {
            None => Err(BranchMutationRefusal::BranchUnknown),
            Some(row) => match branch_refusal(&row, caller_tenant) {
                Some(refusal) => Err(refusal),
                None => Ok(row),
            },
        })
    }

    /// Every live (not deleted) branch row of `graph` for `tenant`, in name order
    /// (MEDULLA-SCM-R851). The scan is bounded to the length-prefixed `tenant/graph/` key
    /// prefix, which no other row kind shares.
    pub fn live_branches_of(&self, tenant: &str, graph: &str) -> Result<Vec<Branch>, String> {
        let read = self.durable.read()?;
        let table = read
            .open_owner_table(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)?;
        let low = format!("{}:{tenant}/{}:{graph}/", tenant.len(), graph.len());
        let mut branches = Vec::new();
        for entry in table
            .range::<&str>(low.as_str()..)
            .map_err(|error| error.to_string())?
        {
            let (key, value) = entry.map_err(|error| error.to_string())?;
            if !key.value().starts_with(low.as_str()) {
                break;
            }
            let row = decode(value.value())?;
            // The trunk's changeset chain is not a branch (MEDULLA-BRANCH-MERGE-R007).
            if !row.deleted
                && row.tenant == tenant
                && row.graph == graph
                && row.name != medulla_mutation_types::branch::RESERVED_BRANCH_NAME
            {
                branches.push(row);
            }
        }
        branches.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(branches)
    }

    /// The commit a prior attempt with `batch_id` appended, if any.
    pub fn commit_for_batch(
        &self,
        branch: &BranchRef,
        batch_id: &str,
    ) -> Result<Option<BranchCommit>, String> {
        let read = self.durable.read()?;
        let table = read
            .open_owner_table(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)?;
        let Some(id) = table
            .get(batch_row_key(branch, batch_id).as_str())
            .map_err(|error| error.to_string())?
            .map(|value| value.value().to_vec())
        else {
            return Ok(None);
        };
        let id = String::from_utf8(id).map_err(|error| error.to_string())?;
        table
            .get(commit_row_key(branch, &id).as_str())
            .map_err(|error| error.to_string())?
            .map(|value| decode_commit(value.value()))
            .transpose()
    }

    /// Every commit of the branch, newest first, following the single parent
    /// chain from the head to the base pointer.
    pub fn chain(&self, branch: &BranchRef) -> Result<Vec<BranchCommit>, String> {
        let Some(row) = self.get(branch)? else {
            return Ok(Vec::new());
        };
        let read = self.durable.read()?;
        let table = read
            .open_owner_table(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)?;
        let mut commits = Vec::new();
        let mut cursor = row.head_commit;
        loop {
            let Some(commit) = table
                .get(commit_row_key(branch, &cursor).as_str())
                .map_err(|error| error.to_string())?
                .map(|value| decode_commit(value.value()))
                .transpose()?
            else {
                break;
            };
            cursor = commit.parents.first().cloned().unwrap_or_default();
            commits.push(commit);
        }
        Ok(commits)
    }

    /// Append one commit with the prior head as its single parent and advance
    /// the head, in ONE registry write transaction. A batch id that already
    /// has a commit returns it unchanged with `replayed` set and writes nothing.
    /// Refusals (`BRANCH_UNKNOWN`, `BRANCH_DELETED`, `BRANCH_TENANT_DENIED`)
    /// are decided inside the same transaction and write nothing.
    pub fn append_commit(
        &self,
        branch: &BranchRef,
        caller_tenant: &str,
        input: &BranchCommitInput,
    ) -> Result<AppendedCommit, BranchCreateError> {
        let plan = CommitPlan {
            engine_version: input.engine_version,
            manifest_digest: input.manifest_digest.clone(),
            actor: input.actor.clone(),
            created_at_ms: input.created_at_ms,
            payload: input.payload.clone(),
            checkpoint: None,
            history_rows: Vec::new(),
        };
        match self.append_with(branch, caller_tenant, &input.batch_id, |_, _, _| Ok(plan)) {
            Ok(done) => Ok(done),
            Err(AppendError::Branch(error)) => Err(error),
            Err(AppendError::Rejected(text)) => Err(BranchCreateError::Store(text)),
        }
    }

    /// The head and every commit reachable from it through any parent, for the
    /// merge-base walk (MEDULLA-BRANCH-MERGE-R003). Unlike [`Self::chain`] this
    /// follows every parent of a merge commit. A parent with no row in this
    /// branch's namespace is a base pointer and ends that walk.
    pub fn merge_view(
        &self,
        branch: &BranchRef,
        caller_tenant: &str,
    ) -> Result<Result<MergeView, BranchMutationRefusal>, String> {
        let row = match self.resolve_live(branch, caller_tenant)? {
            Ok(row) => row,
            Err(refusal) => return Ok(Err(refusal)),
        };
        let read = self.durable.read()?;
        let table = read
            .open_owner_table(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)?;
        let mut commits: Vec<BranchCommit> = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut stack = vec![row.head_commit.clone()];
        while let Some(id) = stack.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            let Some(commit) = table
                .get(commit_row_key(branch, &id).as_str())
                .map_err(|error| error.to_string())?
                .map(|value| decode_commit(value.value()))
                .transpose()?
            else {
                continue;
            };
            stack.extend(commit.parents.iter().cloned());
            commits.push(commit);
        }
        let generation = commits
            .iter()
            .find(|commit| commit.id == row.head_commit)
            .map_or(0, |commit| commit.generation);
        Ok(Ok(MergeView {
            head: row.head_commit,
            generation,
            commits,
        }))
    }

    /// Publish one merge (MEDULLA-BRANCH-MERGE-R007): copy the commit rows and
    /// payloads and the history index rows the target lacks from the source,
    /// then either append the merge commit with TWO parents (the target head
    /// first, the source head second) or, for a fast-forward, move the head to
    /// the source head, in ONE registry transaction. A merge's `replay_key` is
    /// `(source_head, target_head, merge_base)`: a key that already has a
    /// commit returns it unchanged with `replayed` set and writes nothing. A
    /// target that is no longer at `expected_target_head` refuses
    /// [`HeadMoveError::Stale`] and writes nothing; it is never rebased.
    pub fn publish_merge(
        &self,
        target: &BranchRef,
        source: &BranchRef,
        caller_tenant: &str,
        expected_target_head: &str,
        write: &MergeWrite,
    ) -> Result<AppendedCommit, HeadMoveError> {
        let target_key = target.registry_key();
        let source_key = source.registry_key();
        let mut refused: Option<HeadMoveError> = None;
        let mut appended: Option<AppendedCommit> = None;
        let outcome = self.durable.maintain("branch_merge_publish", |owner| {
            let mut table = owner
                .open_table(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)?;
            let mut rows = Vec::with_capacity(2);
            for key in [&target_key, &source_key] {
                let existing = table
                    .get(key.as_str())
                    .map_err(|error| error.to_string())?
                    .map(|value| decode(value.value()))
                    .transpose()?;
                let Some(row) = existing else {
                    refused = Some(HeadMoveError::Branch(BranchMutationRefusal::BranchUnknown));
                    return Err("BRANCH_UNKNOWN".to_string());
                };
                if let Some(refusal) = branch_refusal(&row, caller_tenant) {
                    refused = Some(HeadMoveError::Branch(refusal.clone()));
                    return Err(refusal.code().as_str().to_string());
                }
                rows.push(row);
            }
            let source_row = rows.pop().ok_or("source row missing")?;
            let mut target_row = rows.pop().ok_or("target row missing")?;
            let batch_key = match &write.head_move {
                MergeHeadMove::Merge { replay_key, .. } => Some(batch_row_key(target, replay_key)),
                MergeHeadMove::FastForward => None,
            };
            let prior = match &batch_key {
                Some(key) => table
                    .get(key.as_str())
                    .map_err(|error| error.to_string())?
                    .map(|value| value.value().to_vec()),
                None => None,
            };
            if let Some(id) = prior {
                let id = String::from_utf8(id).map_err(|error| error.to_string())?;
                let bytes = table
                    .get(commit_row_key(target, &id).as_str())
                    .map_err(|error| error.to_string())?
                    .map(|value| value.value().to_vec())
                    .ok_or_else(|| "branch merge index names a missing commit".to_string())?;
                appended = Some(AppendedCommit {
                    commit: decode_commit(&bytes)?,
                    replayed: true,
                });
                return Ok(());
            }
            if target_row.head_commit != expected_target_head {
                refused = Some(HeadMoveError::Stale);
                return Err("MERGE_TARGET_STALE".to_string());
            }
            let mut stack = vec![source_row.head_commit.clone()];
            let mut seen = std::collections::BTreeSet::new();
            while let Some(id) = stack.pop() {
                if !seen.insert(id.clone()) {
                    continue;
                }
                let target_commit = commit_row_key(target, &id);
                if table
                    .get(target_commit.as_str())
                    .map_err(|error| error.to_string())?
                    .is_some()
                {
                    continue;
                }
                let Some(bytes) = table
                    .get(commit_row_key(source, &id).as_str())
                    .map_err(|error| error.to_string())?
                    .map(|value| value.value().to_vec())
                else {
                    continue;
                };
                let commit = decode_commit(&bytes)?;
                stack.extend(commit.parents.iter().cloned());
                table
                    .insert(target_commit.as_str(), bytes.as_slice())
                    .map_err(|error| error.to_string())?;
                let payload = table
                    .get(payload_row_key(source, &id).as_str())
                    .map_err(|error| error.to_string())?
                    .map(|value| value.value().to_vec());
                if let Some(payload) = payload {
                    table
                        .insert(payload_row_key(target, &id).as_str(), payload.as_slice())
                        .map_err(|error| error.to_string())?;
                }
            }
            for (relative, value) in &write.history_rows {
                let key = history_row_key(target, relative);
                let present = table
                    .get(key.as_str())
                    .map_err(|error| error.to_string())?
                    .is_some();
                if !present {
                    table
                        .insert(key.as_str(), value.as_slice())
                        .map_err(|error| error.to_string())?;
                }
            }
            let commit = match &write.head_move {
                MergeHeadMove::FastForward => {
                    let bytes = table
                        .get(commit_row_key(target, &source_row.head_commit).as_str())
                        .map_err(|error| error.to_string())?
                        .map(|value| value.value().to_vec())
                        .ok_or_else(|| "fast-forward source head has no commit row".to_string())?;
                    target_row.head_commit = source_row.head_commit.clone();
                    let row_bytes = encode(&target_row)?;
                    table
                        .insert(target_key.as_str(), row_bytes.as_slice())
                        .map_err(|error| error.to_string())?;
                    decode_commit(&bytes)?
                }
                MergeHeadMove::Merge { replay_key, input } => {
                    let generation_of = |branch: &BranchRef, id: &str| -> Result<u64, String> {
                        Ok(table
                            .get(commit_row_key(branch, id).as_str())
                            .map_err(|error| error.to_string())?
                            .map(|value| decode_commit(value.value()))
                            .transpose()?
                            .map_or(0, |commit| commit.generation))
                    };
                    let generation = generation_of(target, &target_row.head_commit)?
                        .max(generation_of(target, &source_row.head_commit)?)
                        + 1;
                    let mut commit = BranchCommit::single_parent_commit(
                        branch_commit_id(
                            target,
                            &target_row.head_commit,
                            replay_key,
                            &input.manifest_digest,
                        ),
                        target.name.clone(),
                        target_row.head_commit.clone(),
                        input.engine_version,
                        input.manifest_digest.clone(),
                        input.actor.clone(),
                        input.created_at_ms,
                    )
                    .with_generation(generation);
                    commit.parents.push(source_row.head_commit.clone());
                    let commit_bytes =
                        rmp_serde::to_vec_named(&commit).map_err(|error| error.to_string())?;
                    table
                        .insert(
                            commit_row_key(target, &commit.id).as_str(),
                            commit_bytes.as_slice(),
                        )
                        .map_err(|error| error.to_string())?;
                    if let Some(payload) = &input.payload {
                        table
                            .insert(
                                payload_row_key(target, &commit.id).as_str(),
                                payload.as_slice(),
                            )
                            .map_err(|error| error.to_string())?;
                    }
                    if let Some(batch_key) = &batch_key {
                        table
                            .insert(batch_key.as_str(), commit.id.as_bytes())
                            .map_err(|error| error.to_string())?;
                    }
                    target_row.head_commit = commit.id.clone();
                    let row_bytes = encode(&target_row)?;
                    table
                        .insert(target_key.as_str(), row_bytes.as_slice())
                        .map_err(|error| error.to_string())?;
                    commit
                }
            };
            appended = Some(AppendedCommit {
                commit,
                replayed: false,
            });
            Ok(())
        });
        match (outcome, refused, appended) {
            (Ok(()), _, Some(done)) => Ok(done),
            (_, Some(error), _) => Err(error),
            (Ok(()), None, None) => Err(HeadMoveError::Store(
                "branch merge was not applied".to_string(),
            )),
            (Err(error), None, _) => Err(HeadMoveError::Store(error)),
        }
    }

    /// The payload of one commit (MEDULLA-SCM-R002), if it carries one.
    pub fn commit_payload(
        &self,
        branch: &BranchRef,
        commit_id: &str,
    ) -> Result<Option<Vec<u8>>, String> {
        let read = self.durable.read()?;
        let table = read
            .open_owner_table(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)?;
        let found = table
            .get(payload_row_key(branch, commit_id).as_str())
            .map_err(|error| error.to_string())?
            .map(|value| value.value().to_vec());
        Ok(found)
    }

    /// The tree snapshot stored at one commit (MEDULLA-SCM-R004), if one was
    /// written there.
    pub fn commit_checkpoint(
        &self,
        branch: &BranchRef,
        commit_id: &str,
    ) -> Result<Option<Vec<u8>>, String> {
        let read = self.durable.read()?;
        let table = read
            .open_owner_table(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)?;
        let found = table
            .get(checkpoint_row_key(branch, commit_id).as_str())
            .map_err(|error| error.to_string())?
            .map(|value| value.value().to_vec());
        Ok(found)
    }

    /// Every path grant of `principal` on `repo` for `tenant`
    /// (MEDULLA-SCM-R007), in key order.
    pub fn path_grants(
        &self,
        tenant: &str,
        repo: &str,
        principal: &str,
    ) -> Result<Vec<PathGrant>, String> {
        let read = self.durable.read()?;
        let table = read
            .open_owner_table(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)?;
        let low = format!(
            "{}{}:",
            grant_row_prefix(tenant, repo),
            grant_principal_part(principal)
        );
        let mut grants = Vec::new();
        for entry in table
            .range::<&str>(low.as_str()..)
            .map_err(|error| error.to_string())?
        {
            let (key, value) = entry.map_err(|error| error.to_string())?;
            if !key.value().starts_with(low.as_str()) {
                break;
            }
            grants.push(
                rmp_serde::from_slice::<PathGrant>(value.value())
                    .map_err(|error| error.to_string())?,
            );
        }
        Ok(grants)
    }

    /// Every path grant of `principal` in `tenant`, on `repo` when given and on every
    /// repository otherwise (MEDULLA-SCM-R007.1), ordered by repository then prefix. The scan is bounded to the
    /// tenant's own `grant:` rows, and each row is matched on its decoded principal and
    /// repository, never on a key fragment.
    pub fn principal_path_grants(
        &self,
        tenant: &str,
        principal: &str,
        repo: Option<&str>,
    ) -> Result<Vec<PathGrant>, String> {
        let read = self.durable.read()?;
        let table = read
            .open_owner_table(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)?;
        let low = format!("grant:{}:{tenant}/", tenant.len());
        let mut grants = Vec::new();
        for entry in table
            .range::<&str>(low.as_str()..)
            .map_err(|error| error.to_string())?
        {
            let (key, value) = entry.map_err(|error| error.to_string())?;
            if !key.value().starts_with(low.as_str()) {
                break;
            }
            let grant = rmp_serde::from_slice::<PathGrant>(value.value())
                .map_err(|error| error.to_string())?;
            if grant.principal == principal && repo.is_none_or(|wanted| grant.repo == wanted) {
                grants.push(grant);
            }
        }
        // Key order puts a repository by name length first; the answer is by name.
        grants.sort_by(|a, b| (&a.repo, &a.prefix).cmp(&(&b.repo, &b.prefix)));
        Ok(grants)
    }

    /// Write one path grant for `tenant` through the admitted native mutation
    /// `path_grant` (MEDULLA-SCM-R007). The row is always inserted or replaced, whatever
    /// the bits: a grant with both bits false is a stored explicit deny, never a deletion,
    /// so `resolve` still picks it as the longest match and denies.
    pub fn set_path_grant(&self, tenant: &str, grant: &PathGrant) -> Result<(), BranchCreateError> {
        let key = grant_row_key(tenant, &grant.repo, &grant.principal, &grant.prefix);
        let bytes = rmp_serde::to_vec_named(grant).map_err(|error| error.to_string())?;
        self.durable
            .maintain("path_grant", |owner| {
                let mut table = owner.open_table(
                    medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY,
                )?;
                table
                    .insert(key.as_str(), bytes.as_slice())
                    .map(|_| ())
                    .map_err(|error| error.to_string())
            })
            .map_err(BranchCreateError::Store)
    }

    /// One history index row of `branch` by relative key (MEDULLA-SCM-R005.1).
    pub fn history_row(&self, branch: &BranchRef, key: &str) -> Result<Option<Vec<u8>>, String> {
        let read = self.durable.read()?;
        let table = read
            .open_owner_table(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)?;
        let found = table
            .get(history_row_key(branch, key).as_str())
            .map_err(|error| error.to_string())?
            .map(|value| value.value().to_vec());
        Ok(found)
    }

    /// At most `limit` history rows of `branch` whose relative key starts with
    /// `prefix` and is at or below `upper`, newest key first
    /// (MEDULLA-SCM-R005.1). Keys come back relative.
    pub fn history_scan_rev(
        &self,
        branch: &BranchRef,
        prefix: &str,
        upper: &str,
        limit: usize,
    ) -> Result<Vec<(String, Vec<u8>)>, String> {
        let read = self.durable.read()?;
        let table = read
            .open_owner_table(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)?;
        let low = history_row_key(branch, prefix);
        let high = history_row_key(branch, upper);
        let strip = history_row_key(branch, "").len();
        let mut rows = Vec::new();
        if high.as_str() < low.as_str() {
            return Ok(rows);
        }
        let range = table
            .range::<&str>(low.as_str()..=high.as_str())
            .map_err(|error| error.to_string())?;
        for entry in range.rev() {
            if rows.len() >= limit {
                break;
            }
            let (key, value) = entry.map_err(|error| error.to_string())?;
            let key = key.value();
            if !key.starts_with(low.as_str()) {
                continue;
            }
            rows.push((key[strip..].to_string(), value.value().to_vec()));
        }
        Ok(rows)
    }

    /// Append one commit whose facts and payload come from `build`, which sees
    /// the current head and a reader of earlier payloads INSIDE the write
    /// transaction, so the head it extends cannot move before the append. The
    /// commit row, the payload row, the batch index row and the head advance
    /// are one registry transaction. A builder refusal writes nothing.
    pub fn append_with<F>(
        &self,
        branch: &BranchRef,
        caller_tenant: &str,
        batch_id: &str,
        build: F,
    ) -> Result<AppendedCommit, AppendError>
    where
        F: FnOnce(&str, PayloadReader<'_>, HistoryReader<'_>) -> Result<CommitPlan, String>,
    {
        let key = branch.registry_key();
        let mut refused: Option<BranchMutationRefusal> = None;
        let mut rejected: Option<String> = None;
        let mut appended: Option<AppendedCommit> = None;
        let mut build = Some(build);
        let outcome = self.durable.maintain("branch_commit", |owner| {
            let mut table = owner
                .open_table(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)?;
            let existing = table
                .get(key.as_str())
                .map_err(|error| error.to_string())?
                .map(|value| decode(value.value()))
                .transpose()?;
            let Some(mut row) = existing else {
                refused = Some(BranchMutationRefusal::BranchUnknown);
                return Err("BRANCH_UNKNOWN".to_string());
            };
            if let Some(refusal) = branch_refusal(&row, caller_tenant) {
                refused = Some(refusal.clone());
                return Err(refusal.code().as_str().to_string());
            }
            let batch_key = batch_row_key(branch, batch_id);
            let prior = table
                .get(batch_key.as_str())
                .map_err(|error| error.to_string())?
                .map(|value| value.value().to_vec());
            if let Some(id) = prior {
                let id = String::from_utf8(id).map_err(|error| error.to_string())?;
                let bytes = table
                    .get(commit_row_key(branch, &id).as_str())
                    .map_err(|error| error.to_string())?
                    .map(|value| value.value().to_vec())
                    .ok_or_else(|| "branch batch index names a missing commit".to_string())?;
                let commit = decode_commit(&bytes)?;
                appended = Some(AppendedCommit {
                    commit,
                    replayed: true,
                });
                return Ok(());
            }
            let Some(build) = build.take() else {
                return Err("branch commit builder already consumed".to_string());
            };
            let plan = {
                let reader = |commit_id: &str| -> Result<Option<Vec<u8>>, String> {
                    table
                        .get(payload_row_key(branch, commit_id).as_str())
                        .map_err(|error| error.to_string())
                        .map(|found| found.map(|value| value.value().to_vec()))
                };
                let history = |relative: &str| -> Result<Option<Vec<u8>>, String> {
                    table
                        .get(history_row_key(branch, relative).as_str())
                        .map_err(|error| error.to_string())
                        .map(|found| found.map(|value| value.value().to_vec()))
                };
                match build(&row.head_commit, &reader, &history) {
                    Ok(plan) => plan,
                    Err(text) => {
                        rejected = Some(text.clone());
                        return Err(text);
                    }
                }
            };
            let parent_generation = table
                .get(commit_row_key(branch, &row.head_commit).as_str())
                .map_err(|error| error.to_string())?
                .map(|value| decode_commit(value.value()))
                .transpose()?
                .map_or(0, |parent| parent.generation);
            let commit = BranchCommit::single_parent_commit(
                branch_commit_id(branch, &row.head_commit, batch_id, &plan.manifest_digest),
                branch.name.clone(),
                row.head_commit.clone(),
                plan.engine_version,
                plan.manifest_digest.clone(),
                plan.actor.clone(),
                plan.created_at_ms,
            )
            .with_generation(parent_generation + 1);
            let commit_bytes =
                rmp_serde::to_vec_named(&commit).map_err(|error| error.to_string())?;
            table
                .insert(
                    commit_row_key(branch, &commit.id).as_str(),
                    commit_bytes.as_slice(),
                )
                .map_err(|error| error.to_string())?;
            if let Some(payload) = &plan.payload {
                table
                    .insert(
                        payload_row_key(branch, &commit.id).as_str(),
                        payload.as_slice(),
                    )
                    .map_err(|error| error.to_string())?;
            }
            if let Some(checkpoint) = &plan.checkpoint {
                table
                    .insert(
                        checkpoint_row_key(branch, &commit.id).as_str(),
                        checkpoint.as_slice(),
                    )
                    .map_err(|error| error.to_string())?;
            }
            for (relative, value) in &plan.history_rows {
                table
                    .insert(history_row_key(branch, relative).as_str(), value.as_slice())
                    .map_err(|error| error.to_string())?;
            }
            table
                .insert(batch_key.as_str(), commit.id.as_bytes())
                .map_err(|error| error.to_string())?;
            row.head_commit = commit.id.clone();
            let row_bytes = encode(&row)?;
            table
                .insert(key.as_str(), row_bytes.as_slice())
                .map_err(|error| error.to_string())?;
            appended = Some(AppendedCommit {
                commit,
                replayed: false,
            });
            Ok(())
        });
        match (outcome, refused, rejected, appended) {
            (Ok(()), _, _, Some(done)) => Ok(done),
            (_, Some(refusal), _, _) => Err(AppendError::Branch(BranchCreateError::Refused(
                refusal.code(),
            ))),
            (_, None, Some(text), _) => Err(AppendError::Rejected(text)),
            (Ok(()), None, None, None) => Err(AppendError::Branch(BranchCreateError::Store(
                "branch commit was not applied".to_string(),
            ))),
            (Err(error), None, None, _) => {
                Err(AppendError::Branch(BranchCreateError::Store(error)))
            }
        }
    }
}

/// The registry is a bundled durable store: a backup copies the owner file
/// through its recovery seam, so a restore comes up with every branch, the
/// way the Agent Library owner file is carried.
impl medulla_server_api::api::persistence::BundledStoreSource for BranchRegistry {
    fn file_name(&self) -> &'static str {
        BRANCH_REGISTRY_FILE
    }

    fn copy_into(&self, destination: &Path) -> Result<u64, String> {
        let rows = {
            let read = self.durable.read()?;
            read.open_owner_table(
                medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY,
            )?
            .len()
            .map_err(|error| error.to_string())?
        };
        let counts = medulla_storage::backup_recovery_store(self.durable.kernel(), destination)?;
        Ok(rows.saturating_add(counts.batches))
    }

    fn is_durable(&self) -> bool {
        true
    }
}

/// Open (once) the shared branch registry handle `ServerState` retains, under
/// the configured persist directory. Every caller (the served `CreateBranch`,
/// the backup) shares this one handle: redb's per-file lock admits one opener.
pub fn shared_branch_registry(
    state: &medulla_server_api::state::ServerState,
) -> Result<Arc<BranchRegistry>, String> {
    let mut guard = state.branch_registry.lock();
    if let Some(registry) = guard
        .as_ref()
        .and_then(|handle| Arc::clone(handle).downcast::<BranchRegistry>().ok())
    {
        return Ok(registry);
    }
    let persist_dir = state
        .persist_dir
        .as_deref()
        .ok_or_else(|| "branch registry requires a configured persist directory".to_string())?;
    let registry = Arc::new(BranchRegistry::open(persist_dir)?);
    *guard = Some(Arc::clone(&registry) as medulla_server_api::state::ErasedHandle);
    Ok(registry)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn branch(name: &str) -> Branch {
        Branch {
            tenant: "t".into(),
            graph: "g".into(),
            name: name.into(),
            base_version: 3,
            head_commit: "v3".into(),
            created_by: "agent".into(),
            created_at: 1,
            deleted: false,
        }
    }

    fn input(batch: &str, version: u64) -> BranchCommitInput {
        BranchCommitInput {
            batch_id: batch.into(),
            engine_version: version,
            manifest_digest: format!("m-{batch}"),
            actor: "agent".into(),
            created_at_ms: 5,
            payload: Some(batch.as_bytes().to_vec()),
        }
    }

    // spec: MEDULLA-BRANCH-MERGE-R002
    #[test]
    fn commits_chain_by_one_parent_and_replay_returns_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let registry = BranchRegistry::open(dir.path().to_str().unwrap()).unwrap();
        let reference = BranchRef {
            tenant: "t".into(),
            graph: "g".into(),
            name: "f1".into(),
        };
        registry.create(&branch("f1")).unwrap();
        let first = registry
            .append_commit(&reference, "t", &input("b1", 1))
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(first.commit.parents, vec!["v3".to_string()]);
        let second = registry
            .append_commit(&reference, "t", &input("b2", 2))
            .unwrap();
        assert_eq!(second.commit.parents, vec![first.commit.id.clone()]);
        let replay = registry
            .append_commit(&reference, "t", &input("b1", 1))
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.commit, first.commit);
        assert_eq!(
            registry.get(&reference).unwrap().unwrap().head_commit,
            second.commit.id
        );
        let chain = registry.chain(&reference).unwrap();
        assert_eq!(
            chain.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
            vec![second.commit.id, first.commit.id]
        );
        assert_eq!(
            registry.commit_for_batch(&reference, "b1").unwrap(),
            Some(replay.commit)
        );
    }

    // spec: MEDULLA-BRANCH-MERGE-R002
    #[test]
    fn unknown_deleted_and_foreign_tenant_branches_refuse_and_write_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let registry = BranchRegistry::open(dir.path().to_str().unwrap()).unwrap();
        let reference = |name: &str| BranchRef {
            tenant: "t".into(),
            graph: "g".into(),
            name: name.into(),
        };
        assert_eq!(
            registry.append_commit(&reference("none"), "t", &input("b", 1)),
            Err(BranchCreateError::Refused(ServerErrorCode::BranchUnknown))
        );
        registry.create(&branch("live")).unwrap();
        assert_eq!(
            registry.append_commit(&reference("live"), "other", &input("b", 1)),
            Err(BranchCreateError::Refused(
                ServerErrorCode::BranchTenantDenied
            ))
        );
        let mut gone = branch("gone");
        gone.deleted = true;
        registry.create(&gone).unwrap();
        assert_eq!(
            registry.append_commit(&reference("gone"), "t", &input("b", 1)),
            Err(BranchCreateError::Refused(ServerErrorCode::BranchDeleted))
        );
        assert!(registry.chain(&reference("live")).unwrap().is_empty());
        assert_eq!(
            registry
                .get(&reference("live"))
                .unwrap()
                .unwrap()
                .head_commit,
            "v3"
        );
        assert_eq!(
            registry.resolve_live(&reference("gone"), "t").unwrap(),
            Err(BranchMutationRefusal::BranchDeleted)
        );
    }

    // spec: MEDULLA-BRANCH-MERGE-R001
    #[test]
    fn create_reads_back_and_refuses_a_duplicate_after_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let persist = dir.path().to_str().unwrap();
        let reference = BranchRef {
            tenant: "t".into(),
            graph: "g".into(),
            name: "f1".into(),
        };
        {
            let registry = BranchRegistry::open(persist).unwrap();
            assert_eq!(registry.get(&reference).unwrap(), None);
            registry.create(&branch("f1")).unwrap();
        }
        let registry = BranchRegistry::open(persist).unwrap();
        assert_eq!(registry.get(&reference).unwrap(), Some(branch("f1")));
        let mut changed = branch("f1");
        changed.base_version = 9;
        assert_eq!(
            registry.create(&changed),
            Err(BranchCreateError::Refused(ServerErrorCode::BranchExists))
        );
        assert_eq!(registry.get(&reference).unwrap(), Some(branch("f1")));
    }

    // spec: MEDULLA-SCM-R007
    #[test]
    fn path_grants_are_scoped_to_tenant_repo_and_principal_and_a_dead_grant_is_an_explicit_deny() {
        let dir = tempfile::tempdir().unwrap();
        let registry = BranchRegistry::open(dir.path().to_str().unwrap()).unwrap();
        let grant =
            |repo: &str, principal: &str, prefix: &str, read: bool, write: bool| PathGrant {
                repo: repo.into(),
                principal: principal.into(),
                prefix: prefix.into(),
                read,
                write,
            };
        registry
            .set_path_grant("t", &grant("r", "alice", "src", true, true))
            .unwrap();
        registry
            .set_path_grant("t", &grant("r", "alice", "src/secret", false, true))
            .unwrap();
        registry
            .set_path_grant("t", &grant("r", "bob", "", true, false))
            .unwrap();
        registry
            .set_path_grant("t", &grant("other", "alice", "", true, true))
            .unwrap();
        registry
            .set_path_grant("u", &grant("r", "alice", "", true, true))
            .unwrap();
        let alice = registry.path_grants("t", "r", "alice").unwrap();
        assert_eq!(alice.len(), 2);
        assert!(alice
            .iter()
            .all(|g| g.principal == "alice" && g.repo == "r"));
        assert_eq!(registry.path_grants("t", "r", "bob").unwrap().len(), 1);
        assert!(registry.path_grants("t", "r", "carol").unwrap().is_empty());
        // A grant with both bits false replaces the row as an explicit deny; it is not deleted.
        registry
            .set_path_grant("t", &grant("r", "alice", "src/secret", false, false))
            .unwrap();
        let alice = registry.path_grants("t", "r", "alice").unwrap();
        assert_eq!(
            alice.iter().map(|g| g.prefix.as_str()).collect::<Vec<_>>(),
            ["src", "src/secret"]
        );
        let deny = alice.iter().find(|g| g.prefix == "src/secret").unwrap();
        assert!(!deny.read && !deny.write);
    }

    // spec: MEDULLA-SCM-R007
    #[test]
    fn both_false_grant_is_stored_as_deny() {
        let dir = tempfile::tempdir().unwrap();
        let persist = dir.path().to_str().unwrap();
        let deny = PathGrant {
            repo: "r".into(),
            principal: "alice".into(),
            prefix: "".into(),
            read: false,
            write: false,
        };
        {
            let registry = BranchRegistry::open(persist).unwrap();
            // The first write of a both-bits-false row on a fresh registry
            // stores it as an explicit deny, whatever the bits.
            registry.set_path_grant("t", &deny).unwrap();
            let grants = registry.path_grants("t", "r", "alice").unwrap();
            assert_eq!(grants.len(), 1);
            assert_eq!(grants[0], deny);
        }
        // The deny survives a reopen: it is a stored row, never an absent one.
        let registry = BranchRegistry::open(persist).unwrap();
        assert_eq!(
            registry.path_grants("t", "r", "alice").unwrap(),
            vec![deny.clone()]
        );
        // A second write on the same key replaces the row: the principal still
        // has exactly one grant, and the deny was replaceable, not deleted.
        let widened = PathGrant {
            read: true,
            ..deny.clone()
        };
        registry.set_path_grant("t", &widened).unwrap();
        let grants = registry.path_grants("t", "r", "alice").unwrap();
        assert_eq!(grants.len(), 1);
        assert_eq!(grants[0], widened);
    }

    // spec: MEDULLA-SCM-R007.1
    #[test]
    fn principal_path_grants_span_repositories_inside_one_tenant_only() {
        let dir = tempfile::tempdir().unwrap();
        let registry = BranchRegistry::open(dir.path().to_str().unwrap()).unwrap();
        let grant =
            |repo: &str, principal: &str, prefix: &str, read: bool, write: bool| PathGrant {
                repo: repo.into(),
                principal: principal.into(),
                prefix: prefix.into(),
                read,
                write,
            };
        for (tenant, row) in [
            ("t", grant("r", "alice", "src", true, true)),
            ("t", grant("other", "alice", "", true, false)),
            ("t", grant("r", "bob", "", true, false)),
            ("t2", grant("r", "alice", "", true, true)),
            ("t/x", grant("r", "alice", "", true, true)),
        ] {
            registry.set_path_grant(tenant, &row).unwrap();
        }
        let all = registry.principal_path_grants("t", "alice", None).unwrap();
        let repos: Vec<&str> = all.iter().map(|g| g.repo.as_str()).collect();
        assert_eq!(repos, ["other", "r"]);
        assert!(all.iter().all(|g| g.principal == "alice"));
        let one = registry
            .principal_path_grants("t", "alice", Some("r"))
            .unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].prefix, "src");
        // An absent principal, an absent repository and a foreign tenant all read empty.
        assert!(registry
            .principal_path_grants("t", "carol", None)
            .unwrap()
            .is_empty());
        assert!(registry
            .principal_path_grants("t", "alice", Some("none"))
            .unwrap()
            .is_empty());
        assert!(registry
            .principal_path_grants("t3", "alice", None)
            .unwrap()
            .is_empty());
        // A grant with both bits false is an explicit deny and lists with both bits false.
        registry
            .set_path_grant("t", &grant("r", "alice", "src", false, false))
            .unwrap();
        let after = registry.principal_path_grants("t", "alice", None).unwrap();
        assert_eq!(after.len(), 2);
        let denied = after.iter().find(|g| g.repo == "r").unwrap();
        assert!(!denied.read && !denied.write);
    }

    // spec: MEDULLA-SCM-R851
    #[test]
    fn live_branches_of_one_graph_exclude_deleted_and_foreign_rows() {
        let dir = tempfile::tempdir().unwrap();
        let registry = BranchRegistry::open(dir.path().to_str().unwrap()).unwrap();
        let named = |tenant: &str, graph: &str, name: &str, deleted: bool| Branch {
            tenant: tenant.into(),
            graph: graph.into(),
            name: name.into(),
            deleted,
            ..branch(name)
        };
        for row in [
            named("t", "g", "b2", false),
            named("t", "g", "b1", false),
            named("t", "g", "gone", true),
            named("t", "g2", "other", false),
            named("t2", "g", "foreign", false),
        ] {
            registry.create(&row).unwrap();
        }
        let live = registry.live_branches_of("t", "g").unwrap();
        assert_eq!(
            live.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
            ["b1", "b2"]
        );
        assert!(registry.live_branches_of("t", "none").unwrap().is_empty());
    }
}
