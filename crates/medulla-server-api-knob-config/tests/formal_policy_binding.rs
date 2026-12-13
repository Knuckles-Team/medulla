//! spec: MEDULLA-IDENTITY-R764.2
//!
//! The Rust-side binding test of the policy-totality model
//! (`formal/models/identity_policy.lean`, generated cells in
//! `formal/models/identity_cases.lean`, facts in `formal/identity-manifest.json`).
//!
//! Every committed differential cell is replayed through the REAL
//! `VerifiedRequestContext::allows_method` (authority_context.rs): a changed
//! evaluator, a changed cell, or a table that no longer matches the generator
//! fails here. The typed reason of each cell is bound to the real Rust
//! predicate that produces it (`allows_action`, `coarse_kg_admin_only`, the
//! aggregate scopes), so the model's reason vocabulary is not free-floating.
//! The ledger inventory counts and the per-cell action/mutates bits are
//! re-derived from `medulla_capabilities::method_policy_entries()`.
//!
//! These tests need cargo. This host's cargo guard blocks cargo, so they are
//! written here and run wherever cargo is available; they are NOT a silent
//! skip — the Python bound tests (`tests/formal/test_policy_totality.py`)
//! bind the generator, the cells and the drift gate here.

use std::collections::{BTreeMap, BTreeSet};

use medulla_capabilities::method_policy_entries;
use medulla_identity_core_types::acl::RequestContextClaims;
use medulla_server_api_knob_config::authority_context::{
    coarse_kg_admin_only, VerifiedRequestContext,
};

/// The committed generator manifest — the same bytes the drift gate checks.
fn manifest() -> serde_json::Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../formal/identity-manifest.json"
    );
    let text = std::fs::read_to_string(path).expect("read formal/identity-manifest.json");
    serde_json::from_str(&text).expect("parse formal/identity-manifest.json")
}

/// The trusted context one committed cell is replayed through: the cell's
/// principal, tenant and scopes are the signed claims; the idempotency key is
/// fixed for the replay.
fn context_for(cell: &serde_json::Value) -> VerifiedRequestContext {
    let principal = cell["principal"].as_str().expect("cell principal");
    let tenant = cell["tenant"].as_str().expect("cell tenant");
    let scopes: Vec<String> =
        serde_json::from_value(cell["scopes"].clone()).expect("cell scopes are a string array");
    VerifiedRequestContext::from_verified_claims(
        RequestContextClaims {
            principal: principal.to_owned(),
            tenant: tenant.to_owned(),
            agent_id: principal.to_owned(),
            scopes,
            ..Default::default()
        },
        "formal-policy-binding".to_owned(),
    )
}

/// The differential replay: every committed cell through the real evaluator.
#[test]
fn policy_cells_replay_through_the_real_evaluator() {
    let manifest = manifest();
    assert_eq!(manifest["row"].as_str(), Some("MEDULLA-IDENTITY-R764"));
    let cells = manifest["policy_cells"].as_array().expect("policy cells");
    assert!(!cells.is_empty(), "the committed cell set is empty");
    for cell in cells {
        let context = context_for(cell);
        let action = cell["action"].as_str().expect("cell action");
        let mutates = cell["mutates"].as_bool().expect("cell mutates");
        let expected = cell["verdict"].as_bool().expect("cell verdict");
        let actual = context.allows_method(action, mutates);
        assert_eq!(
            actual,
            expected,
            "cell {} (scopes {:?}, action {action}, mutates {mutates}): \
             real allows_method returned {actual}, the committed cell says {expected}",
            cell["method"].as_str().expect("cell method"),
            cell["scopes"],
        );
    }
}

