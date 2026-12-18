# Builder records and the Release artifact set

Provider: medulla MEDULLA-SDLC-R018.5
Provider: medulla MEDULLA-SDLC-R018.6
Provider: medulla MEDULLA-SDLC-R018.7
Provider: medulla MEDULLA-SDLC-R018.8
Consumer: arbora ARBORA-OPS-R853.3
Consumer: arbora ARBORA-OPS-R853.4
Consumer: arbora ARBORA-OPS-R853.5
Consumer: arbora ARBORA-OPS-R853.6
Consumer: arbora ARBORA-OPS-R853.7
Consumer: repository-manager RM-RELEASE-R010

## Wire shape

A builder record holds `id`, `targets` (target triples), `capabilities`, `host_class` (`owned` or `hosted`), `concurrency`, `toolchain_digest` (sha256 hex) and `state`. A target read takes one `target` and returns the active builders that list it, ordered by free concurrency.

A build job record extends the job record of `MEDULLA-SDLC-R018.4` with `builder`, `target`, `source_tree`, `toolchain_digest`, `log_digest` and `members`, a list of `{name, sha256, size}`. It holds digests and names only. A member name is `<group>/<file>` and never a path of the build host.

The artifact set read takes one Release and returns `required` and `optional` target lists and, per target, `state` (`complete`, `missing`, `failed` or `optional-absent`), the members, and a `repeat` field. `repeat` is `equal` or names the differing member when two passing builds of one target exist. The set is derived on each read.

## Refusal codes

- `BUILDER_UNKNOWN` for a record that names a builder the engine does not hold.
- `BUILDER_TOOLCHAIN_DIGEST_MISSING` for a builder with an empty or malformed toolchain digest.
- `BUILD_TARGET_UNSUPPORTED` for a build record whose target the builder does not list.
- `JOB_RECORD_BUILDER_MISMATCH` for a build record whose toolchain digest differs from the builder's.
- `JOB_RECORD_CREDENTIAL_PRESENT` for any record that carries a secret value.
- `RELEASE_ARTIFACT_SET_INCOMPLETE` for a publish while a required target has no passing build for the Release's source tree.
- `RELEASE_ARTIFACT_DIGEST_DIFFERS` for two passing builds of one target whose member digests differ.
- `TRANSITION_REFUSED` for an illegal builder state change.

## Authoritative types

- `crates/medulla-source-types/src/lifecycle.rs` builder and build job records.
- `crates/medulla-source-types/src/builder_machine.rs` `BuilderMachine`.

## Test vectors

- `crates/medulla-types/tests/lifecycle_records.rs::a_builder_record_needs_a_toolchain_digest_and_a_target_read_lists_only_active_builders`.
- `tests/sdlc/test_release_builders_served.py::test_a_publish_needs_every_required_target_and_an_optional_target_never_blocks_it`.

## Owner rows

- Provider: medulla MEDULLA-SDLC-R018.5, MEDULLA-SDLC-R018.6, MEDULLA-SDLC-R018.7 and MEDULLA-SDLC-R018.8.
- Consumer: arbora ARBORA-OPS-R853.3, ARBORA-OPS-R853.4, ARBORA-OPS-R853.5, ARBORA-OPS-R853.6 and ARBORA-OPS-R853.7.
- Consumer: repository-manager RM-RELEASE-R010.
