# MEDULLA-SDLC — Research

Governing plan: [plan.md](plan.md). Each entry resolves one Phase 0 unknown of the delivery rows (R019). The entries describe capabilities and techniques. A measurement on this platform replaces each starting value.

## 1. Which events reach a delivery

**Decision.** A delivery follows the proposals it opened. Every event on a followed proposal becomes an input of the delivery. Check and automated-reviewer events never resume an ended delivery. A person's event resumes an ended delivery after mandate revalidation.

**Technique.** Separate routing from authorization. A subscription of the delivery to its proposal routes events. The immutable mandate holds the authority. A follow-up therefore needs no new admission decision, and it grants no new scope. Deduplicate by the provider event ID, because code hosts redeliver events.

**Rejected.** A new admission decision for each follow-up. It costs a model call per comment and adds no safety, because the mandate already bounds the scope.

## 2. Which facts allow merge arming

**Decision.** The verdict is `arm` only with five facts: the delivery opened the proposal, every required gate passed on the head, the required check passed on the head, an owner approval names the head commit, and the change size stays under a ceiling. A moved head or a change request gives `disarm`. The platform principal never merges.

**Technique.** Bind the approval to the head commit digest, not to the proposal. A later push then voids the approval without a second rule. Ask the code host to arm with an expected head, so a race between push and arming fails closed. Withdraw arming before each push.

**Starting value.** The change-size ceiling starts at 400 changed lines. The value covers a typical row with its test.

## 3. How many automated review rounds to address

**Decision.** A delivery addresses at most three rounds per automated reviewer and proposal. A round is one distinct review run, keyed by its run identifier, not one comment.

**Technique.** Treat automated review as fallible input. Verify each finding against the code before a change. Resolve a fixed finding's thread without a reply. Answer a declined finding once with a reason. Count rounds across assignments and restarts, so a new run does not reset the budget.

**Starting value.** Three rounds. Person reviews have no limit.

## 4. How to recover after a restart

**Decision.** An assignment whose lease expired ends as `host_restarted`. A new assignment starts with a recovery note. The note lists each recorded outside effect and its receipt state.

**Technique.** Record each outside effect before it runs and record its receipt after it runs. An effect without a receipt is uncertain. Reconcile it against the code host before any retry. Move unread inputs to the new assignment exactly once.

## 5. How an owner gains trust before unprompted delivery

**Decision.** In mode `development` the loop records `would_dispatch` for an unprompted slice and starts nothing. The owner reads these records and then approves promotion to `evolving`.

**Technique.** Run the decision in shadow before it acts. The shadow record holds the same evidence as a real dispatch, so the owner can compare it with the work the owner would choose.

## 6. Which generated artifacts are committed, who consumes them, and where each is produced (MEDULLA-SDLC-R020.1)

Inventory of every ledger entry and every tracked file with a generated header or a
rewrite-and-compare test, as of this change. Decision: produce each at its point of use or
delete it; replace a snapshot that only diffs against itself with a test of the property.

| Path | Generator | Consumer | Why it was committed | Decision |
|------|-----------|----------|----------------------|----------|
| `clients/go/medulla_method_codec.wasm` | `scripts/build_method_codec_wasm.py` | Go client `//go:embed` (tests in CI) | embed cannot reach outside the module | built in CI and release before `go test`; gitignored |
| `clients/js/medulla_method_codec.wasm` | same | JS client at load time (tests in CI) | no build step in the package | built in CI and release before `npm test`; gitignored |
| `.config/generated-artifacts.toml`, `scripts/generated_artifacts.py` | hand pins | sanitizer exemption, `--check` | pinned the two wasm copies | deleted with the copies |
| `crates/medulla-core/ontology/decision.ttl`, `decision.shapes.ttl` | decision ontology generator | engine schema sources (`include_str!`) | read at compile time | `medulla-graph-schema-sources/build.rs` renders into `OUT_DIR` |
| `tests/fixtures/wire_vectors/*.json` (rewrite switch only; no file tracked) | wire-vector test | the test itself | compare-to-self | computed and asserted in the test |
| `tests/fixtures/method_policy_registry_v1.json` | none (hand snapshot) | one golden test | compare-to-self | deleted; the computed test already asserts the rows |
| `docs/operations/owner-store-formats.md` | `gen_owner_store_formats` example | runbook link | operator reference | example prints it on demand; test asserts the rendering |
| `docs/reference/skill-graph.generated.md` | cross-repo skill-graph builder | docs nav only | slice of a corpus published elsewhere | deleted; no in-repo consumer |
| `docs/concept_reservations.yaml` | external concept tool | nobody in this repository | aggregate of fragments | deleted |

Not generated, kept: `medulla/generated/*.py` (hand-maintained wire models; the directory name
is historical), `tests/fixtures/decision/assembly_golden.json` (cross-language input the Python
verifier reads; it changes only with a record-version change), insta plan snapshots and numeric
reference fixtures (expected outputs, not derived copies), and `vendor/` upstream sources.

### R022 census of the scripts directory (lane scripts-a, 2026-11-07)

Helper modules imported by name (_git_subprocess_env, rust_*, method_*, third_party_sources, scanner_contract) show callers by file name only and may read none; they move with their importers.

Destinations: pipelines mode (generic check, PIPE- row + hook mode), crate test / xtask (engine-specific check), xtask (wheel/sdist, build/release tooling), B (Rust-lexer stack, lane B), C (exact campaigns, lane C), delete-as-dead (no caller in pre-commit, CI, docs or other scripts). Callers lists files outside `scripts/` and `specs/` first, then scripts that call it.

| Destination | Entries | Bytes |
|---|---|---|
| B | 24 | 470878 |
| C | 8 | 323475 |
| crate test / xtask | 6 | 48038 |
| delete-as-dead | 9 | 48079 |
| pipelines mode | 29 | 433050 |
| xtask (build/release/bench tooling) | 41 | 357545 |
| xtask (wheel/sdist) | 8 | 92106 |
| total | 125 | 1773171 |