/// The typed-reason binding: every reason the model emits corresponds to the
/// real Rust predicate that produces it.
#[test]
fn typed_reasons_bind_to_the_real_rust_predicates() {
    let manifest = manifest();
    let cells = manifest["policy_cells"].as_array().expect("policy cells");
    for cell in cells {
        let context = context_for(cell);
        let action = cell["action"].as_str().expect("cell action");
        let mutates = cell["mutates"].as_bool().expect("cell mutates");
        let scopes: BTreeSet<String> =
            serde_json::from_value(cell["scopes"].clone()).expect("cell scopes");
        let verdict = cell["verdict"].as_bool().expect("cell verdict");
        match cell["reason"].as_str().expect("cell reason") {
            "globalScope" => {
                assert!(scopes.contains("*"), "globalScope cell without '*': {cell}");
                assert!(
                    context.allows_action(action),
                    "globalScope failed the action gate: {cell}"
                );
            }
            "exactScope" => {
                assert!(
                    scopes.contains(action),
                    "exactScope cell without the action: {cell}"
                );
                assert!(
                    context.allows_action(action),
                    "exactScope failed the action gate: {cell}"
                );
            }
            "wildcardDomain" => {
                let covered = scopes.iter().any(|scope| {
                    scope.strip_suffix(":*").is_some_and(|domain| {
                        let prefix = format!("{domain}:");
                        action.starts_with(prefix.as_str())
                    })
                });
                assert!(
                    covered,
                    "wildcardDomain cell without a covering domain: {cell}"
                );
                assert!(
                    context.allows_action(action),
                    "wildcardDomain failed the action gate: {cell}"
                );
            }
            "adminAggregate" => {
                assert!(
                    scopes.contains("kg:admin"),
                    "adminAggregate without kg:admin: {cell}"
                );
                assert!(verdict, "adminAggregate must allow: {cell}");
            }
            "writeAggregate" => {
                assert!(mutates, "writeAggregate on a non-mutating method: {cell}");
                assert!(
                    scopes.contains("kg:write"),
                    "writeAggregate without kg:write: {cell}"
                );
                assert!(verdict, "writeAggregate must allow: {cell}");
            }
            "readAggregate" => {
                assert!(!mutates, "readAggregate on a mutating method: {cell}");
                assert!(
                    scopes.contains("kg:read") || scopes.contains("kg:write"),
                    "readAggregate without a read aggregate: {cell}"
                );
                assert!(verdict, "readAggregate must allow: {cell}");
            }
            "writeNotHeld" => {
                assert!(mutates, "writeNotHeld on a non-mutating method: {cell}");
                assert!(!verdict, "writeNotHeld must refuse: {cell}");
                assert!(
                    !scopes.contains("kg:write"),
                    "writeNotHeld while holding kg:write: {cell}"
                );
                assert!(
                    !scopes.contains("kg:admin"),
                    "writeNotHeld while holding kg:admin: {cell}"
                );
            }
            "readNotHeld" => {
                assert!(!mutates, "readNotHeld on a mutating method: {cell}");
                assert!(!verdict, "readNotHeld must refuse: {cell}");
                assert!(
                    !scopes.contains("kg:read"),
                    "readNotHeld while holding kg:read: {cell}"
                );
                assert!(
                    !scopes.contains("kg:write"),
                    "readNotHeld while holding kg:write: {cell}"
                );
                assert!(
                    !scopes.contains("kg:admin"),
                    "readNotHeld while holding kg:admin: {cell}"
                );
            }
            "adminOnlyAction" => {
                // The model's admin branch is the real string classification.
                assert!(
                    coarse_kg_admin_only(action),
                    "adminOnlyAction on a non-admin-classified action: {cell}"
                );
                assert!(!verdict, "adminOnlyAction must refuse: {cell}");
            }
            other => panic!("unknown typed reason '{other}' in cell {cell}"),
        }
    }
}

