//! The agent library over a real store: publish, replay, lifecycle and recovery.

use medulla_agent_types::agent_library::{
    AgentLibraryEntryDraft, AgentLibraryMutationContext, AgentLibraryMutationKind,
    AgentLibraryPublishRequest, AgentLibraryRetireRequest, AgentLibraryStatusRequest,
    AgentLibraryWriteResult,
};
use medulla_method_contract::contract::Nonce;
use medulla_persistence_records::agent_library::replay::record_event;
use medulla_persistence_records::agent_library::{
    batch_id, current_agent_library_policy_digest, next_revision,
    replay::{record_result, replay_record},
    seed_agent_draft_for_test, AgentLibraryStore, AGENT_LIBRARY_FILE, MAX_AGENT_LIBRARY_REVISIONS,
};
use medulla_protocol_types::mutation_batch::MutationBatchStatus;
use medulla_server_api::api::persistence::BundledStoreSource;
use redb::ReadableTable;

const LEDGER_BATCHES: redb::TableDefinition<'static, (&str, &str), &[u8]> =
    redb::TableDefinition::new("ledger_batches");
const REPLAY_OPERATIONS: redb::TableDefinition<'static, (&str, &str), &[u8]> =
    redb::TableDefinition::new("mutation_replay_operations");

fn digest(byte: char) -> String {
    format!("sha256:{}", byte.to_string().repeat(64))
}

/// How many component batches `draft` commits before an agent can publish:
/// system prompt, tool, skill, model profile, ontology.
const SEEDED_COMPONENT_BATCHES: usize = 5;

/// Publish one L1 component and return the pin that resolves it.
///
/// Shared with the other three layers' test modules -- see
/// `seed_component_for_test`.
fn component_pin(
    store: &AgentLibraryStore,
    tenant_id: &str,
    component_id: &str,
    kind: medulla_agent_types::agent_component::AgentComponentKind,
    seed: u8,
) -> medulla_agent_types::agent_component::ComponentDependency {
    medulla_persistence_records::agent_component::seed_component_for_test(
        store,
        tenant_id,
        component_id,
        kind,
        seed,
    )
}

/// The shared agent draft with its five components seeded under nonces
/// 1..=5 and a fixed source revision.
fn draft(store: &AgentLibraryStore, tenant_id: &str, agent_id: &str) -> AgentLibraryEntryDraft {
    let mut draft = seed_agent_draft_for_test(tenant_id, agent_id, 0);
    draft.source_revision = "source-revision:42".to_string();
    medulla_persistence_records::agent_component::seed_draft_components_for_test(
        store, &mut draft, 1,
    );
    draft
}

/// One write attempt's replay coordinates.  These three are what the store
/// admits an attempt on: the idempotency key it is filed under, the attempt
/// nonce that distinguishes a retry from a fresh attempt under that key, and
/// the revision the attempt claims to have observed.  A test that varies one
/// of them is varying the attempt, not the caller, so they move together.
struct WriteAttempt<'a> {
    key: &'a str,
    /// Also the fixture's `request_id`, so an attempt is traceable by nonce.
    nonce: u8,
    expected_revision: u64,
}

/// Who the attempt is made by and under what authority.  `caller_byte`
/// expands into both the caller principal and its action scope, and the
/// policy revision expands into the decision id, so these are one identity
/// rather than three knobs: the replay tests assert that changing any part
/// of it makes the SAME idempotency key an IDEMPOTENCY_CONFLICT.
struct AdmissionAuthority<'a> {
    caller_byte: char,
    policy_revision: &'a str,
    purpose_id: &'a str,
}

fn context(
    store: &AgentLibraryStore,
    tenant_id: &str,
    attempt: WriteAttempt<'_>,
    authority: AdmissionAuthority<'_>,
    created_at_ms: u64,
) -> AgentLibraryMutationContext {
    let WriteAttempt {
        key,
        nonce,
        expected_revision,
    } = attempt;
    let AdmissionAuthority {
        caller_byte,
        policy_revision,
        purpose_id,
    } = authority;
    AgentLibraryMutationContext {
        request_id: u64::from(nonce),
        principal: store.owner_principal().to_string(),
        caller_principal: format!("principal:sha256:{}", caller_byte.to_string().repeat(64)),
        attempt_nonce: Nonce::from_bytes([nonce; 32]),
        tenant_id: tenant_id.to_string(),
        actor_scope: format!("action-scope:{caller_byte}"),
        purpose_id: purpose_id.to_string(),
        policy_revision: policy_revision.to_string(),
        policy_digest: current_agent_library_policy_digest().unwrap(),
        policy_decision_id: format!("agent-library:decision:{policy_revision}"),
        idempotency_key: key.to_string(),
        expected_revision: Some(expected_revision),
        trace_id: None,
        created_at_ms,
    }
}