| Entry | Destination | Callers | Bytes |
|---|---|---|---|
| `_git_subprocess_env.py` | pipelines mode | none | 4952 |
| `_kernel_build.py` | xtask (build/release/bench tooling) | scripts/build_numeric_kernel.py, scripts/build_pyengine_kernel.py | 5478 |
| `bench_gate.py` | xtask (build/release/bench tooling) | .github/workflows/ci.yml, Cargo.toml, architecture/component-registry.yml, benches/r613_finance_primitives.rs, | 9430 |
| `bench_helix_compare.py` | xtask (build/release/bench tooling) | architecture/component-registry.yml, docs/benchmarks-helix.md, scripts/helix_compare/__init__.py, tests/test_b | 6181 |
| `bench_scale.py` | xtask (build/release/bench tooling) | CONTRIBUTING.md, docs/benchmarks.md, tests/test_bench_scale_internal.py, tests/test_bench_scale_smoke.py | 11519 |
| `bench_transport.py` | xtask (build/release/bench tooling) | CONTRIBUTING.md, benches/pyo3_inprocess_vs_uds_bench.rs, docs/architecture/scaling_program.md, docs/architectu | 3504 |
| `bootstrap.sh` | pipelines mode | .claude/hooks/session-start.sh, .config/pre-commit.yaml, AGENTS.md, CONTRIBUTING.md, scripts/check_cargo_advis | 2557 |
| `bounded_test_runner.py` | xtask (build/release/bench tooling) | scripts/all_features_validation_gate.sh, scripts/constrained_parallelism_gate.sh, tests/test_bounded_test_runn | 24199 |
| `build_method_codec_wasm.py` | xtask (build/release/bench tooling) | .github/workflows/ci.yml, .github/workflows/release.yml, Cargo.toml, architecture/component-registry.yml, clie | 10966 |
| `build_numeric_kernel.py` | xtask (build/release/bench tooling) | .config/pre-commit.yaml, .github/workflows/ci.yml, docs/benchmarks-helix.md, scripts/check_mounted_kernel.py | 717 |
| `build_pyengine_kernel.py` | xtask (build/release/bench tooling) | .github/workflows/ci.yml | 757 |
| `build_release_server.sh` | xtask (build/release/bench tooling) | .github/actions/folded-wheel/action.yml, .github/actions/server-binary/action.yml, Cargo.toml, medulla/skills/ | 2182 |
| `cargo_test_rescue.py` | xtask (build/release/bench tooling) | .github/workflows/ci.yml, .github/workflows/medulla-release-recovery.yml, architecture/component-registry.yml, | 8715 |
| `certify_exact_fault_restart.py` | C | .config/pre-commit.yaml, docs/operations/exact-fault-restart-certification.md, scripts/certify_exact_performan | 51718 |
| `certify_exact_knowledge_batch.py` | C | docs/operations/exact-release-campaigns.md, protocols/performance/v1/scenarios.json, scripts/check_exact_relea | 14365 |
| `certify_exact_multimodal.py` | C | docs/operations/exact-release-campaigns.md, scripts/check_exact_release_campaigns.py, tests/test_certify_exact | 56690 |
| `certify_exact_performance.py` | C | docs/performance_certification.md, tests/test_exact_performance_certification.py | 124345 |
| `certify_exact_protocol_authorization.py` | C | docs/operations/exact-release-campaigns.md, scripts/bench_scale.py, scripts/certify_exact_fault_restart.py, sc | 22951 |
| `certify_exact_reasoning_repair.py` | C | docs/operations/exact-release-campaigns.md, scripts/check_exact_release_campaigns.py, tests/test_exact_release | 24822 |
| `check_canonical_property_schema.py` | B | .config/pre-commit.yaml, docs/architecture/canonical-property-schema.md | 6837 |
| `check_cargo_advisories.sh` | pipelines mode | .config/cargo-audit-allow.txt, .config/deny.toml, .config/pre-commit.yaml, .github/workflows/ci.yml, CHANGELOG | 6458 |
| `check_cluster_extras_affected_lint.py` | crate test / xtask | .config/pre-commit.yaml, architecture/component-registry.yml, tests/test_check_cluster_extras_affected_lint.py | 12308 |
| `check_complexity_staged.py` | B | .config/pre-commit.yaml, architecture/component-registry.yml, scripts/check_tracked_privacy.py, scripts/report | 36369 |
| `check_crate_graph.py` | pipelines mode | .specify/memory/constitution.md | 5885 |
| `check_crates_io_only.py` | pipelines mode | .config/pre-commit.yaml | 6200 |
| `check_current_only_architecture.py` | B | .config/pre-commit.yaml, crates/medulla-server-served-tests/src/tests.rs, docs/architecture/epistemic-os-harde | 20188 |
| `check_decide_budgets.py` | crate test / xtask | .github/workflows/nightly-decide-budgets.yml, .github/workflows/nightly-finance-budgets.yml, architecture/comp | 2992 |
| `check_dispatch_decomposition.py` | delete-as-dead | none | 14380 |
| `check_dupehound.py` | pipelines mode | .config/pre-commit.yaml, docs/architecture/code-intelligence.md, docs/operations/dupehound-census.md, scripts/ | 18029 |
| `check_dupehound_census.py` | pipelines mode | docs/operations/dupehound-census.md, tests/test_dupehound_census.py | 71843 |
| `check_duplication.py` | pipelines mode | .config/pre-commit.yaml, docs/architecture/code-intelligence.md, tests/test_contract_landed_rows.py, tests/tes | 38328 |
| `check_durable_table_registration.py` | B | .config/pre-commit.yaml, scripts/source_gate_scope.py, tests/test_durable_table_registration_census.py | 15495 |
| `check_epistemic_operations_protocol.py` | B | .config/pre-commit.yaml, .github/workflows/ci.yml, crates/medulla-result-types/src/epistemic_operations_ext.rs | 24544 |
| `check_exact_fault_restart_harness.py` | C | .config/pre-commit.yaml, docs/operations/exact-fault-restart-certification.md, tests/test_exact_fault_restart_ | 16559 |
| `check_exact_release_campaigns.py` | C | .config/pre-commit.yaml, docs/operations/exact-release-campaigns.md | 12025 |
| `check_fanout_host_groups.py` | crate test / xtask | .config/fanout-host-groups.yml, architecture/component-registry.yml | 4935 |
| `check_integration_baseline.py` | crate test / xtask | .config/pre-commit.yaml, tests/integration_failure_baseline.txt | 12717 |
| `check_kiss_census.py` | pipelines mode | .config/pre-commit.yaml, docs/quality-gate-terms.md, tests/test_kiss_fork.py, tests/test_scanner_distribution. | 9812 |
| `check_kiss_staged.sh` | B | .config/kiss.toml, .config/pre-commit.yaml, docs/quality-gate-terms.md, scripts/kiss_diff_scope.py, tests/test | 18820 |
| `check_mint_lease_call_sites.py` | B | .config/pre-commit.yaml, crates/medulla-isolation/src/isolation/policy_lease.rs, tests/test_architecture_gate_ | 13422 |
| `check_no_pyo3.sh` | pipelines mode | CONTRIBUTING.md, Cargo.toml, architecture/component-registry.yml, crates/medulla-numeric/Cargo.toml, crates/me | 6475 |
| `check_orphan_modules.py` | B | .config/kiss.toml, .config/pre-commit.yaml, tests/test_orphan_modules_gate.py | 13747 |
| `check_p2_analytics_reasoning_architecture.py` | B | .config/pre-commit.yaml, docs/architecture/distributed-analytics-reasoning.md, tests/test_e1_guard_wiring.py,  | 10082 |
| `check_p2_modality_architecture.py` | B | .config/pre-commit.yaml, CHANGELOG.md, crates/medulla-modality/README.md, docs/architecture/modality_serving.m | 9368 |
| `check_persisted_mutation_contract.py` | B | .config/pre-commit.yaml, docs/architecture/distributed-analytics-reasoning.md, docs/architecture/mutation_batc | 83777 |
| `check_pinned_reference_resolution.py` | B | .config/pre-commit.yaml, tests/test_ci_change_scope.py | 28703 |
| `check_public_specs.py` | pipelines mode | .config/pre-commit.yaml | 12902 |
| `check_registry_test_ownership.py` | pipelines mode | .config/pre-commit.yaml, architecture/component-registry.yml, tests/test_check_registry_test_ownership.py, tes | 6572 |
| `check_rust_arch_lint.py` | B | .config/pre-commit.yaml, architecture/component-registry.yml, tests/test_arch_lint_policy.py, tests/test_scann | 27971 |
| `check_rustfmt_scope.py` | pipelines mode | .config/pre-commit.yaml, .mergequeue.yaml, tests/test_rustfmt_scope.py | 10202 |
| `check_sdist_completeness.py` | xtask (wheel/sdist) | .github/workflows/release.yml, tests/test_normal_release_publication.py, tests/test_release_full_wheel_contrac | 8164 |
| `check_sole_write_envelope.py` | pipelines mode | .config/pre-commit.yaml, .github/workflows/ci.yml, tests/test_sole_write_envelope.py | 4246 |
| `check_tracked_privacy.py` | pipelines mode | .config/pre-commit.yaml, crates/medulla-protocol-types/src/change_envelope.rs, scripts/security/check_secret_h | 57549 |
| `check_universal_read_rls.py` | B | .config/pre-commit.yaml, .github/workflows/ci.yml, crates/medulla-h-graph/src/graph_ops/terminal.rs, crates/me | 37252 |
| `check_wheel_completeness.py` | xtask (wheel/sdist) | .config/pre-commit.yaml, .github/actions/folded-wheel/action.yml, .github/workflows/ci.yml, .github/workflows/ | 15295 |
| `check_wheel_privacy.py` | xtask (wheel/sdist) | .config/pre-commit.yaml, .github/actions/folded-wheel/action.yml, .github/workflows/ci.yml, scripts/check_trac | 16431 |
| `ci_affected_crates.py` | crate test / xtask | .github/workflows/ci.yml, architecture/component-registry.yml, tests/test_ci_affected_crates.py | 8565 |
| `ci_change_scope.py` | crate test / xtask | .github/workflows/ci.yml, architecture/component-registry.yml, tests/test_ci_change_scope.py | 6521 |
| `ci_parity.sh` | pipelines mode | .config/pre-commit.yaml, AGENTS.md, medulla/skills/medulla-development/SKILL.md, scripts/check_cluster_extras_ | 1401 |
| `compare_wheel_reproducibility.py` | xtask (wheel/sdist) | .github/workflows/medulla-release-recovery.yml, .github/workflows/release.yml, .github/workflows/repro-diagnos | 15703 |
| `configure_arm64_linker.sh` | xtask (build/release/bench tooling) | .github/actions/release-maturin/action.yml, .github/workflows/arm64-linker-probe.yml, tests/test_arm64_linker. | 1588 |
| `configure_macos_linker.sh` | xtask (build/release/bench tooling) | .github/workflows/ci.yml, .github/workflows/macos-release-probe.yml, .github/workflows/release.yml, tests/test | 1341 |
| `configure_rust_path_remap.py` | xtask (build/release/bench tooling) | .github/workflows/arm64-linker-probe.yml, .github/workflows/ci.yml, .github/workflows/macos-release-probe.yml, | 21576 |
| `constrained_parallelism_gate.sh` | xtask (build/release/bench tooling) | .config/pre-commit.yaml, tests/integration_failure_baseline.txt, tests/test_bounded_test_runner_contract.py, t | 20939 |
| `dupehound_ledger.py` | pipelines mode | .config/dupehound-distinct.toml, architecture/component-registry.yml, tests/test_dupehound_ledger.py | 15143 |
| `fetch_onnxruntime.sh` | xtask (build/release/bench tooling) | .github/workflows/ci.yml, .github/workflows/medulla-release-recovery.yml, crates/medulla-tts-piper/tests/piper | 1537 |
| `fetch_server_binary.py` | xtask (build/release/bench tooling) | .github/actions/folded-wheel/action.yml, .github/actions/server-binary/action.yml | 2004 |
| `fetch_sqlite3.sh` | xtask (build/release/bench tooling) | .github/workflows/ci.yml, crates/medulla-h-txn/src/sqlite_file.rs, crates/medulla-sqlite-format/tests | 1651 |
| `fetch_whisper_test_fixture.sh` | xtask (build/release/bench tooling) | .github/workflows/ci.yml, crates/medulla-asr-whisper/src/abort_bridge.rs, crates/medulla-asr-whisper/tests/rea | 1933 |
| `gate_base_ref.sh` | pipelines mode | .config/pre-commit.yaml, tests/test_gate_base_ref.py | 796 |
| `helix_compare` | xtask (build/release/bench tooling) | architecture/component-registry.yml, crates/medulla-plan/benches/filtered_rank.rs, docs/benchmarks-helix.md, s | 56636 |
| `inject_numeric_kernel.py` | xtask (build/release/bench tooling) | .github/actions/folded-wheel/action.yml, .github/workflows/ci.yml, CHANGELOG.md, architecture/component-regist | 6660 |
| `inject_ontology.py` | xtask (build/release/bench tooling) | .github/actions/folded-wheel/action.yml, .github/workflows/ci.yml, CHANGELOG.md, build_backend.py, medulla/ont | 3939 |
| `inject_pyengine.py` | xtask (build/release/bench tooling) | architecture/component-registry.yml, crates/medulla-pyengine/src/lib.rs, docs/architecture/unified-inprocess-e | 7347 |
| `inject_server_binary.py` | xtask (build/release/bench tooling) | .github/actions/folded-wheel/action.yml, medulla/skills/medulla-development/SKILL.md, scripts/build_release_se | 3280 |
| `install_scanners.sh` | pipelines mode | .config/pre-commit.yaml, scripts/bootstrap.sh, tests/test_arch_lint_policy.py, tests/test_kiss_fork.py, tests/ | 3140 |
| `kiss_config_keys.py` | pipelines mode | .config/kiss.toml, architecture/component-registry.yml, scripts/check_kiss_staged.sh, tests/test_kiss_hook_con | 3302 |
| `kiss_diff_scope.py` | B | architecture/component-registry.yml, docs/quality-gate-terms.md, scripts/check_kiss_staged.sh, tests/test_kiss | 11030 |
| `kiss_fork.py` | pipelines mode | architecture/component-registry.yml, docs/quality-gate-terms.md, scripts/check_kiss_staged.sh, scripts/install | 3177 |
| `list_scanner_sources.py` | pipelines mode | .config/pre-commit.yaml, scripts/check_kiss_census.py | 3144 |
| `medulla_coverage_report.sh` | xtask (build/release/bench tooling) | scripts/check_tracked_privacy.py, scripts/medulla_coverage_zero_report.py | 6859 |
| `medulla_coverage_zero_report.py` | xtask (build/release/bench tooling) | scripts/medulla_coverage_report.sh | 24997 |
| `method_families.py` | B | architecture/component-registry.yml | 2502 |
| `method_policy_inventory.py` | B | tests/test_method_policy_registry.py | 16206 |
| `normalize_wheel_build_paths.py` | xtask (wheel/sdist) | .config/pre-commit.yaml, .github/actions/folded-wheel/action.yml, .github/workflows/ci.yml, build_backend.py,  | 13231 |
| `normalize_wheel_sbom.py` | xtask (wheel/sdist) | .config/pre-commit.yaml, .github/actions/folded-wheel/action.yml, .github/workflows/ci.yml, build_backend.py,  | 16311 |
| `prebuild_macos_bins.sh` | xtask (build/release/bench tooling) | .github/workflows/macos-release-probe.yml, scripts/probe_macos_release.py | 921 |
| `probe_arm64_linker.sh` | xtask (build/release/bench tooling) | .github/workflows/arm64-linker-probe.yml, tests/test_arm64_linker.py | 5949 |
| `probe_macos_release.py` | xtask (build/release/bench tooling) | .github/workflows/macos-release-probe.yml | 9688 |
| `promote_engine.sh` | xtask (build/release/bench tooling) | Cargo.toml, docs/deploy/binary_promotion.md, medulla/skills/medulla-deploy/ | 5172 |
| `push_gate_evidence.py` | pipelines mode | .config/pre-commit.yaml, architecture/component-registry.yml, docs/architecture/index.md, docs/architecture/pu | 41493 |
| `python_suite_artifact.sh` | xtask (build/release/bench tooling) | .github/workflows/ci.yml, tests/test_release_python_suite_contract.py | 1398 |
| `raft_cpu_load.py` | xtask (build/release/bench tooling) | scripts/validate-raft-cluster.sh, tests/test_validate_raft_cluster.py | 8403 |
| `recovery` | xtask (build/release/bench tooling) | .github/workflows/medulla-arm64-recovery.yml, .github/workflows/medulla-release-recovery-dispatch.yml, .github | 3706 |
| `release_build_metadata.py` | xtask (build/release/bench tooling) | .github/workflows/medulla-release-x86.yml, tests/test_normal_release_publication.py | 2330 |
| `release_publication_recovery.json` | xtask (build/release/bench tooling) | .github/workflows/release-publication-recovery.yml, tests/test_release_publication_recovery.py | 2035 |
| `release_publication_recovery.py` | xtask (build/release/bench tooling) | .github/workflows/release-publication-recovery.yml, architecture/component-registry.yml, tests/test_release_fu | 10025 |
| `release_wheel_smoke.sh` | xtask (build/release/bench tooling) | .github/workflows/ci.yml, .github/workflows/medulla-release-x86.yml, .github/workflows/release.yml, tests/test | 2171 |
| `report_complexity_terms.py` | B | .config/pre-commit.yaml, docs/quality-gate-terms.md | 6033 |
| `rust_callgraph.py` | B | scripts/check_p2_modality_architecture.py, scripts/check_universal_read_rls.py | 4117 |
| `rust_context.py` | B | none | 12606 |
| `rust_exhaustive_match.py` | B | architecture/component-registry.yml, crates/medulla-sql-lang/src/sql/classify.rs, docs/quality-gate-terms.md,  | 15925 |
| `rust_lexer.py` | B | architecture/component-registry.yml, scripts/check_kiss_staged.sh, tests/test_ci_change_scope.py, tests/test_k | 21245 |
| `rust_module_tree.py` | B | scripts/check_kiss_staged.sh, tests/test_architecture_gate_source_universe.py, tests/test_ci_change_scope.py,  | 30574 |
| `scanner_contract.py` | pipelines mode | scripts/check_dupehound_census.py, scripts/check_kiss_staged.sh, tests/test_kiss_staged.py | 20606 |
| `security` | pipelines mode | .config/dupehound-distinct.toml, .config/pre-commit.yaml, .config/repo-layout.toml, .config/security/security- | 37496 |
| `security_sanitizer.py` | pipelines mode | .config/pre-commit.yaml, tests/test_security_sanitizer_contract.py | 14102 |
| `sibling_gate.py` | delete-as-dead | none | 3081 |
| `soak_scale.py` | xtask (build/release/bench tooling) | docs/benchmarks-soak.md, tests/test_batch_binary_client.py | 39144 |
| `sole_write_envelope.allow` | pipelines mode | scripts/check_sole_write_envelope.py, tests/test_sole_write_envelope.py | 649 |
| `source_gate_scope.py` | B | none | 4065 |
| `strip_wheel_executables.py` | xtask (wheel/sdist) | .github/actions/folded-wheel/action.yml, .github/workflows/ci.yml, architecture/component-registry.yml, pyproj | 2404 |
| `third_party_sources.py` | pipelines mode | .config/third-party-sources.toml | 13620 |
| `validate-raft-cluster.sh` | xtask (build/release/bench tooling) | crates/medulla-raft-xshard/src/xshard_modality_harness.rs, docs/architecture/m2_raft_status.md, docs/architect | 5644 |
| `validate_cccc_census.py` | pipelines mode | .config/pre-commit.yaml, docs/quality-gate-terms.md, tests/test_scanner_distribution.py | 12971 |
| `verify_release_tag.py` | xtask (build/release/bench tooling) | .github/actions/publish-distribution/action.yml, docs/development/pypi-tombstones.md, tests/test_normal_releas | 1614 |
| `wheel_privacy_gate.sh` | xtask (wheel/sdist) | .config/pre-commit.yaml, Cargo.toml | 4567 |

