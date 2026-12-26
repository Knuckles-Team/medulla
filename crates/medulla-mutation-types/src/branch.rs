//! Typed branch model (MEDULLA-BRANCH-MERGE-R001).
//!
//! A branch is one registry row in the branch registry owner file. It names a
//! base engine version of one graph and copies no graph data. The name rule and
//! the reserved names are decided here, before any registry write.

use serde::{Deserialize, Serialize};

use medulla_method_contract::contract::ServerErrorCode;

/// The reserved trunk name.
pub const RESERVED_BRANCH_NAME: &str = "main";
/// The reserved engine-owned name prefix.
pub const RESERVED_BRANCH_PREFIX: &str = "eg/";
/// Longest branch name, in bytes (`[a-z0-9][a-z0-9._/-]{0,127}`).
pub const MAX_BRANCH_NAME_BYTES: usize = 128;

/// One branch registry row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Branch {
    pub tenant: String,
    pub graph: String,
    pub name: String,
    /// The graph engine version the branch starts from.
    pub base_version: u64,
    /// The commit at the branch head; at creation, the base commit.
    pub head_commit: String,
    pub created_by: String,
    pub created_at: u64,
    pub deleted: bool,
}

/// The identity of one branch.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BranchRef {
    pub tenant: String,
    pub graph: String,
    pub name: String,
}

impl BranchRef {
    /// The registry row key: length-prefixed parts, so no part can forge another.
    pub fn registry_key(&self) -> String {
        [&self.tenant, &self.graph, &self.name]
            .iter()
            .map(|part| format!("{}:{part}", part.len()))
            .collect::<Vec<_>>()
            .join("/")
    }
}

fn is_lead_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit()
}

fn is_tail_byte(byte: u8) -> bool {
    is_lead_byte(byte) || matches!(byte, b'.' | b'_' | b'/' | b'-')
}

/// Check a branch name against the name rule, then the reserved names.
pub fn validate_branch_name(name: &str) -> Result<(), ServerErrorCode> {
    let bytes = name.as_bytes();
    let shaped = bytes.len() <= MAX_BRANCH_NAME_BYTES
        && bytes.first().is_some_and(|first| is_lead_byte(*first))
        && bytes.iter().all(|byte| is_tail_byte(*byte));
    if !shaped {
        return Err(ServerErrorCode::BranchNameInvalid);
    }
    if name == RESERVED_BRANCH_NAME || name.starts_with(RESERVED_BRANCH_PREFIX) {
        return Err(ServerErrorCode::BranchNameReserved);
    }
    Ok(())
}

/// The single commit chain appends: one branch-scoped mutation's durable record.
///
/// MEDULLA-BRANCH-MERGE-R002.1 — branch writes stay invisible to the trunk and
/// sibling branches until merge. A source changeset (MEDULLA-SCM-R002) is the
/// payload of the branch commit that carries it. The idempotency key of the
/// batch that produced this commit is scoped
/// `(tenant, graph, branch, idempotency_key)` — MEDULLA-DURABLE-KERNEL-R019.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BranchCommit {
    pub id: String,
    pub branch: String,
    /// Prior heads this commit descends from; every plain branch commit
    /// carries exactly one, the prior head (`ref` semantics).
    pub parents: Vec<String>,
    pub engine_version: u64,
    pub manifest_digest: String,
    pub actor: String,
    pub created_at_ms: u64,
    /// Chain depth on the commit DAG (MEDULLA-BRANCH-MERGE-R003): the highest
    /// parent generation plus one; the first commit after a base pointer is 1.
    /// The merge base is chosen by this number.
    #[serde(default)]
    pub generation: u64,
}

/// Typed refusals the branch-mutation path refuses before any graph change.
///
/// Nothing on this list accounts against graph state: an unknown, deleted, or
/// foreign-tenant branch refuses resolution before the batch compiles.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum BranchMutationRefusal {
    BranchUnknown,
    BranchDeleted,
    BranchTenantDenied,
}