#[test]
fn real_store_replays_atomically_scopes_tenants_and_restores() {
    let source_dir = tempfile::tempdir().unwrap();
    let store = AgentLibraryStore::open(source_dir.path().to_str().unwrap()).unwrap();
    let definition = draft(&store, "tenant-a", "agent-a");
    let publish_context = context(
        &store,
        "tenant-a",
        WriteAttempt {
            key: "shared-key",
            nonce: 1,
            expected_revision: 0,
        },
        AdmissionAuthority {
            caller_byte: 'a',
            policy_revision: "policy-v1",
            purpose_id: "agent-library:publish",
        },
        10,
    );
    let published = store
        .publish(AgentLibraryPublishRequest {
            context: publish_context.clone(),
            entry: definition.clone(),
        })
        .unwrap();
    assert!(!published.replayed);
    assert_eq!(published.entry.entry_revision, 1);
    assert_eq!(published.entry.as_draft(), definition);
    assert!(published.entry.created_at_ms > publish_context.created_at_ms);

    let owner_a = store.scope_handle_for_test("tenant-a").unwrap();
    let read_a = store.kernel_for_test().read_scope(&owner_a).unwrap();
    let first_batch_id = batch_id("shared-key").unwrap();
    let first_record = medulla_transaction::read_ledger(&read_a, &first_batch_id)
        .unwrap()
        .expect("first publish receipt");
    assert_eq!(first_record.status, MutationBatchStatus::Committed);
    assert_eq!(first_record.batch.outbox.len(), 1);
    let first_outbox = medulla_transaction::read_outbox(&read_a, &first_batch_id).unwrap();
    assert_eq!(first_outbox.len(), 1);
    let first_result = record_result(&first_record).unwrap();
    assert_eq!(first_result.entry, published.entry);
    assert_eq!(first_result.batch_id, first_batch_id);
    assert_eq!(
        first_result.committed_version,
        first_record.committed_version.target().unwrap()
    );
    assert_eq!(
        first_record.committing_actor().unwrap(),
        publish_context.caller_principal.as_str()
    );
    let first_event = record_event(&first_record).unwrap();
    assert_eq!(first_event.entry.agent_id, "agent-a");
    assert_eq!(first_event.entry.actor_scope, "definition:builder-a");
    assert_eq!(
        first_event.performing_actor,
        publish_context.caller_principal
    );
    assert_eq!(first_event.action_actor_scope, publish_context.actor_scope);
    assert_eq!(
        first_outbox[0].intent.headers["actor"],
        publish_context.caller_principal.as_str()
    );
    assert_eq!(
        first_outbox[0].intent.payload,
        medulla_storage_layout::codec::encode_bounded(
            &first_event,
            "agent library test outbox event"
        )
        .unwrap()
    );
    let mut legacy_record = first_record.clone();
    legacy_record.result_msgpack = Some(
        medulla_storage_layout::codec::encode_bounded(
            &first_event,
            "legacy agent library test result",
        )
        .unwrap(),
    );
    assert_eq!(record_result(&legacy_record).unwrap(), first_result);
    let mut misdirected = first_record.clone();
    misdirected.batch.outbox[0].key = "tenant-a:agent-a:999".to_string();
    assert!(replay_record(
        &misdirected,
        &publish_context,
        AgentLibraryMutationKind::Publish,
        "agent-a",
        Some(&definition),
        first_outbox[0].intent.payload.as_slice(),
    )
    .is_err());
    let mut mismatched_result = first_record.clone();
    mismatched_result.result_msgpack = Some(vec![0]);
    assert!(replay_record(
        &mismatched_result,
        &publish_context,
        AgentLibraryMutationKind::Publish,
        "agent-a",
        Some(&definition),
        first_outbox[0].intent.payload.as_slice(),
    )
    .is_err());
    drop(read_a);

    let mut forged_serving_context = publish_context.clone();
    forged_serving_context.principal = format!("principal:sha256:{}", "f".repeat(64));
    forged_serving_context.idempotency_key = "forged-serving-key".to_string();
    forged_serving_context.attempt_nonce = Nonce::from_bytes([10; 32]);
    assert!(store
        .publish(AgentLibraryPublishRequest {
            context: forged_serving_context,
            entry: definition.clone(),
        })
        .unwrap_err()
        .contains("authenticated EG process principal"));
    assert_eq!(store.revisions("tenant-a", "agent-a").unwrap().len(), 1);

    let nonce_reuse = store.publish(AgentLibraryPublishRequest {
        context: publish_context.clone(),
        entry: definition.clone(),
    });
    assert!(nonce_reuse.unwrap_err().contains("REPLAY_NONCE_CONSUMED"));

    // The nonce decision is made before retained-target and revision-limit
    // reads. Reusing the consumed nonce with a deliberately impossible
    // target therefore returns the nonce error and cannot expose a target
    // lookup/limit error or mutate the owner.
    let consumed_nonce_before_target = context(
        &store,
        "tenant-a",
        WriteAttempt {
            key: "nonce-before-target",
            nonce: 1,
            expected_revision: MAX_AGENT_LIBRARY_REVISIONS as u64,
        },
        AdmissionAuthority {
            caller_byte: 'a',
            policy_revision: "policy-v1",
            purpose_id: "agent-library:publish",
        },
        999,
    );
    assert!(store
        .publish(AgentLibraryPublishRequest {
            context: consumed_nonce_before_target,
            entry: definition.clone(),
        })
        .unwrap_err()
        .contains("REPLAY_NONCE_CONSUMED"));
    assert_eq!(store.revisions("tenant-a", "agent-a").unwrap().len(), 1);

    let over_limit = context(
        &store,
        "tenant-a",
        WriteAttempt {
            key: "over-limit",
            nonce: 11,
            expected_revision: MAX_AGENT_LIBRARY_REVISIONS as u64,
        },
        AdmissionAuthority {
            caller_byte: 'a',
            policy_revision: "policy-v1",
            purpose_id: "agent-library:publish",
        },
        1_000,
    );
    assert!(store
        .publish(AgentLibraryPublishRequest {
            context: over_limit,
            entry: definition.clone(),
        })
        .unwrap_err()
        .contains("revision limit exceeded"));
    assert_eq!(store.revisions("tenant-a", "agent-a").unwrap().len(), 1);

    let replay_context = context(
        &store,
        "tenant-a",
        WriteAttempt {
            key: "shared-key",
            nonce: 2,
            expected_revision: 0,
        },
        AdmissionAuthority {
            caller_byte: 'a',
            policy_revision: "policy-v1",
            purpose_id: "agent-library:publish",
        },
        999,
    );
    let replayed = store
        .publish(AgentLibraryPublishRequest {
            context: replay_context,
            entry: definition.clone(),
        })
        .unwrap();
    assert!(replayed.replayed);
    assert_eq!(replayed.entry, published.entry);
    let replay_nonce_reuse = store.publish(AgentLibraryPublishRequest {
        context: context(
            &store,
            "tenant-a",
            WriteAttempt {
                key: "shared-key",
                nonce: 2,
                expected_revision: 0,
            },
            AdmissionAuthority {
                caller_byte: 'a',
                policy_revision: "policy-v1",
                purpose_id: "agent-library:publish",
            },
            1_001,
        ),
        entry: definition.clone(),
    });
    assert!(replay_nonce_reuse
        .unwrap_err()
        .contains("REPLAY_NONCE_CONSUMED"));
    let read_a = store.kernel_for_test().read_scope(&owner_a).unwrap();
    // One agent-library batch, plus the components the fixture had to
    // publish first: an agent publish now RESOLVES every pinned component,
    // so the seeds are part of this owner's ledger. Still discriminating --
    // a second agent batch would make it SEEDED_COMPONENT_BATCHES + 2.
    assert_eq!(
        medulla_transaction::read_batches(&read_a).unwrap().len(),
        SEEDED_COMPONENT_BATCHES + 1
    );
    assert_eq!(
        medulla_transaction::read_outbox(&read_a, &first_batch_id)
            .unwrap()
            .len(),
        1
    );
    drop(read_a);

    let changed_actor = context(
        &store,
        "tenant-a",
        WriteAttempt {
            key: "shared-key",
            nonce: 3,
            expected_revision: 0,
        },
        AdmissionAuthority {
            caller_byte: 'b',
            policy_revision: "policy-v1",
            purpose_id: "agent-library:publish",
        },
        10,
    );
    assert!(store
        .publish(AgentLibraryPublishRequest {
            context: changed_actor,
            entry: definition.clone(),
        })
        .unwrap_err()
        .contains("IDEMPOTENCY_CONFLICT"));

    let changed_policy = context(
        &store,
        "tenant-a",
        WriteAttempt {
            key: "shared-key",
            nonce: 4,
            expected_revision: 0,
        },
        AdmissionAuthority {
            caller_byte: 'a',
            policy_revision: "policy-v2",
            purpose_id: "agent-library:publish",
        },
        10,
    );
    assert!(store
        .publish(AgentLibraryPublishRequest {
            context: changed_policy,
            entry: definition.clone(),
        })
        .unwrap_err()
        .contains("IDEMPOTENCY_CONFLICT"));

    let stale_context = context(
        &store,
        "tenant-a",
        WriteAttempt {
            key: "new-key",
            nonce: 5,
            expected_revision: 0,
        },
        AdmissionAuthority {
            caller_byte: 'a',
            policy_revision: "policy-v1",
            purpose_id: "agent-library:publish",
        },
        10,
    );
    assert!(store
        .publish(AgentLibraryPublishRequest {
            context: stale_context,
            entry: definition.clone(),
        })
        .unwrap_err()
        .contains("STALE_AGENT_LIBRARY_REVISION"));

    let retire_context = context(
        &store,
        "tenant-a",
        WriteAttempt {
            key: "retire-key",
            nonce: 6,
            expected_revision: 1,
        },
        AdmissionAuthority {
            caller_byte: 'b',
            policy_revision: "policy-v2",
            purpose_id: "agent-library:retire",
        },
        20,
    );
    let retired = store
        .retire(AgentLibraryRetireRequest {
            context: retire_context.clone(),
            agent_id: "agent-a".to_string(),
        })
        .unwrap();
    assert!(!retired.replayed);
    assert!(retired.entry.is_retired());
    assert_eq!(retired.entry.created_at_ms, published.entry.created_at_ms);
    assert!(retired.entry.updated_at_ms >= published.entry.updated_at_ms);
    assert_eq!(retired.entry.as_draft(), definition);

    let retired_retry = store
        .retire(AgentLibraryRetireRequest {
            context: context(
                &store,
                "tenant-a",
                WriteAttempt {
                    key: "retire-key",
                    nonce: 7,
                    expected_revision: 1,
                },
                AdmissionAuthority {
                    caller_byte: 'b',
                    policy_revision: "policy-v2",
                    purpose_id: "agent-library:retire",
                },
                2_000,
            ),
            agent_id: "agent-a".to_string(),
        })
        .unwrap();
    assert!(retired_retry.replayed);
    assert_eq!(retired_retry.entry, retired.entry);

    let status = store
        .status(AgentLibraryStatusRequest {
            context: retire_context,
            agent_id: "agent-a".to_string(),
            kind: AgentLibraryMutationKind::Retire,
        })
        .unwrap()
        .expect("retire status");
    assert!(status.replayed);
    assert_eq!(status.entry, retired.entry);
    let history = store.revisions("tenant-a", "agent-a").unwrap();
    assert_eq!(history.len(), 2);
    assert!(history[1].is_retired());

    // A publish retry that was originally committed before retirement must
    // still resolve from its typed receipt after the agent's current head
    // becomes a tombstone. It cannot read the retired head and attempt a
    // second revision, so the owner version and physical outbox remain
    // unchanged.
    let read_before_old_publish_replay = store.kernel_for_test().read_scope(&owner_a).unwrap();
    let batches_before_old_publish_replay =
        medulla_transaction::read_batches(&read_before_old_publish_replay).unwrap();
    let version_before_old_publish_replay =
        medulla_transaction::version(&read_before_old_publish_replay).unwrap();
    let outbox_before_old_publish_replay: usize = batches_before_old_publish_replay
        .iter()
        .map(|record| {
            medulla_transaction::read_outbox(
                &read_before_old_publish_replay,
                &record.batch.batch_id,
            )
            .unwrap()
            .len()
        })
        .sum();
    drop(read_before_old_publish_replay);
    let old_publish_retry = store
        .publish(AgentLibraryPublishRequest {
            context: context(
                &store,
                "tenant-a",
                WriteAttempt {
                    key: "shared-key",
                    nonce: 12,
                    expected_revision: 0,
                },
                AdmissionAuthority {
                    caller_byte: 'a',
                    policy_revision: "policy-v1",
                    purpose_id: "agent-library:publish",
                },
                4_000,
            ),
            entry: definition.clone(),
        })
        .unwrap();
    assert!(old_publish_retry.replayed);
    assert_eq!(old_publish_retry.entry, published.entry);
    let read_after_old_publish_replay = store.kernel_for_test().read_scope(&owner_a).unwrap();
    let batches_after_old_publish_replay =
        medulla_transaction::read_batches(&read_after_old_publish_replay).unwrap();
    let outbox_after_old_publish_replay: usize = batches_after_old_publish_replay
        .iter()
        .map(|record| {
            medulla_transaction::read_outbox(&read_after_old_publish_replay, &record.batch.batch_id)
                .unwrap()
                .len()
        })
        .sum();
    assert_eq!(
        medulla_transaction::version(&read_after_old_publish_replay).unwrap(),
        version_before_old_publish_replay
    );
    assert_eq!(
        batches_after_old_publish_replay.len(),
        batches_before_old_publish_replay.len()
    );
    assert_eq!(
        outbox_after_old_publish_replay,
        outbox_before_old_publish_replay
    );
    drop(read_after_old_publish_replay);

    let resurrection = context(
        &store,
        "tenant-a",
        WriteAttempt {
            key: "resurrection-key",
            nonce: 8,
            expected_revision: 2,
        },
        AdmissionAuthority {
            caller_byte: 'a',
            policy_revision: "policy-v1",
            purpose_id: "agent-library:publish",
        },
        30,
    );
    assert!(store
        .publish(AgentLibraryPublishRequest {
            context: resurrection,
            entry: definition.clone(),
        })
        .unwrap_err()
        .contains("resurrected"));

    let tenant_b_definition = draft(&store, "tenant-b", "agent-b");
    let tenant_b = store
        .publish(AgentLibraryPublishRequest {
            context: context(
                &store,
                "tenant-b",
                WriteAttempt {
                    key: "shared-key",
                    nonce: 9,
                    expected_revision: 0,
                },
                AdmissionAuthority {
                    caller_byte: 'c',
                    policy_revision: "policy-v1",
                    purpose_id: "agent-library:publish",
                },
                40,
            ),
            entry: tenant_b_definition.clone(),
        })
        .unwrap();
    assert!(!tenant_b.replayed);
    assert_eq!(tenant_b.entry.tenant_id, "tenant-b");
    assert!(store
        .current("tenant-a", "agent-a")
        .unwrap()
        .unwrap()
        .is_retired());
    assert_eq!(
        store.current("tenant-b", "agent-b").unwrap(),
        Some(tenant_b.entry)
    );

    drop(owner_a);
    drop(store);
    let reopened = AgentLibraryStore::open(source_dir.path().to_str().unwrap()).unwrap();
    assert_eq!(reopened.revisions("tenant-a", "agent-a").unwrap(), history);
    assert_eq!(
        reopened
            .current("tenant-b", "agent-b")
            .unwrap()
            .unwrap()
            .agent_id,
        "agent-b"
    );

    // Exercise both replay and status against a newly opened store. The
    // receipt and operation replay rows must be sufficient; no process
    // local cache or pre-reopen handle may participate in the answer.
    let reopened_owner_a = reopened.scope_handle_for_test("tenant-a").unwrap();
    let reopened_read_before = reopened
        .kernel_for_test()
        .read_scope(&reopened_owner_a)
        .unwrap();
    let reopened_batches_before = medulla_transaction::read_batches(&reopened_read_before).unwrap();
    let reopened_version_before = medulla_transaction::version(&reopened_read_before).unwrap();
    let reopened_outbox_before: usize = reopened_batches_before
        .iter()
        .map(|record| {
            medulla_transaction::read_outbox(&reopened_read_before, &record.batch.batch_id)
                .unwrap()
                .len()
        })
        .sum();
    drop(reopened_read_before);
    let reopened_publish_retry = reopened
        .publish(AgentLibraryPublishRequest {
            context: context(
                &reopened,
                "tenant-a",
                WriteAttempt {
                    key: "shared-key",
                    nonce: 13,
                    expected_revision: 0,
                },
                AdmissionAuthority {
                    caller_byte: 'a',
                    policy_revision: "policy-v1",
                    purpose_id: "agent-library:publish",
                },
                5_000,
            ),
            entry: definition.clone(),
        })
        .unwrap();
    assert!(reopened_publish_retry.replayed);
    assert_eq!(reopened_publish_retry.entry, published.entry);
    let reopened_status = reopened
        .status(AgentLibraryStatusRequest {
            context: context(
                &reopened,
                "tenant-a",
                WriteAttempt {
                    key: "shared-key",
                    nonce: 14,
                    expected_revision: 0,
                },
                AdmissionAuthority {
                    caller_byte: 'a',
                    policy_revision: "policy-v1",
                    purpose_id: "agent-library:publish",
                },
                6_000,
            ),
            agent_id: "agent-a".to_string(),
            kind: AgentLibraryMutationKind::Publish,
        })
        .unwrap()
        .expect("publish status after process reopen");
    assert!(reopened_status.replayed);
    assert_eq!(reopened_status.entry, published.entry);
    let reopened_read_after = reopened
        .kernel_for_test()
        .read_scope(&reopened_owner_a)
        .unwrap();
    let reopened_batches_after = medulla_transaction::read_batches(&reopened_read_after).unwrap();
    let reopened_outbox_after: usize = reopened_batches_after
        .iter()
        .map(|record| {
            medulla_transaction::read_outbox(&reopened_read_after, &record.batch.batch_id)
                .unwrap()
                .len()
        })
        .sum();
    assert_eq!(
        medulla_transaction::version(&reopened_read_after).unwrap(),
        reopened_version_before
    );
    assert_eq!(reopened_batches_after.len(), reopened_batches_before.len());
    assert_eq!(reopened_outbox_after, reopened_outbox_before);

    let backup_dir = tempfile::tempdir().unwrap();
    let backup_path = backup_dir.path().join(AGENT_LIBRARY_FILE);
    let copied = reopened.copy_into(&backup_path).unwrap();
    assert!(copied >= 1);
    let backup = AgentLibraryStore::open(backup_dir.path().to_str().unwrap()).unwrap();
    assert_eq!(backup.revisions("tenant-a", "agent-a").unwrap(), history);
    assert_eq!(
        backup
            .current("tenant-b", "agent-b")
            .unwrap()
            .unwrap()
            .agent_id,
        "agent-b"
    );
}

