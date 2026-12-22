# Seam: the refusal of a delegation

Provider: medulla MEDULLA-IDENTITY-R742.1.1
Consumer: arbora ARBORA-A2A-R001.2.2

## Wire shape

The refusal holds the code and `missing_operations`, a sorted list of at most 64 registered scope names. The list is absent when the caller is not the delegator or when the rights could not be resolved. Arbora sends one request with the full set of operations and puts the names into `required_scopes` of its own refusal.

## Refusal codes

- `IDENTITY_DELEGATION_EXCEEDS_GRANTS`: the record names an operation that the roles of the principal do not grant.

## Authoritative types

- `crates/medulla-identity-core-types/src/identity.rs`: `IdentityRefusal`.

## Test vectors

- `crates/medulla-identity-core-types-store/src/tests/delegation_agent_run.rs::a_refused_delegation_names_only_the_missing_scopes` (planned).