## Grounding

- Lifecycle routing: `crates/medulla-server-router/src/dispatch/router.rs:189` registers the `sdlc` plane handler, and `crates/medulla-server-router-arms-request-boundary/src/dispatch/router/sdlc.rs:92` (`dispatch_sdlc_methods`) serves MEDULLA-SDLC-R002.3, MEDULLA-SDLC-R005.3 and MEDULLA-SDLC-R006.3.
- Edge derivation: `crates/medulla-core-lifecycle/src/lifecycle/derive.rs` (`derive_lifecycle_edges`) and `crates/medulla-core-lifecycle/src/lifecycle/accept.rs` (`accept_changeset_edges`) own MEDULLA-SDLC-R001.2 and MEDULLA-SDLC-R001.3.
- Changeset accept hook: `crates/medulla-server-graph/src/dispatch/changeset_lifecycle.rs:493` (`accept_edges`) writes the derived edges (MEDULLA-SDLC-R001.3).
- Defect machine: `crates/medulla-source-types/src/lifecycle.rs:1293` (`DefectStatus`) and the writes at `crates/medulla-core-lifecycle/src/lifecycle/defect.rs` and line 157 (MEDULLA-SDLC-R030.3).
- Defect transitions served: `crates/medulla-source-types/src/lifecycle.rs:1588` (`handle_transition_defect`) answers MEDULLA-SDLC-R003.4.
- Triage kernel: `crates/medulla-decision-outcome-types/src/decision/defect_triage.rs:252` (`decide_triage`) owns MEDULLA-SDLC-R004.8.
- Spec status: `crates/medulla-core-lifecycle/src/lifecycle/status.rs` (`derive_spec_status`) and line 176 (`answer_spec_status`) own MEDULLA-SDLC-R005.2.
- Trace: `crates/medulla-core-lifecycle/src/lifecycle/trace.rs` (`lifecycle_trace`) and `crates/medulla-source-types/src/lifecycle.rs:1873` (`handle_lifecycle_trace`) own MEDULLA-SDLC-R006.2 and MEDULLA-SDLC-R006.7.
- Spec artifacts: `crates/medulla-compute-assemble/src/parser/spec_artifacts.rs:121` (`parse_spec_dir`) owns MEDULLA-SDLC-R014.1.
- Contract and bundle projection: `crates/medulla-h-ingest/src/source_ingestion/spec_projection.rs:400` (`project_contracts`) and line 495 (`project_bundles`) back MEDULLA-SDLC-R014.4 and MEDULLA-SDLC-R018.1.
- Delivery mandate: `crates/medulla-sdlc/src/lifecycle/delivery/mandate.rs:16` (`revalidate_mandate`) backs MEDULLA-SDLC-R019.6.
- Policy resolution: `crates/medulla-decision-policy/src/policy.rs:93` (`resolve_policy`) backs MEDULLA-SDLC-R006.7.
- Served filing: `crates/medulla-server-router-arms-request-boundary/src/dispatch/router/sdlc.rs:787` (`file_defect`) and `crates/medulla-core-lifecycle/src/lifecycle/defect.rs` (the new id) ground C-5 and MEDULLA-SDLC-R003.3.
- Triage read: `crates/medulla-h-decide-base/src/decide/triage_read.rs:105` matches a defect by id only, which grounds C-6 and MEDULLA-SDLC-R004.3.
- Served spec index: `crates/medulla-h-ingest/src/source_ingestion/spec_projection.rs:2017` passes `Unresolved::Skip`, and line 2238 drops removal operations (C-9).
- Refusal codes: every `Refuses:` code is in the engine refusal tables or already named in its row, for example `DEFECT_TRANSITION_ILLEGAL` of MEDULLA-SDLC-R003.4.
- Workspace kind: `crates/medulla-source-types/src/lifecycle.rs:101` (`LifecycleKind`) is the closed kind set that MEDULLA-SDLC-R040.1 extends.
- Workspace facts: `crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs:528` (`SourceIngest`) carries the batches of MEDULLA-SDLC-R040.2; the connector pack contract of MEDULLA-TYPED-PACKS-R102 types them.
- Workspace trace: `crates/medulla-core-lifecycle/src/lifecycle/trace.rs:18` (`lifecycle_trace`) walks the edges that MEDULLA-SDLC-R040.2 adds.