/// The ledger inventory, bound as a feature-selected build can honestly
/// bind it. The checked-in ledger is the canonical inventory (the crate's
/// `canonical-ledger` note: ordinary feature-selected builds retain their
/// smaller runtime registry), so the binding is: every runtime name and
/// action is canonical; no runtime duplicate; nothing canonical is missing
/// unless its row (or action) is feature-gated in the manifest. Every
/// ledger-sourced cell's action and mutates bit equals the real entry for
/// its method — the curated cells name ungated rows, so they serve under
/// every feature profile.
#[test]
fn ledger_inventory_matches_the_manifest() {
    let manifest = manifest();
    let entries: Vec<(&str, medulla_capabilities::MethodPolicy)> = method_policy_entries()
        .map(|(name, policy, _)| (name, policy))
        .collect();

    let canonical_names: BTreeSet<&str> = manifest["ledger"]["names"]
        .as_array()
        .expect("ledger names")
        .iter()
        .map(|name| name.as_str().expect("ledger name"))
        .collect();
    assert_eq!(
        canonical_names.len(),
        manifest["ledger"]["methods"]
            .as_u64()
            .expect("ledger methods") as usize,
        "the manifest's ledger name list disagrees with its method count"
    );

    let canonical_actions: BTreeSet<&str> = manifest["ledger"]["action_names"]
        .as_array()
        .expect("ledger action names")
        .iter()
        .map(|action| action.as_str().expect("ledger action"))
        .collect();
    assert_eq!(
        canonical_actions.len(),
        manifest["ledger"]["actions"]
            .as_u64()
            .expect("ledger actions") as usize,
        "the manifest's ledger action list disagrees with its action count"
    );

    let mut gated_names: BTreeSet<&str> = BTreeSet::new();
    if let Some(gates) = manifest["ledger"]["gated"].as_object() {
        for gated in gates.values() {
            for name in gated.as_array().expect("gated row names") {
                gated_names.insert(name.as_str().expect("gated name"));
            }
        }
    }
    let gated_actions: BTreeSet<&str> = manifest["ledger"]["gated_actions"]
        .as_array()
        .expect("gated actions")
        .iter()
        .map(|action| action.as_str().expect("gated action"))
        .collect();

    let runtime_names: BTreeSet<&str> = entries.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        runtime_names.len(),
        entries.len(),
        "the real ledger declared one method twice"
    );
    for name in runtime_names.difference(&canonical_names) {
        panic!("the runtime ledger serves a method the canonical ledger does not declare: {name}");
    }
    for name in canonical_names.difference(&runtime_names) {
        assert!(
            gated_names.contains(name),
            "a canonical ledger method is missing from the runtime ledger without a feature gate: {name}"
        );
    }

    let runtime_actions: BTreeSet<&str> = entries
        .iter()
        .map(|(_, policy)| policy.authz_action)
        .collect();
    for action in runtime_actions.difference(&canonical_actions) {
        panic!(
            "the runtime ledger serves an authz action the canonical ledger does not declare: {action}"
        );
    }
    for action in canonical_actions.difference(&runtime_actions) {
        assert!(
            gated_actions.contains(action),
            "a canonical ledger action is missing from the runtime ledger without a gated row: {action}"
        );
    }

    let by_method: BTreeMap<&str, &medulla_capabilities::MethodPolicy> = entries
        .iter()
        .map(|(name, policy)| (*name, policy))
        .collect();
    let cells = manifest["policy_cells"].as_array().expect("policy cells");
    for cell in cells {
        if cell["source"].as_str() != Some("ledger") {
            continue;
        }
        let method = cell["method"].as_str().expect("cell method");
        let policy = *by_method.get(method).unwrap_or_else(|| {
            panic!("ledger cell names a method the runtime ledger does not serve: {method}")
        });
        assert_eq!(
            policy.authz_action,
            cell["action"].as_str().expect("cell action"),
            "cell {method}: the real authz action drifted from the committed cell"
        );
        assert_eq!(
            policy.mutates,
            cell["mutates"].as_bool().expect("cell mutates"),
            "cell {method}: the real mutates bit drifted from the committed cell"
        );
    }
}

/// The committed model file is the one the manifest pins (R001.3 content-hash
/// binding): the Lean policy model exists and carries the totality theorem.
#[test]
fn committed_model_carries_the_totality_theorem() {
    let manifest = manifest();
    let model_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../formal/models/identity_policy.lean"
    );
    let text = std::fs::read_to_string(model_path).expect("read the policy model");
    assert!(text.contains("theorem eid_policy_evaluation_is_total"));
    assert!(text.contains("inductive Decision"));
    assert!(text.contains("inductive AllowReason"));
    assert!(text.contains("inductive DenyReason"));
    let pinned = manifest["models"]["formal/models/identity_policy.lean"]
        .as_str()
        .expect("pinned model hash");
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(text.as_bytes());
    assert_eq!(
        hex::encode(digest),
        pinned,
        "the policy model on disk is not the model the manifest pins"
    );
}