// ---- L2 -> L1: every pinned component is RESOLVED at admission ----
//
// Before this, `persistence/agent_library.rs` contained no reference to the
// component tables at all: a pin was checked for well-formedness and
// nothing else, so 64 invented hex characters published an agent claiming a
// tool it was never granted, and `capability_digest` then attested to the
// claim. L1 had no production reader.

fn publish_draft(
    store: &AgentLibraryStore,
    entry: AgentLibraryEntryDraft,
    key: &str,
    nonce: u8,
) -> Result<AgentLibraryWriteResult, String> {
    let context = context(
        store,
        &entry.tenant_id.clone(),
        WriteAttempt {
            key,
            nonce,
            expected_revision: 0,
        },
        AdmissionAuthority {
            caller_byte: 'a',
            policy_revision: "policy-v1",
            purpose_id: "agent-library:publish",
        },
        10,
    );
    store.publish(AgentLibraryPublishRequest { context, entry })
}

#[test]
fn an_agent_pinning_a_component_that_does_not_exist_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let store = AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap();
    let mut entry = draft(&store, "tenant-a", "agent-a");
    entry.tools[0].component_id = "tool:never-published".to_string();
    let error = publish_draft(&store, entry, "key-1", 1)
        .expect_err("an unresolvable pin must never become a revision");
    assert!(
        error.contains("does not exist in this tenant"),
        "got: {error}"
    );
    assert!(store.current("tenant-a", "agent-a").unwrap().is_none());
}