## Assumptions

- A-1: A row whose code refuses nothing coded says `Refuses: none`. Status: resolved-by-fact `crates/medulla-core-lifecycle/src/lifecycle/status.rs:111`. Decision: `derive_spec_status` has no error path, so MEDULLA-SDLC-R005.2 refuses nothing.
- A-2: A `planned` or `new` marker in a row may lag the code. Status: decided D-1. Decision: the clauses follow the code, and the markers stay for the owning lane to clear.
- A-3: A `Depends:` line below a row was the row author's intent. Status: decided D-2. Decision: each such line moved into its row cell, merged with the short-form IDs the cell already held.
- A-4: A failure-mode cell cites only rows of this spec. Status: decided D-4. Decision: cells that need another spec's row name the nearest row of this spec.
- A-5: The host owns process state and the engine owns the stored workspace state. Status: decided D-7. Decision: the host reports state snapshots and the engine derives the event and applies it through one machine.

## Gap sweep

- crud: MEDULLA-SDLC-R002.7, MEDULLA-SDLC-R002.8, MEDULLA-SDLC-R003.2, MEDULLA-SDLC-R040.1
- consumers: MEDULLA-SDLC-R031, MEDULLA-SDLC-R019.17, MEDULLA-SDLC-R040
- config: MEDULLA-SDLC-R004.7, MEDULLA-SDLC-R006.7
- docs: MEDULLA-SDLC-R020.1
- observability: MEDULLA-SDLC-R006.5, MEDULLA-SDLC-R003.5
- security-privacy: MEDULLA-SDLC-R019.14, MEDULLA-SDLC-R017.4
- performance: MEDULLA-SDLC-R006.6, MEDULLA-SDLC-R001.6, MEDULLA-SDLC-R014.13
- deploy: MEDULLA-SDLC-R002.3, MEDULLA-SDLC-R002.7
- non-goals: n/a: the retired rows record what moved out, for example MEDULLA-SDLC-R011 and MEDULLA-SDLC-R012.4