impl BranchMutationRefusal {
    /// The wire code of this refusal.
    pub fn code(&self) -> ServerErrorCode {
        match self {
            Self::BranchUnknown => ServerErrorCode::BranchUnknown,
            Self::BranchDeleted => ServerErrorCode::BranchDeleted,
            Self::BranchTenantDenied => ServerErrorCode::BranchTenantDenied,
        }
    }
}

/// The receipt of one served branch-scoped mutation (MEDULLA-BRANCH-MERGE-R002).
///
/// `branch_head` is the id of the appended commit, equal to `commit.id`. A
/// replay under the same idempotency key returns the original receipt with
/// `replayed` set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BranchWriteReceipt {
    pub branch_head: String,
    pub commit: BranchCommit,
    /// The graph the branch's own writes live in; `main` is another graph.
    pub target_graph: String,
    pub replayed: bool,
}

/// The graph a branch's writes commit to (MEDULLA-BRANCH-MERGE-R002).
///
/// A pure function of the branch identity: the base graph name plus a short
/// digest of the length-prefixed registry key, so no two branches share a
/// target and none can collide with `main` (which is the base graph itself).
pub fn branch_target_graph(branch: &BranchRef) -> String {
    use sha2::{Digest, Sha256};
    let digest = hex::encode(Sha256::digest(branch.registry_key().as_bytes()));
    format!(
        "{}{BRANCH_TARGET_SEPARATOR}{}",
        branch.graph,
        &digest[..BRANCH_TARGET_DIGEST_CHARS]
    )
}

/// The separator [`branch_target_graph`] puts between the base graph and the digest.
const BRANCH_TARGET_SEPARATOR: &str = "~branch~";
/// The hex characters of the digest a branch target graph name ends with.
const BRANCH_TARGET_DIGEST_CHARS: usize = 16;

/// The base graph of a branch target graph name, the inverse of
/// [`branch_target_graph`]: `Some(base)` exactly when `target` is
/// `{base}~branch~{16 lowercase hex}` with a non-empty base, otherwise `None`.
/// A branch belongs to its base graph, so its write authority is the base's.
pub fn branch_base_graph(target: &str) -> Option<&str> {
    let (base, digest) = target.rsplit_once(BRANCH_TARGET_SEPARATOR)?;
    let well_formed = !base.is_empty()
        && digest.len() == BRANCH_TARGET_DIGEST_CHARS
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    well_formed.then_some(base)
}

/// The id of one branch commit: the SHA-256 of the branch key, the prior head,
/// the batch id and the manifest digest, each length-prefixed.
pub fn branch_commit_id(
    branch: &BranchRef,
    parent: &str,
    batch_id: &str,
    manifest_digest: &str,
) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for part in [
        branch.registry_key().as_str(),
        parent,
        batch_id,
        manifest_digest,
    ] {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    hex::encode(hasher.finalize())
}

impl BranchCommit {
    /// A plain branch commit carries exactly ONE parent, the prior head. Merge
    /// commits gain their second parent at publication (R007), by replacing the
    /// single-parent record — never by sneaking a second chain in here.
    pub fn single_parent_commit(
        id: impl Into<String>,
        branch: impl Into<String>,
        parent: impl Into<String>,
        engine_version: u64,
        manifest_digest: impl Into<String>,
        actor: impl Into<String>,
        created_at_ms: u64,
    ) -> Self {
        BranchCommit {
            id: id.into(),
            branch: branch.into(),
            parents: vec![parent.into()],
            engine_version,
            manifest_digest: manifest_digest.into(),
            actor: actor.into(),
            created_at_ms,
            generation: 1,
        }
    }

    /// The same commit at an explicit DAG generation (MEDULLA-BRANCH-MERGE-R003).
    pub fn with_generation(mut self, generation: u64) -> Self {
        self.generation = generation;
        self
    }
}

/// One head over the commit DAG: the commit id plus its chain depth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub id: String,
    pub generation: u64,
}