#[test]
fn an_agent_pinning_an_invented_digest_is_refused() {
    // The failure scenario the unresolved edge allowed: the component id is
    // real, the kind is right, the digest is 64 valid hex characters -- and
    // no revision was ever published with it.
    let dir = tempfile::tempdir().unwrap();
    let store = AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap();
    let mut entry = draft(&store, "tenant-a", "agent-a");
    entry.tools[0].definition_digest = digest('9');
    let error = publish_draft(&store, entry, "key-1", 1)
        .expect_err("a fabricated digest must never become a revision");
    assert!(
        error.contains("no retained revision matches the pinned definition digest"),
        "got: {error}"
    );
}

#[test]
fn an_agent_pinning_a_component_under_the_wrong_kind_is_refused() {
    // Local validation checks the kind against the SLOT. This checks it
    // against the component that was actually published -- the half nothing
    // could check without resolving.
    let dir = tempfile::tempdir().unwrap();
    let store = AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap();
    let mut entry = draft(&store, "tenant-a", "agent-a");
    let prompt = entry.system_prompt.clone();
    entry.tools[0] = medulla_agent_types::agent_component::ComponentDependency {
        component_id: prompt.component_id.clone(),
        kind: medulla_agent_types::agent_component::AgentComponentKind::Tool,
        definition_digest: prompt.definition_digest.clone(),
    };
    let error = publish_draft(&store, entry, "key-1", 1)
        .expect_err("a prompt wired into a tool slot must be refused");
    assert!(error.contains("but it is a system_prompt"), "got: {error}");
}