## Contradictions

- same-repo: C-1, C-2, C-3, C-4, C-5, C-6, C-7, C-8, C-9, C-10, C-11, C-12, C-13, C-14
- cross-repo-index: none found; every foreign `Depends:` ID of this spec is in the cross-repository row index or in this repository's specs
- constitution: none found; the benches of MEDULLA-SDLC-R005.6 and MEDULLA-SDLC-R006.6 are absent, but each row still names its budget and bench, as article R-III asks
- ecosystem-boundaries: none found; research and pull-request calls reach connectors through arbora, for example MEDULLA-SDLC-R016.3 and MEDULLA-SDLC-R017.8
- C-1: Rows cited router files that moved. Resolution: resolved `crates/medulla-server-router-arms-request-boundary/src/dispatch/router/sdlc.rs:92`; the rows now name that file, `changeset_lifecycle.rs` in `medulla-server-graph`, and `router.rs:189`.
- C-2: Rows cited stale line numbers, for example `DefectStatus` at `lifecycle.rs:378`. Resolution: resolved `crates/medulla-source-types/src/lifecycle.rs:1293`; the rows now cite the current lines.
- C-3: MEDULLA-SDLC-R001.3 says an edge to an absent record drops. The code stores an `UnresolvedReference` node that waits. Resolution: decided D-3; see `crates/medulla-server-graph/src/dispatch/changeset_lifecycle.rs:493`.
- C-4: MEDULLA-SDLC-R002.3 names the node `deployment:<digest>`. The code hashes environment, workload, image digest and start time. MEDULLA-SDLC-R002.4 refuses a repeat, but a byte-identical repeat replays. Resolution: decided D-3.
- C-5: MEDULLA-SDLC-R030.1 lets a rejected defect reopen through D09. `DefectBook::find` never matches a rejected defect, so a filing creates a new defect. The new id counts the visible defects of the repository. Concurrent filings, a defect of another tenant or the read cap can therefore mint an existing `defect:<repo>/<id>`. MEDULLA-SDLC-R003.3 calls that node id graph-unique. Resolution: decided D-3; reported to the orchestrator as a defect.
- C-6: MEDULLA-SDLC-R004.3 reads a defect by id only, across every repository of a graph. The decision record commits before the separate edge batch. Resolution: decided D-3; reported to the orchestrator.
- C-7: MEDULLA-SDLC-R006.4 and MEDULLA-SDLC-R017.2 name `LIFECYCLE_KIND_UNKNOWN` and `PROPOSAL_KIND_UNKNOWN`. The served decode fails earlier through serde. Resolution: decided D-3; the codes stay because the rows name them.
- C-8: MEDULLA-SDLC-R014.4, MEDULLA-SDLC-R014.6.1 and MEDULLA-SDLC-R018.1 expect served contract and bundle projection. `project_contracts` and `project_bundles` have no production caller. Resolution: decided D-3.
- C-9: MEDULLA-SDLC-R012.2, MEDULLA-SDLC-R014.2 and MEDULLA-SDLC-R014.12.1 expect removals and unresolved refusals. The served index skips both. Resolution: decided D-3.
- C-10: MEDULLA-SDLC-R019.6 names `MANDATE_REVOKED`, which the served arm never returns. MEDULLA-SDLC-R019.14 names `lifecycle:write` for reads that need `lifecycle:read`. Resolution: decided D-3.
- C-11: MEDULLA-SDLC-R030.3 names the events Fire and File. The code's `DefectEvent` has one event per edge, and the served path maps `TRANSITION_REFUSED` to `DEFECT_TRANSITION_ILLEGAL`. Resolution: decided D-3.
- C-12: MEDULLA-SDLC-R006.7 says `resolve_policy` is `pub(super)` today. The function already lives in the decision policy crate. Resolution: resolved `crates/medulla-decision-policy/src/policy.rs:93`.
- C-13: MEDULLA-SDLC-R007 calls the scanners pre-commit hooks. Four of the five hooks run only in the manual stage. MEDULLA-SDLC-R009 projects under `IndexRepository`, not `SourceIngest`. Resolution: decided D-3.
- C-14: MEDULLA-SDLC-R040.1 stores no Absent state, while the host lifecycle lists Absent. Resolution: decided D-7.

