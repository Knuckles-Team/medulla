# MEDULLA-IDENTITY — Quickstart

The shortest served proofs of the identity, scope and metadata rows run against a locally served engine with locally signed credentials. No live identity provider or network is needed.

## Scenario

1. Start a served engine in `local` mode with one admin and write a node.
2. Transition the mode to `external` with no provider and check `IDENTITY_MODE_NO_IDP`; configure a provider, link the admin and transition; check that the older session refuses.
3. Write a `:RunScopePolicy` node and assemble with a candidate beyond it; check `SCOPE_EXCEEDS_POLICY`.
4. Share a node to `tenant`, revoke it, restart the engine and read as a second principal.

## Commands

Run the identity-mode journey (planned):

```text
uv run pytest tests/identity/test_identity_mode_served.py
```

Run the run-scope journey (planned):

```text
cargo test -p medulla-handler-decide plan_scope_is_bounded_by_policy
```

Run the share-and-restart journey (planned):

```text
uv run pytest tests/identity/test_share_restart_served.py
```

Run the existing scope-bound unit tests:

```text
cargo test -p medulla-isolation scope_bound
```

Run the existing tenancy and segment unit tests:

```text
cargo test -p medulla-identity-types tenancy segment
```

## Run the competitive-gap proofs (R770, R771, R772)

```text
cargo test -p medulla-persistence-tests --lib owner_not_name_prefix_is_the_tenant`.
cargo test -p medulla-kernel --lib shred_leaves_no_plaintext_marker
cargo test -p medulla-kernel --lib rewrap_does_not_block_reads`.
cargo test -p medulla-server --lib policy_retention_purges_hot_and_cold_without_promotion
cargo test -p medulla-server-auth --lib attribute_predicate_denies_and_is_fast`.
```

Each row passes when its bench receipt or test meets the numbers in its row.