/// The closed set of merge outcomes (MEDULLA-BRANCH-MERGE-R003).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum MergeOutcome {
    /// `up_to_date`: the source head is an ancestor of the target head.
    UpToDate,
    /// `fast_forward`: the target head is an ancestor of the source head.
    FastForward,
    /// `merged`: both heads moved; three-way merge (R004/R005) then runs.
    Merged,
    /// `conflict`: the three-way merge produced conflicts that stayed open.
    Conflict,
}

impl MergeOutcome {
    /// The wire spelling is the snake_case name itself.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UpToDate => "up_to_date",
            Self::FastForward => "fast_forward",
            Self::Merged => "merged",
            Self::Conflict => "conflict",
        }
    }
}

/// The receipt of one served `BranchMerge` (MEDULLA-BRANCH-MERGE-R003).
///
/// `up_to_date` writes nothing and names no merged parent. `fast_forward`
/// moves the target to the source head and names the source head as the
/// merged parent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BranchMergeReceipt {
    pub outcome: MergeOutcome,
    /// The common ancestor the outcome was classified against.
    pub merge_base: String,
    /// The source head the merge read.
    pub source_head: String,
    /// The target head after the merge.
    pub target_head: String,
    /// The source head when the merge moved the target; `None` when nothing was written.
    pub merged_parent: Option<String>,
    /// The two-parent merge commit a three-way publication wrote
    /// (MEDULLA-BRANCH-MERGE-R007): commit id, manifest digest, parents
    /// (target head first, source head second), actor and creation time. `None`
    /// for `up_to_date` and `fast_forward`, which write no commit.
    #[serde(default)]
    pub commit: Option<BranchCommit>,
    /// Every conflict the three-way merge recorded (MEDULLA-BRANCH-MERGE-R005);
    /// empty when the merge had none.
    #[serde(default)]
    pub conflicts: Vec<ConflictRecord>,
    /// Whether this receipt is the original one returned again for a replayed
    /// `(source_head, target_head, merge_base)` key.
    #[serde(default)]
    pub replayed: bool,
}

/// The property names a conflict candidate's provenance is read from
/// (MEDULLA-BRANCH-MERGE-R005). `source_reliability` and `confidence` are
/// decimal text in `[0, 1]`; `valid_from`, `tx_from` and the optional
/// `valid_until` are decimal `u64` milliseconds; `evidence_refs` is a JSON
/// array of strings, empty when absent.
pub struct ConflictProvenanceKeys {
    pub source_reliability: &'static str,
    pub confidence: &'static str,
    pub valid_from: &'static str,
    pub valid_until: &'static str,
    pub tx_from: &'static str,
    pub evidence_refs: &'static str,
}

/// The names of [`ConflictProvenanceKeys`] on the graph's bitemporal stamps.
pub const CONFLICT_PROVENANCE_KEYS: ConflictProvenanceKeys = ConflictProvenanceKeys {
    source_reliability: "source_reliability",
    confidence: "confidence",
    valid_from: "valid_from",
    valid_until: "valid_until",
    tx_from: "tx_from",
    evidence_refs: "evidence_refs",
};

/// Which candidate of a conflict won.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ConflictSide {
    /// Candidate A: the target's version.
    A,
    /// Candidate B: the source's version.
    B,
}

/// How one conflict ended. Fixed when the record is built: a later merge
/// builds a new record and never edits an old one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ConflictOutcome {
    /// Unresolved: the entity stays unmerged and the code says why.
    Open { code: String },
    /// Resolved from evidence under the pinned policy.
    Resolved {
        winner: ConflictSide,
        decision_id: String,
    },
}

/// One entity changed on both sides of a merge (MEDULLA-BRANCH-MERGE-R005).
/// Both candidates keep their raw property maps, so both evidence sets are
/// kept; a resolved record keeps the contradiction link to the loser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ConflictRecord {
    pub entity: String,
    /// The target's version of the entity (empty when it is deleted there).
    pub candidate_a: std::collections::BTreeMap<String, String>,
    /// The source's version of the entity (empty when it is deleted there).
    pub candidate_b: std::collections::BTreeMap<String, String>,
    pub outcome: ConflictOutcome,
    /// The pinned policy's digest; `None` for the engine default policy.
    pub policy_digest: Option<String>,
}