## Decisions

- D-1: Status markers stay as written. Status is computed, so this lane adds clauses and fixes paths only.
- D-2: A stray `Depends:` line is the author's dependency. It merges with the cell's own IDs, and a rollup target yields to a more specific child.
- D-3: Where a row and its code disagree on behaviour, the clauses describe the code. The row text keeps the specified behaviour for the owning lane.
- D-4: A failure-mode cell names a row of this spec or an `n/a` reason. The spec standard resolves only those references.
- D-5: The stray `Depends:` line below MEDULLA-SDLC-R014.6.2 repeated the list of MEDULLA-SDLC-R014.6. That list stays with MEDULLA-SDLC-R014.6, its rollup.
- D-6: A cell with no guard in the code says `n/a: no guard exists` and names its contradiction. It never cites a row that does not cover the failure.
- D-7: A workspace record starts in the state of its first fact, because no record exists before it. The host state Absent is the lack of a record.
- D-8: The host reports snapshots of the nine-field seam, and the engine uses the host event names. Reason: the host row `RM-WORKSPACE-HOST-R009.2` reads `workspace_list` snapshots.

- D-9: The size of a row is the count of distinct files its tasks name. Reason: the standard forbids a typed time or effort size, and the task cards already name the files. Rejected: a typed size field.
- D-10: Owner priority is a field of `Goal`. Reason: a goal already targets rows and is written by a person. Rejected: a priority column in requirements.md, because it would churn specs and conflict in merges.
- D-11: Two slots exist, `next` and `following`. Reason: a longer plan changes before it is used. Rejected: a dated roadmap.
- D-12: The release sign-off is a governed action bound to the artifact digests. Reason: one approval record exists for every kind. Rejected: a second approval flag on the release.
- D-13: Release order is computed from row and package edges. Reason: a fixed list of repositories goes stale. Rejected: a train order in a file.