#[test]
fn an_agent_pinning_another_tenants_component_is_refused() {
    // Resolution is by (id, kind, digest) alone, so without the tenant
    // prefix a caller who learns a digest would hold a component it was
    // never granted.
    let dir = tempfile::tempdir().unwrap();
    let store = AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap();
    let theirs = component_pin(
        &store,
        "tenant-b",
        "tool:theirs",
        medulla_agent_types::agent_component::AgentComponentKind::Tool,
        9,
    );
    let mut entry = draft(&store, "tenant-a", "agent-a");
    entry.tools[0] = theirs;
    let error =
        publish_draft(&store, entry, "key-1", 1).expect_err("a cross-tenant pin must be refused");
    assert!(
        error.contains("does not exist in this tenant"),
        "got: {error}"
    );
}

#[test]
fn an_agent_pinning_a_retired_component_is_refused_but_old_pins_still_resolve() {
    // A retired component stays RESOLVABLE -- agents that already pin it
    // keep working -- while nothing NEW may be built on it. The same
    // retained-but-not-buildable rule composition applies to graphs.
    let dir = tempfile::tempdir().unwrap();
    let store = AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap();
    let entry = draft(&store, "tenant-a", "agent-a");
    publish_draft(&store, entry.clone(), "key-1", 1).expect("publishes while live");

    let retire_context = AgentLibraryMutationContext {
        request_id: 950,
        principal: store.owner_principal().to_string(),
        caller_principal: format!("principal:sha256:{}", "a".repeat(64)),
        attempt_nonce: Nonce::from_bytes([0xD0u8; 32]),
        tenant_id: "tenant-a".to_string(),
        actor_scope: "action-scope:seed".to_string(),
        purpose_id: "agent-component:retire".to_string(),
        policy_revision: "policy-v1".to_string(),
        policy_digest: current_agent_library_policy_digest().unwrap(),
        policy_decision_id: "agent-component:decision:policy-v1".to_string(),
        idempotency_key: "component-retire:tool:search".to_string(),
        expected_revision: Some(1),
        trace_id: None,
        created_at_ms: 20,
    };
    store
        .retire_component(
            medulla_agent_types::agent_component::AgentComponentRetireRequest {
                context: retire_context,
                component_id: "tool:search".to_string(),
            },
        )
        .expect("retires");

    let mut next = entry.clone();
    next.agent_id = "agent-b".to_string();
    let error = publish_draft(&store, next, "key-2", 2)
        .expect_err("nothing new may be built on a withdrawn component");
    assert!(error.contains("which is retired"), "got: {error}");

    // The agent published BEFORE the retirement is untouched.
    assert!(store.current("tenant-a", "agent-a").unwrap().is_some());
}