/// One change a three-way merge publication applies to the target
/// (MEDULLA-BRANCH-MERGE-R007). The properties are the raw MessagePack bytes of
/// the version the merge settled on; `None` is a deletion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(tag = "entity", rename_all = "snake_case")]
pub enum MergeChange {
    /// A node, by node id.
    Node {
        id: String,
        properties_msgpack: Option<Vec<u8>>,
        /// What the source branch says of the node, when it does not hold the whole row.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part_msgpack: Option<Vec<u8>>,
    },
    /// An edge, by its endpoints and its relation.
    Edge {
        source: String,
        target: String,
        relation_type: String,
        properties_msgpack: Option<Vec<u8>>,
    },
}

/// The record a merge commit carries as its payload (MEDULLA-BRANCH-MERGE-R007):
/// the explicit changes that turn the target head into the merged state, the
/// conflict records of R005 and the facts of the replay key. The state of the
/// target at the merge commit is the fold of this payload onto the target chain
/// (MEDULLA-BRANCH-MERGE-R006), so the engine keeps no second copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct MergePublication {
    pub merge_base: String,
    pub source_head: String,
    pub target_head: String,
    pub changes: Vec<MergeChange>,
    pub conflicts: Vec<ConflictRecord>,
}

/// The replay key of one merge: `(source_head, target_head, merge_base)`.
pub fn merge_replay_key(source_head: &str, target_head: &str, merge_base: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for part in [source_head, target_head, merge_base] {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    format!("merge:{}", hex::encode(hasher.finalize()))
}

/// MEDULLA-BRANCH-MERGE-R003 — the merge base is the common ancestor on the
/// commit DAG chosen by the *highest* generation number; ties go to the
/// lexicographically smallest commit id. Never an implicit base.
pub fn merge_base(
    commits: &[(String, u64, Vec<String>)],
    source: &Head,
    target: &Head,
) -> Option<(String, u64)> {
    let ancestors = |head: &Head| -> std::collections::BTreeMap<String, u64> {
        let mut map = std::collections::BTreeMap::new();
        let mut stack = vec![(head.id.clone(), head.generation)];
        while let Some((id, gen)) = stack.pop() {
            if map.insert(id.clone(), gen).is_some() {
                continue;
            }
            if let Some((_, _, parents)) = commits.iter().find(|(cid, _, _)| *cid == id) {
                stack.extend(parents.iter().map(|parent| {
                    let gen = commits
                        .iter()
                        .find(|(cid, _, _)| *cid == *parent)
                        .map(|(_, g, _)| *g)
                        .unwrap_or(0);
                    (parent.clone(), gen)
                }));
            }
        }
        map
    };
    let source_anc = ancestors(source);
    let target_anc = ancestors(target);
    let mut best: Option<(String, u64)> = None;
    for (id, gen) in &source_anc {
        if !target_anc.contains_key(id) {
            continue;
        }
        best = match best {
            Some((ref id0, gen0))
                if gen0 > *gen || (gen0 == *gen && id0.as_str() <= id.as_str()) =>
            {
                best
            }
            _ => Some((id.clone(), *gen)),
        };
    }
    best
}

/// MEDULLA-BRANCH-MERGE-R003 — classify the outcome between one-writer
/// topologies: `up_to_date`, `fast_forward`, or (for diverged heads) `merged`.
/// `None` means no common ancestor: `BRANCH_NO_COMMON_ANCESTOR`, never implicit.
pub fn classify(source: &Head, target: &Head, base: Option<(String, u64)>) -> Option<MergeOutcome> {
    if source.id == target.id {
        return Some(MergeOutcome::UpToDate);
    }
    match base {
        Some((base, _gen)) if base == source.id => Some(MergeOutcome::UpToDate),
        Some((base, _gen)) if base == target.id => Some(MergeOutcome::FastForward),
        Some((_, _)) => Some(MergeOutcome::Merged),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-BRANCH-MERGE-R001
    #[test]
    fn branch_name_rule_cases() {
        let long = "a".repeat(MAX_BRANCH_NAME_BYTES + 1);
        let cases: &[(&str, Result<(), ServerErrorCode>)] = &[
            ("feature/x-1.2_b", Ok(())),
            ("0abc", Ok(())),
            ("", Err(ServerErrorCode::BranchNameInvalid)),
            ("-lead", Err(ServerErrorCode::BranchNameInvalid)),
            ("Upper", Err(ServerErrorCode::BranchNameInvalid)),
            ("sp ace", Err(ServerErrorCode::BranchNameInvalid)),
            (long.as_str(), Err(ServerErrorCode::BranchNameInvalid)),
            ("main", Err(ServerErrorCode::BranchNameReserved)),
            ("eg/internal", Err(ServerErrorCode::BranchNameReserved)),
            ("mainline", Ok(())),
        ];
        for (name, expected) in cases {
            assert_eq!(&validate_branch_name(name), expected, "{name}");
        }
    }

    #[test]
    fn registry_key_parts_cannot_collide() {
        let a = BranchRef {
            tenant: "t/1".into(),
            graph: "g".into(),
            name: "b".into(),
        };
        let b = BranchRef {
            tenant: "t".into(),
            graph: "1/g".into(),
            name: "b".into(),
        };
        assert_ne!(a.registry_key(), b.registry_key());
    }

    // spec: MEDULLA-BRANCH-MERGE-R002.1
    #[test]
    fn branch_commit_appends_one_parent_and_round_trips() {
        let prior_head = "c0ffee0000000000000000000000000000000000".to_owned();
        let commit = BranchCommit::single_parent_commit(
            "aabbcc0000000000000000000000000000000000",
            "feature/eg-style-fixes",
            prior_head.clone(),
            42,
            "sha256:manifest",
            "agent:medulla-expert",
            1_762_279_040_000,
        );
        assert_eq!(commit.parents, vec![prior_head.clone()]);
        assert_eq!(commit.branch, "feature/eg-style-fixes");
        assert_eq!(commit.engine_version, 42);

        let encoded = serde_json::to_string(&commit).expect("commit encodes");
        let decoded: BranchCommit = serde_json::from_str(&encoded).expect("commit decodes");
        assert_eq!(decoded, commit);
    }

    // spec: MEDULLA-BRANCH-MERGE-R002.1
    #[test]
    fn refusal_set_and_default_branch_are_closed() {
        for refusal in [
            BranchMutationRefusal::BranchUnknown,
            BranchMutationRefusal::BranchDeleted,
            BranchMutationRefusal::BranchTenantDenied,
        ] {
            let encoded = serde_json::to_string(&refusal).expect("refusal encodes");
            assert_eq!(
                serde_json::from_str::<BranchMutationRefusal>(&encoded).expect("refusal decodes"),
                refusal
            );
        }
        assert_eq!(RESERVED_BRANCH_NAME, "main");
    }

    // spec: MEDULLA-BRANCH-MERGE-R002
    #[test]
    fn branch_target_is_distinct_per_branch_and_never_main() {
        let branch = |name: &str| BranchRef {
            tenant: "t".into(),
            graph: "g".into(),
            name: name.into(),
        };
        let a = branch_target_graph(&branch("a"));
        let b = branch_target_graph(&branch("b"));
        assert_ne!(a, b);
        assert_ne!(a, "g");
        assert!(a.starts_with("g~branch~"));
        assert_eq!(branch_base_graph(&a), Some("g"));
        assert_eq!(a, branch_target_graph(&branch("a")));
    }

    // spec: MEDULLA-BRANCH-MERGE-R002
    #[test]
    fn commit_id_binds_every_part_and_refusals_map_to_codes() {
        let branch = BranchRef {
            tenant: "t".into(),
            graph: "g".into(),
            name: "a".into(),
        };
        let base = branch_commit_id(&branch, "p", "batch", "m");
        assert_eq!(base.len(), 64);
        assert_ne!(base, branch_commit_id(&branch, "q", "batch", "m"));
        assert_ne!(base, branch_commit_id(&branch, "p", "other", "m"));
        assert_ne!(base, branch_commit_id(&branch, "p", "batch", "n"));
        assert_ne!(
            branch_commit_id(&branch, "ab", "c", "m"),
            branch_commit_id(&branch, "a", "bc", "m")
        );
        assert_eq!(
            BranchMutationRefusal::BranchUnknown.code().as_str(),
            "BRANCH_UNKNOWN"
        );
        assert_eq!(
            BranchMutationRefusal::BranchDeleted.code().as_str(),
            "BRANCH_DELETED"
        );
        assert_eq!(
            BranchMutationRefusal::BranchTenantDenied.code().as_str(),
            "BRANCH_TENANT_DENIED"
        );
    }

    // spec: MEDULLA-BRANCH-MERGE-R003
    #[test]
    fn merge_outcomes_up_to_date_and_fast_forward() {
        // Linear chain: source-head ancestor of target = up_to_date; reverse = fast_forward.
        let chain = vec![
            ("b1".to_string(), 1u64, vec!["b0".to_string()]),
            ("b2".to_string(), 2u64, vec!["b1".to_string()]),
            ("b3".to_string(), 3u64, vec!["b2".to_string()]),
        ];
        let b2 = Head {
            id: "b2".into(),
            generation: 2,
        };
        let b3 = Head {
            id: "b3".into(),
            generation: 3,
        };
        assert_eq!(
            classify(&b2, &b3, merge_base(&chain, &b2, &b3)),
            Some(MergeOutcome::UpToDate)
        );
        assert_eq!(
            classify(&b3, &b2, merge_base(&chain, &b3, &b2)),
            Some(MergeOutcome::FastForward)
        );
        // Equal heads publish nothing.
        assert_eq!(classify(&b3, &b3, None), Some(MergeOutcome::UpToDate));

        // Diamond: merge base is the shared root `p`; diverged heads classify merged.
        let diamond = vec![
            ("p".to_string(), 1u64, vec!["r".to_string()]),
            ("s".to_string(), 2u64, vec!["p".to_string()]),
            ("t".to_string(), 2u64, vec!["p".to_string()]),
            (
                "m".to_string(),
                3u64,
                vec!["s".to_string(), "t".to_string()],
            ),
        ];
        let s = Head {
            id: "s".into(),
            generation: 2,
        };
        let t = Head {
            id: "t".into(),
            generation: 2,
        };
        assert_eq!(
            merge_base(&diamond, &s, &t).map(|(id, _)| id),
            Some("p".into())
        );
        assert_eq!(
            classify(&s, &t, Some(("p".into(), 1))),
            Some(MergeOutcome::Merged)
        );

        // Disjoint chains: no common ancestor, never an implicit base.
        let disjoint = vec![
            ("x1".to_string(), 1u64, vec![]),
            ("y1".to_string(), 1u64, vec![]),
        ];
        assert_eq!(
            merge_base(
                &disjoint,
                &Head {
                    id: "x1".into(),
                    generation: 1
                },
                &Head {
                    id: "y1".into(),
                    generation: 1
                },
            ),
            None
        );
    }

    #[test]
    fn branch_base_graph_inverts_only_well_formed_targets() {
        assert_eq!(branch_base_graph("g~branch~0123456789abcdef"), Some("g"));
        assert_eq!(branch_base_graph("g"), None);
        assert_eq!(branch_base_graph("~branch~0123456789abcdef"), None);
        assert_eq!(branch_base_graph("g~branch~0123"), None);
        assert_eq!(branch_base_graph("g~branch~0123456789ABCDEF"), None);
        assert_eq!(branch_base_graph("g~7e"), None);
    }
}