## Alternatives

- Rewrite each disagreeing row to match the code. Rejected: that changes a specified behaviour without its owner.
- Drop the stray `Depends:` lines. Rejected: they carried the author's dependency graph.
- Invent codes for uncoded refusals. Rejected: a `Refuses:` code must exist in the engine tables or the row text.
- Keep workspace state only in the connector. Rejected: the trace from a workspace to its verdicts needs one graph record.
- Add a new store for workspaces. Rejected: the lifecycle kinds and the ingest path already hold the record.

## Review

- Author: spec-readiness author agent DL
- Reviewer: reviewer-medulla
- R-1: The stray `Depends:` line below MEDULLA-SDLC-R012.7 named MEDULLA-SDLC-R005, and the merge dropped it. Closed by: MEDULLA-SDLC-R012.7
- R-2: The stray line below MEDULLA-SDLC-R014.6.2 merged into its rollup, which no decision recorded. Closed by: decided D-5
- R-3: C-5 misread MEDULLA-SDLC-R003.2, which reopens only closed defects. It also missed the tenant and read-cap collisions. Closed by: MEDULLA-SDLC-R003.3
- R-4: The concurrency cell of MEDULLA-SDLC-R030.3 claimed the borrow checker serializes filings. Each served call builds its own book. Closed by: MEDULLA-SDLC-R030.3
- R-5: The concurrency cells of MEDULLA-SDLC-R003.2 and MEDULLA-SDLC-R003.3 cited rows that do not prevent the id race. Closed by: decided D-6
- R-6: The cells of MEDULLA-SDLC-R009, MEDULLA-SDLC-R014.7 and MEDULLA-SDLC-R014.12.1 claimed served removal of stale records. Closed by: MEDULLA-SDLC-R014.2
- R-7: The partial-failure cell of MEDULLA-SDLC-R004.3 hid the record commit before the edge batch. Closed by: MEDULLA-SDLC-R004.3
- R-8: A-4 cited MEDULLA-SDLC-R031 as its fact, which does not state the rule. Closed by: decided D-4
- R-9: C-13 said the hooks run on every commit, which MEDULLA-SDLC-R007 does not state. Closed by: MEDULLA-SDLC-R007
- R-10: Checked C-1 to C-13, the grounding lines, the 57 merged `Depends:` lines and the renumbered task IDs. No file references an old task ID. Closed by: MEDULLA-SDLC-R003.2
- R-11: The facts of R040.2 used events, `seq`, `repo` and `location_kind`. The connector seam sends eight snapshot fields with `repository` and `location`. Closed by: MEDULLA-SDLC-R040.2
- R-12: The workspace machine used event names unlike the host machine and refused Provisioning+Stop, which the host allows. Closed by: MEDULLA-SDLC-R040.1
- R-13: The trust machine held `HostChanged`, which a snapshot cannot carry. Closed by: MEDULLA-SDLC-R040.1
- R-14: A first fact in any state but Provisioning would have been refused. A polled host could report Ready first. Closed by: decided D-7
- R-15: The field `drafts` repeated the `holdsDraft` edges. The field is gone, and R040.1 now owns both edges. Closed by: MEDULLA-SDLC-R040.1
- R-16: The trace followed `judges` to a changeset only, but draft gate verdicts name the draft. Closed by: MEDULLA-SDLC-R040.2
- R-17: `RM-WORKSPACE-HOST-R009.2`, the row that sends the facts, was not a consumer in the contract. Closed by: MEDULLA-SDLC-R040.2
- R-18: C-14 and A-5 spoke of events. Closed by: decided D-8
- R-19: Facts ordered by `updated_at`, which clocks of two hosts can tie or reverse. The host record already holds a growing `rev`. Closed by: MEDULLA-SDLC-R040.2
- R-20: Checked the engine methods of `ide-drafts.md` against `engine-changesets.md` of arbora. Mismatches go to the arbora owner in the reconcile report. Closed by: MEDULLA-SDLC-R040.2. The arbora owner edits `engine-changesets.md`.

## Decision: where the triage kernel lives (MEDULLA-SDLC-R004.8)