#[test]
fn a_component_pinning_a_component_that_does_not_exist_is_refused() {
    // L1 -> L1: a component's own `requires` are pinned references too.
    let dir = tempfile::tempdir().unwrap();
    let store = AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap();
    let context = AgentLibraryMutationContext {
        request_id: 960,
        principal: store.owner_principal().to_string(),
        caller_principal: format!("principal:sha256:{}", "a".repeat(64)),
        attempt_nonce: Nonce::from_bytes([0xD1u8; 32]),
        tenant_id: "tenant-a".to_string(),
        actor_scope: "action-scope:seed".to_string(),
        purpose_id: "agent-component:publish".to_string(),
        policy_revision: "policy-v1".to_string(),
        policy_digest: current_agent_library_policy_digest().unwrap(),
        policy_decision_id: "agent-component:decision:policy-v1".to_string(),
        idempotency_key: "component-requires".to_string(),
        expected_revision: Some(0),
        trace_id: None,
        created_at_ms: 5,
    };
    let error = store
        .publish_component(
            medulla_agent_types::agent_component::AgentComponentPublishRequest {
                context,
                evaluation_receipt_digest: None,
                component: medulla_agent_types::agent_component::AgentComponentDraft {
                    component_id: "skill:depends".to_string(),
                    kind: medulla_agent_types::agent_component::AgentComponentKind::Skill,
                    version: "1.0.0".to_string(),
                    content_digest: digest('1'),
                    content_ref: None,
                    facts: medulla_agent_types::agent_component::AgentComponentFacts::Opaque,
                    provenance: medulla_agent_types::agent_component::ComponentProvenance::Native,
                    summary: "a skill with a dependency".to_string(),
                    classification: Vec::new(),
                    requires: vec![medulla_agent_types::agent_component::ComponentDependency {
                        component_id: "tool:never-published".to_string(),
                        kind: medulla_agent_types::agent_component::AgentComponentKind::Tool,
                        definition_digest: digest('9'),
                    }],
                    declared_capabilities: Vec::new(),
                    required_capabilities: Vec::new(),
                    declared_required_capabilities: Vec::new(),
                    attributes: Default::default(),
                    tenant_id: "tenant-a".to_string(),
                    actor_scope: "action-scope:seed".to_string(),
                    purpose_id: "agent-component:publish".to_string(),
                    policy_digest: current_agent_library_policy_digest().unwrap(),
                    source_revision: "rev-seed".to_string(),
                    source_revision_digest: digest('8'),
                },
                body: None,
            },
            None,
        )
        .expect_err("an unresolvable `requires` must be refused");
    assert!(
        error.contains("does not exist in this tenant"),
        "got: {error}"
    );
}

#[test]
fn revision_limit_guard_is_checked_before_owner_rows() {
    assert_eq!(
        next_revision((MAX_AGENT_LIBRARY_REVISIONS - 1) as u64).unwrap(),
        MAX_AGENT_LIBRARY_REVISIONS as u64
    );
    assert!(next_revision(MAX_AGENT_LIBRARY_REVISIONS as u64)
        .unwrap_err()
        .contains("revision limit exceeded"));
}

#[test]
fn status_rejects_persisted_batch_result_tamper_after_reopen() {
    let source_dir = tempfile::tempdir().unwrap();
    let store = AgentLibraryStore::open(source_dir.path().to_str().unwrap()).unwrap();
    let definition = draft(&store, "tenant-a", "agent-a");
    let publish_context = context(
        &store,
        "tenant-a",
        WriteAttempt {
            key: "persisted-status-tamper",
            nonce: 1,
            expected_revision: 0,
        },
        AdmissionAuthority {
            caller_byte: 'a',
            policy_revision: "policy-v1",
            purpose_id: "agent-library:publish",
        },
        10,
    );
    store
        .publish(AgentLibraryPublishRequest {
            context: publish_context,
            entry: definition,
        })
        .unwrap();
    let owner = store.scope_handle_for_test("tenant-a").unwrap();
    let scope_key = medulla_storage::ledger_scope_key(owner.identity());
    let persisted_batch_id = batch_id("persisted-status-tamper").unwrap();
    let path = source_dir.path().join(AGENT_LIBRARY_FILE);
    drop(owner);
    drop(store);

    // Keep the batch structurally valid but replace its opaque result
    // bytes. Recovery must reject the mismatch against the typed replay
    // receipt before Status can project from either row.
    let database = redb::Database::open(&path).unwrap();
    let write = database.begin_write().unwrap();
    let mut batches = write.open_table(LEDGER_BATCHES).unwrap();
    let bytes = batches
        .get((scope_key.as_str(), persisted_batch_id.as_str()))
        .unwrap()
        .expect("persisted Agent Library batch")
        .value()
        .to_vec();
    let mut record = medulla_storage_layout::codec::decode_batch_record(&bytes).unwrap();
    record.result_msgpack = Some(vec![0]);
    let encoded =
        medulla_storage_layout::codec::encode_bounded(&record, "tampered Agent Library batch")
            .unwrap();
    batches
        .insert(
            (scope_key.as_str(), persisted_batch_id.as_str()),
            encoded.as_slice(),
        )
        .unwrap();
    drop(batches);
    write.commit().unwrap();
    drop(database);

    let error = match AgentLibraryStore::open(source_dir.path().to_str().unwrap()) {
        Ok(_) => panic!("a typed replay result tamper must fail recovery"),
        Err(error) => error,
    };
    assert!(
        error.contains("typed replay receipt differs from its committed result"),
        "{error}"
    );
}