The triage kernel (`keep_frames`, `rank_suspects`, `pick_owner`, `decide_triage`) stays in
`crates/medulla-decision-outcome-types/src/decision/defect_triage.rs`, beside `TriageKnobs` and the
knob table. It is pure integer code (the Jaccard bound compares in millionths), so it needs nothing
from a numeric crate, and moving it would split one small module across two crates for no gain.
The functions that apply a bound take `&TriageKnobs`; `pick_owner` applies none. A duplicate is the
lowest-id open defect of the same repository whose suspect set reaches the overlap knob; blame
times are epoch milliseconds so the window compares against `as_of_ms` directly.

## Access control moves with its only dependent in medulla-types (R021.4)
Decision: `acl` and `assistant_profile` move together into `medulla-identity-types`. `assistant_profile` reads the grant vocabulary of `acl` and has no other dependency, so leaving it behind would make `medulla-types` depend on the crate that depends on it. `medulla-identity-types` no longer names `medulla-query-types`; the dependency runs from the query slice to the identity slice, which is declared first in the `contract` layer.

## Domain modules follow what they read (R021.5)

Decision: `versioning`, which the map did not list, moves to `medulla-mutation-types` with `branch`, because it reads `branch::BranchCommit` and both describe the one branch commit chain. `restore_drill` moves to `medulla-catalog-types` instead of the mutation slice, because it reads `shared_db_platform::SharedPlatformEngine` and the catalog slice already depends on the mutation slice; the other placement would need a dependency cycle. The `statechart` Cargo feature moves with the `statechart` module to `medulla-work-types`, and `medulla-types` no longer declares it. Tests of moved modules that already live in `crates/medulla-types/tests/` stay there, because their spec bindings name those paths; `medulla-types` reaches the slices through dev-dependencies only, so no normal dependency points from `medulla-types` to a slice. The moved modules reach what stays in `medulla-types` as `medulla_types::...`; nothing in `medulla-types` re-exports a moved item (the root `pub use write_conflict::...` is removed, and no caller used it).

## The 38 modules no row named are assigned by consumer and header (R021.2 to R021.6)

Decision: each of the 38 modules that were in neither the stay set nor a move row goes to one destination, by the slice its consumers and its header spec name. Read-side wire records consumed by `medulla-protocol-types` and `medulla-h-query` (`code_context`, `code_map`, `corpus_retrieval`, `projection_read`, `retrieval`, `retrieval_round`, `shape_report`, `unified_row`, `viewport`) go to `medulla-query-types` (R021.3). `row_change` goes to `medulla-mutation-types`; `schedule_machine` and the geolocated-task machine go to `medulla-work-types`, the latter renamed `geo_task_machine` because `medulla-source-types` already owns a `task_machine`. The research, loop, reservation and grant machines, `participant` and `semantic_enrichment` go to `medulla-decision-types`; `capability_machine`, `contract_catalog`, `dashboard` and the three process and architecture exchange modules go to `medulla-catalog-types` (R021.5). The four finance modules go to `medulla-finance-types` and the five ingest modules to `medulla-ingestion-types` (R021.6). `refusal_code`, `ontology_base` and `deployment_profile` stay: the first is read by slices below any slice that could own it, the second is the one ontology base macro, the third is a single small value beside `durability_class`. No module has zero consumers: `dashboard` is read only by its own test, but `MEDULLA-TYPED-PACKS-R109.1` names it as a catalog asset, so it moves with that test. Every destination depends only on crates the existing slices already allow, so no move adds a reverse edge.

## Review

- Author: the medulla-split spec pass (the crate-split path and readiness edits)
- Reviewer: independent-review-split-A
- R-1: The caller chain of R001.6 named a nonexistent `dispatch_control_plane_methods` and routed `SubmitChangeset` through the `sdlc` plane. The chain now follows `graph_lifecycle.rs` and `handle_submit_changeset` to `accept_edges`. Closed by: MEDULLA-SDLC-R001.6
- R-2: Twelve rows cited `dispatch_control_plane_methods` at `router.rs:142`, which does not exist. They now cite the `sdlc` plane of `method_handler_registry`. Closed by: MEDULLA-SDLC-R005.3
- R-3: Changed rows marked existing code as new: `dispatch_sdlc_methods`, the `handle_*` functions, `derive_task_state` and the defect triage tests. The markers are gone. Closed by: MEDULLA-SDLC-R003.4
- R-4: The planned benches of R005.6 and R006.6 pointed at `medulla-core`, but the lifecycle code moved to `medulla-core-lifecycle`. Both paths moved and carry `(planned)`. Closed by: MEDULLA-SDLC-R005.6
- R-5: R005.7 claimed served `SpecStatus` derives task states. Only a unit test calls `derive_task_state`. The Trigger now names the function, and the served wiring is planned. Closed by: MEDULLA-SDLC-R005.7
- R-6: R019.14 claimed `PERMISSION_DENIED` for a missing scope. Admission refuses `ACCESS_DENIED`, and the arms refuse `TENANT_SCOPE_REQUIRED`. Reads need `lifecycle:read`. Closed by: MEDULLA-SDLC-R019.14
- R-7: R003.5 omitted `TENANT_SCOPE_REQUIRED`, which `get_defect` returns. Closed by: MEDULLA-SDLC-R003.5
- R-8: R017.6 said `pull_request` stays absent until R017.4. The code opens a pull request on an approval that names a target (R017.8). Closed by: MEDULLA-SDLC-R017.6
- R-9: R012.8 cited `sdlc.rs:47` and new arms; the arms exist at `sdlc.rs:93`. Closed by: MEDULLA-SDLC-R012.8
- R-10: R005.5 and R006.5 cited stale `lifecycle.rs` lines, and R006.5 asked to add the existing `policy_digest` field. Closed by: MEDULLA-SDLC-R006.5
- R-11: The concurrency cells of R003.4, R017.6 and R019.14 claimed coverage. Each write is a plain upsert with no compare-and-set, so the cells now state last writer wins. Closed by: MEDULLA-SDLC-R003.4
- R-12: The Triggers of R002.4, R003.4 and R006.4 exceeded 20 words and are shortened. Closed by: MEDULLA-SDLC-R002.4