#[test]
fn recovery_rejects_redirected_replay_batch_link() {
    let source_dir = tempfile::tempdir().unwrap();
    let store = AgentLibraryStore::open(source_dir.path().to_str().unwrap()).unwrap();
    let definition = draft(&store, "tenant-a", "agent-a");
    store
        .publish(AgentLibraryPublishRequest {
            context: context(
                &store,
                "tenant-a",
                WriteAttempt {
                    key: "redirected-status-link",
                    nonce: 1,
                    expected_revision: 0,
                },
                AdmissionAuthority {
                    caller_byte: 'a',
                    policy_revision: "policy-v1",
                    purpose_id: "agent-library:publish",
                },
                10,
            ),
            entry: definition,
        })
        .unwrap();

    let owner = store.scope_handle_for_test("tenant-a").unwrap();
    let scope_key = medulla_storage::ledger_scope_key(owner.identity());
    let path = source_dir.path().join(AGENT_LIBRARY_FILE);
    drop(owner);
    drop(store);

    let database = redb::Database::open(&path).unwrap();
    let write = database.begin_write().unwrap();
    let mut operations = write.open_table(REPLAY_OPERATIONS).unwrap();
    let row_bytes = operations
        .get((scope_key.as_str(), "redirected-status-link"))
        .unwrap()
        .expect("persisted replay row")
        .value()
        .to_vec();
    let mut row: medulla_storage_layout::tables::OperationReplayRow =
        medulla_storage_layout::codec::decode_ledger_record(&row_bytes).unwrap();
    row.batch_id = "redirected-status-batch".to_string();
    let encoded =
        medulla_storage_layout::codec::encode_bounded(&row, "redirected replay row").unwrap();
    operations
        .insert(
            (scope_key.as_str(), "redirected-status-link"),
            encoded.as_slice(),
        )
        .unwrap();
    drop(operations);
    write.commit().unwrap();
    drop(database);

    let error = match AgentLibraryStore::open(source_dir.path().to_str().unwrap()) {
        Ok(_) => panic!("a redirected replay batch link must fail recovery"),
        Err(error) => error,
    };
    assert!(
        error.contains("mutation receipt key row points elsewhere"),
        "{error}"
    );
}
