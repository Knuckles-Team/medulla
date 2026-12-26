# MEDULLA-CONTRACT — Research

## Release as a fixed point

- Unknown: whether a release can be checked without trusting the build host.
- Finding: a build that takes only pinned inputs is a function of the source. Building the same tag twice and comparing digests tests that claim directly. Equal digests mean the build holds no hidden input such as time, path or host.
- Finding: wheels already pass this test. The sdist and the server image did not, so a timestamp or path leak in them would go unseen.
- Decision: MEDULLA-CONTRACT-R053.14 extends the check to all three artifact kinds and gates publication on it.

## Content-addressed identity

- Question: is every durable artifact identified by a digest of its content?
- Finding: yes for artifacts. Blobs (MEDULLA-SCM-R001), canonical workflows (MEDULLA-CQ-ORCH-R701.2), seed imports (MEDULLA-TYPED-PACKS-R104), skill packages (MEDULLA-DECISION-ENGINE-R160.1) and workflow registry entries (MEDULLA-DECISION-ENGINE-R166.1) carry a content digest.
- Finding: graph facts are identified by assigned ids with bitemporal versions, and an edge by its source, target and relation triple (MEDULLA-REPO-INGEST-R009.1). A content-hash id would break supersession, because a corrected fact would become a different entity.
- Decision: no new row. Artifact identity is covered. Fact identity stays assigned by design.

## Decision: Method-body vectors are generated, not committed

**Decision.** The vectors the Go and JavaScript clients replay are produced at test time from the Rust codec (`MEDULLA-CONTRACT-R061`). A committed vector file would be a second copy of the codec output that can drift. The Go and JavaScript vector tests consume the generated file and run in the lane that has those toolchains.

## Codec size budget

- Question: why did the method-codec module outgrow its size budget, and what should the budget be?
- Finding: the old budget, 10,946,464 bytes, was the size of the committed module before the pinned `wasm-opt -Oz` step was added. After that step the module was 9,706,258 bytes at release 3.3.3.
- Finding: at release 3.3.4 the module was 12,484,079 bytes after `wasm-opt`, 2.77 MB more than at 3.3.3. No heavy dependency caused this. Two crates were added to the codec's dependency tree, but none of their code reaches the module, and non-serde code grew by about 5.5 KB. The growth is the serde code for about 95 new request methods and request variants. The largest were the typed decision parameter (about 35 new variants), the decision-log operation, family answers and retrieval-round requests.
- Finding: each wire type is expensive. The request flattens a method enum tagged with separate tag and params fields, so every type decodes through serde's buffered path, which is about half of the module. Each struct variant is decoded through `deserialize_any`, which compiles about 14 small error functions per type. The encoder compiles the `Serialize` code twice: once for the outer writer and once for the buffer it uses for collections of unknown length. Decoding already compiles one copy per type, the fewest serde allows here.
- Finding: measured savings after `wasm-opt`. Encoding the canonical body with an owned `Vec` writer gives the same bytes and saves about 100 KB. A `wasm-opt --outlining` pass saves about 212 KB. Running `-Oz` twice, `--converge`, `--gufa`, `--merge-similar-functions` and `opt-level = "s"` gave no saving or a larger module.
- Decision: both savings are adopted. On 2026-11-16 the owner set the budget to 14,000,000 bytes, from the measured size after `wasm-opt`. The budget may be lowered freely; it is raised only by an owner-approved change to MEDULLA-CONTRACT-R006. Removing wire surface or replacing serde for these types was rejected: the codec must decode every method exactly as the engine does.
- Finding: from 2026-11-28 the wasm32 closure break blocked every codec build, so the gate ran no artifact for ten days. The first artifact to reach it afterwards measured 16.64 MB after `wasm-opt` (owner measurement, 2026-12-08): 2.6 MB over the 14,000,000-byte budget.
- Decision: on 2026-12-08 the owner raised the budget to 17,500,000 bytes, leaving about 860 KB of headroom over the measured artifact. The rules are unchanged: the budget may be lowered freely; it is raised only by an owner-approved change to MEDULLA-CONTRACT-R006. The shipped constant is pinned to this row by `tests/test_build_method_codec_wasm.py::test_the_budget_constant_is_the_owner_approved_rebaseline`.
- Finding: in the scheduled run of 2026-12-16 the module measured 16,549,530 bytes after `wasm-opt`, 2,549,530 bytes (18.2 percent) over the budget, and the release gate refused the artifact. The growth continues the wire-surface mechanism recorded above: the serde code for request methods and variants added to `medulla-types` since the 2026-11-16 baseline. The artifact is the budget's first refusal since the baseline, not a regression in the build.
- Decision (proposed): re-baseline the budget to 18,000,000 bytes, leaving about 1.45 MB of headroom for the next growth cycle, pending owner approval of the MEDULLA-CONTRACT-R006 amendment. The budget may be lowered freely; removing wire surface or replacing serde stays rejected for the reason above.

## Unmaintained date-time crates

- Question: can the engine drop the four unmaintained date-time crates, and what replaces them?
- Finding: the advisories are unmaintained notices, not vulnerabilities. The workspace itself uses date-time parsing in one place, the `xsd:date` and `xsd:dateTime` checks in `medulla-handler-ingest`. Most of the graph reaches the crates through the columnar, lake, query, object-store and consensus libraries.
- Finding: the capabilities needed are RFC 3339 parsing, civil dates, time zones from the system zone database, and friendly duration parsing. One maintained crate, `jiff`, covers all four.
- Finding: removal is gated by third-party releases. Until each dependent ships a release without the crates, the ignore list stays non-empty and each entry expires within 90 days.
- Decision: MEDULLA-CONTRACT-R064 records the debt, names the replacement and the removal rule, and ties each ignore to the row.

## Build footprint

Measured on the shared validator on the integration state that holds R073.1 (rustc 1.96.0, 64 cores, 247 GiB, `CARGO_TARGET_DIR` outside the checkout, `CARGO_INCREMENTAL=0`, nextest runs of the affected crates). Read-only commands only (`du`, `find`, `readelf`, `cargo metadata`); no build was run. Figures marked estimate are not measured and are replaced by R074.9.

- Question: why does the test build take 154 GB of executables and 233 GB in total, and which levers cut it without weakening a test?
- Finding (what is in `target/debug`, one moment): `target/debug` 193 GB. `deps` is 188 GB: 200 test executables with a hash suffix 96.2 GB, other executables (build scripts, proc-macro libraries) about 6 GB, `*.rlib` 62 GB (6,931 files), `*.rmeta` 21 GB (12,398 files), `*.o` 1.3 GB; `examples` 6.4 GB; `build` 3.3 GB. The superseded-copy prune had already run, so no executable name has two copies at this moment; the 222 GB figure with duplicates came from before it.
- Finding (where the executables are): `medulla-engine` owns 107 of the 200, 86.2 GB (806 MB each); `medulla-plan` 18 for 5.1 GB; 13 lib unit-test binaries 3.1 GB; every other package 0.9 GB together. The metadata lists 486 integration targets over 62 packages (144 in `medulla-engine`, 61 `medulla-core`, 41 `medulla-rdf`, 30 `medulla-sql-tests`, 25 `medulla-types`, 20 `medulla-plan`), 43 of the packages with two or more, and 26 targets with `required-features`. The count of cargo targets, not of files, is what is linked, so it is the one the rows use.
- Finding (what is inside one 1.02 GB engine test executable): `.text` 508 MB, `.rodata` 92 MB, `.eh_frame` 48 MB, `.data.rel.ro` 10 MB, `.symtab` 55 MB, `.strtab` 205 MB. It has no `.debug_*` section at all: `[profile.test]` already sets `debug = 0`, so lever 1 does not apply to the test executables, which is a correction of the working assumption that tests build with `debug = 2`. The size is code: each of the 107 executables links the same engine statically.
- Finding (symbols): `.symtab` plus `.strtab` is 260 MB of 1,017 MB, 26 percent of the file, mangled names. `strip = "symbols"` removes it; a panic backtrace then shows addresses, the panic message and its location still print.
- Finding (linker): the executable `.comment` section reads `Linker: LLD 22.1.2`; rustc 1.96 uses the bundled `rust-lld` for x86_64 Linux without a flag. The only recorded A/B (commit 41fb0943d5, same host and commit, warm cache) measured `mold` at 341 s against 328 s for the default linker, 13 s slower, and the commit removed the mold flags; R056.14 forbids a committed linker override and `build-profiles` reports one. mold link memory was not measured here.
- Finding (library duplication): the 173 workspace crates hold 2,790 rlibs, 16 per crate on average, 51.1 GB, while the largest build of each is 3.7 GB; the 761 third-party crates hold 4,139 rlibs (5.4 per crate), 15.2 GB, against 3.8 GB for the largest of each. A variant is a different feature set, profile or version, so a validator that builds many feature sets keeps all of them. The largest build of every library in the closure of `medulla-server` (rlib, rmeta and proc-macro libraries) is 8.9 GB across 976 crates (144 workspace crates); `medulla-engine` 8.9 GB (978); `medulla-plan` 6.6 GB (792); `medulla-core` 5.0 GB (544); `medulla-types` 3.2 GB (498). One feature set on a laptop therefore needs about a tenth of what the validator holds.
- Finding (dependency debug info, lever 1): in a 1 in 12 sample of the rlibs (578 files), the `.debug_*` sections are 21 MB of 3,660 MB in workspace crates (0.6 percent) and 307 MB of 1,417 MB in third-party crates (22 percent; for `datafusion-physical-plan` 34 of 85 MB). `[profile.dev.package."*"] debug = false` and the same for `test` therefore saves about 22 percent of the third-party library bytes: about 3.3 GB of the validator rlibs, about 0.8 GB of one laptop feature set. It does not touch the workspace crates, which keep line tables under R056.14.
- Finding (split-debuginfo, lever 1): `split-debuginfo = "unpacked"` moves existing debug sections to `.dwo` files; the test executables hold none and the workspace rlibs hold under 1 percent, so it saves nothing here and adds files. Not adopted.
- Finding (R073.1 rule): R073.1 states the dependency table as exactly `opt-level = 1`, and its Python test asserts `package["*"] == {"opt-level": 1}`; R056.14 only constrains the top-level `debug` of `dev` and `test`. A `debug` key in the `"*"` tables is therefore an amendment of R073.1 and R073.2 (done), not a new rule. No other row of any spec folder restricts per-package profile tables.
- Finding (peak memory, estimate): the validator showed 125 GiB resident with 40 jobs and linking at the time, an upper bound of 3.1 GiB per job. lld needs about two to three times the output size, so linking one 1 GB executable is 2 to 3 GiB (estimate), and rustc on the largest libraries (`medulla-protocol-types` rlib 412 MB, `medulla-storage` 262 MB, `medulla-server` 253 MB) 4 to 6 GiB (estimate). Today up to 40 of these links run together; after merging one engine link remains.
- Finding (jobs rule): `jobs = max(1, min(cpus, floor((RAM_GiB - 3) / 3)))`. On 14 GiB and 8 cores this is 3 jobs, about 9 GiB of average units, and 6 GiB of the two heaviest fit beside the 3 GiB reserve. The suggested `RAM / 2.5` gives 5 jobs and 12.5 GiB on 14 GiB, which leaves no headroom for a heavy unit. The release and LTO action keeps 8 GiB per job.
- Finding (merging test targets, lever 2): rustc and the linker pay once per target. Moving each file under `tests/` into one crate as a `#[path]` module leaves the files in place, so spec citations (1,125 backticked `tests/<file>.rs::name` and 1,958 `crates/<crate>/tests/<file>.rs::name` in this repository) and the `// spec:` markers (112 files under `tests/`) need no edit, and the component registry owns the same files. Test ids change from `<stem> <fn>` to `integration <stem>::<fn>`, and the parity record of R074.9 proves the mapping. nextest runs each test in its own process, so merging cannot add shared state; a threaded `cargo test` can, which the same-process rule of R074.7 states.
- Finding (traps found by reading the 143 root test files): 132 files start with `#![cfg(..)]` (legal at the top of a module file); one has `#![recursion_limit]` (a crate attribute, moved); 114 declare `mod common;` and `mod test_support;` (stay, compiled once per module); three re-execute `current_exe()` with `--exact <fn>` (literal rewritten); one package uses insta snapshots named by module path (12 renames); proptest regression files are keyed by `file!()` and do not move; `CARGO_BIN_EXE_medulla-server` is defined for any target of the package; 17 files call `set_var` or `remove_var`.
- Finding (the existing gates): `orphan-modules` already fails a tracked `.rs` file that no target reaches, following `#[path]`, so a test file left out of `integration.rs` cannot go silent; `registry-test-ownership` needs `tests/integration.rs` listed for the root package only, since crate `tests/` directories are owned by prefix.
- Finding (rejected levers): `-C prefer-dynamic` with a shared engine dylib needs the nightly `-Zshare-generics` ABI guarantees and a runtime library path in every test process; `cargo-sweep` is the same idea as `scripts/prune_target_dir.sh` but needs an install on every host; mold has no measured gain (above); `strip = "symbols"` as a committed default would blind backtraces in CI, so it is opt-in.
- Decision: levers adopted as rows R073.1 (amended), R074.1 to R074.9; lever 3 is documentation only (R074.7) because the default linker is already lld and the row of R056.14 stays.

- Finding (per-crate test optimization, medulla-ann and medulla-numeric): 15 `medulla-ann` tests and 3 `ivfpq_kernel` tests timed out at 600 s at opt-level 0, and still took 124 s to 532 s at opt-level 1 (one pass, 109 tests, load 41 to 124 on 24 cores). Sampling a running test under gdb showed every busy thread in `medulla_numeric::cluster::distance::nearest_with_dist` at 40 percent CPU each: slow work, not a hang or a lock. Level 1 does not auto-vectorize the 8-lane distance loops. At `opt-level = 3` on both crates the same tests passed in 5 s to 35 s at their original sizes and thresholds, so no test was shrunk and no scale measurement moved to a bench. Decision: R073.1 allows a per-crate level of 1 to 3 with the measured runtimes in the comment above the table; only these two crates carry one.

Before and after (disk is `target/debug`; "after" is an estimate until R074.9):

| Quantity | Before, measured | After, estimate |
|---|---|---|
| Integration-test executables, validator | 200 with hash suffix (107 engine) | 62 integration binaries plus lib unit-test binaries |
| Engine integration-test disk | 86.2 GB (107 x 806 MB) | about 1.0 GB (one binary) |
| `medulla-plan` integration-test disk | 5.1 GB (18) | about 0.35 GB |
| All test executables | 96.2 GB | 6 to 9 GB |
| Parallel engine test links | up to 40 at about 1 GB output each | 1 |
| Third-party line tables in rlibs | 22 percent of 15.2 GB (3.3 GB) | 0 |
| `rlib` plus `rmeta`, validator | 83 GB (16 builds per workspace crate) | 25 to 30 GB after the prune, with the feature sets in rotation |
| `rlib` plus `rmeta`, one feature set | 8.9 GB largest build for `medulla-server` | 8.1 GB |
| `target/debug`, validator | 193 GB (233 GB when measured by the owner) | 45 to 60 GB |
| `cargo build -p medulla-server`, laptop | not measured | about 11 GB |
| `cargo nextest run -p medulla-types`, laptop | not measured | about 3.5 GB |
| `cargo nextest run -p medulla-plan`, laptop | not measured | about 7.5 GB |
| `cargo nextest run -p medulla-engine --features full`, laptop | not measured | about 12 GB |
| Peak memory, 14 GiB laptop, 3 jobs | not measured | under 14 GiB (R074.9 measures `memory.peak`) |

## Decision: Merged test binaries use the existing gates

**Decision.** The one-binary layout reuses `orphan-modules` for a forgotten file and `registry-test-ownership` for ownership; the only new gates are the target count (`test-layout`) and the size budget (`build-footprint`). Rejected: a generated `integration.rs` (a generator is a second source of truth for a list the compiler already checks), and a per-package binary count above one for `medulla-engine` before R074.9 shows the compile of the merged crate needs it.

## Validation pipeline: time baselines, duplicated checks and result reuse

Sources: validator round logs (rounds R12 to R13: cargo timing reports, nextest summaries, phase records), `gh run view` job timings of recent `ci.yml` runs, and a read of `.config/pre-commit.yaml`, `.github/workflows/ci.yml`, `.github/workflows/release.yml`, the reusable workflows of the pipelines repository that this repository calls, and `scripts/push_gate_evidence.py`. Nothing was built or run. "Not measured" means no log or timing exists; MEDULLA-CONTRACT-R075.8 records it.

Reference host classes: laptop = 8 cores, 14 GiB; validator = 64 cores, 247 GiB, warm target directory; runner = GitHub-hosted `ubuntu-24.04` or the warm self-hosted pool the `ci` job selects.

### Time baselines and targets

| Stage | Host class | Baseline (measured) | Target | Levers |
|---|---|---|---|---|
| Warm incremental pre-commit, one-crate change | laptop | not measured (no log) | at most 20 s | only touched-file hooks (already so); reuse ledger for ruff, mypy, codespell; no repeat at pre-push (R075.6) |
| Same, pull request lint step | runner | 215 s and 498 s (two failed PR-diff runs of job "Lint, format and architecture"); 833 s on the last green main push (whole repo) | at most 120 s on a PR diff, 300 s on main | reuse ledger (R110.x of pipelines), hook-environment cache hit recorded, duplicate lint removed from `ci` (R075.4) |
| Full test build, third-party artifacts warm | validator | 2,077 s: three nextest runs of round R13 took 1,097 s, 390 s and 590 s wall; the first had 2,397 units and 8,240 CPU-seconds, of which 502 test units are 6,124 (74 percent), 329 integration-test units 2,714 (33 percent) and 173 lib-test units 3,410 (41 percent) | at most 900 s | one integration binary per package (R074), lib tests only for affected packages (R075.3), one feature set per run |
| Full test build, one package | laptop | not measured | `-p medulla-types` at most 5 min, `-p medulla-engine --features full` at most 20 min | R074, jobs rule R074.6 |
| Warm full nextest run, nothing reused | validator | about 3,520 s of execution (test phase 5,599 s of round R13 minus 2,077 s build): 14,425 tests in 502 binaries, including 600 s per-test timeouts | at most 1,800 s | fewer binaries to list and spawn, bounded slow tests; none of this needs a new test filter |
| Same, unchanged inputs | validator | no reuse exists (a full re-run) | at most 60 s | result reuse (R075.3): every affected package whose key has a green result is skipped |
| Pre-push | laptop | not measured | at most 60 s without cargo work, at most 5 min with the affected nextest of a one-crate change | dedupe (R075.6), affected-only tests (R075.3), reuse |
| CI critical path, code pull request | runner | job `ci` 3,668 to 6,291 s (the six longest of the last 40 green runs: 6,291 / 4,990 / 4,930 / 4,134 / 3,729 / 3,668 s); one serial job holds lint, `xtask checks`, clippy and nextest | at most 1,200 s | split `ci` into parallel jobs (R075.5), reuse, no duplicate lint (R075.4) |
| CI critical path, spec-only pull request | runner | 264 s (job `ci` of the last green main push) | at most 240 s | unchanged scope rules |
| CI critical path, push to main | runner | not measurable: every `ci.yml` push run of the last days was cancelled by a newer push; the dispatch run held 14 feature-build jobs at 1,116 s and still running | at most 2,700 s | same levers; the budget gate (R075.7) records the first complete run |

Reading of the cargo timing report of round R13 run 1: third-party crates were warm (5 CPU-seconds), so the 2,077 s is workspace compile and link only; the longest units are `medulla-protocol-types` (120 s lib, 182 s lib test), `medulla-types` `contract_wave` (117 s), `medulla-storage` (102 s) and `medulla-wire` lib test (84 s), so the critical path alone is above 300 s and more cores do not help. Concurrency peaked at 29 of 64.

### Duplication audit (every layer)

Layers: L = local pre-commit stage, P = local pre-push stage, M = manual stage (`scripts/ci_parity.sh`), V = validator round, C = `ci.yml` job, LG = pipelines `medulla_light_gates.yml`, R = release workflows. "Exact" means the same inputs and the same command; "overlap" means the same sources under a different feature set or profile (different key, not skippable, listed because both compile the same crates).

| Check | Runs at | Repeats | Kind | Action |
|---|---|---|---|---|
| ruff-check, ruff-format, mypy | L, P, M (`stages` of hooks at `.config/pre-commit.yaml:52,55,83`), LG and `ci` job on the PR diff or all files | commit then push on the same files; LG then `ci` on main | exact | drop P (R075.6); `ci` lint step only for pull requests (R075.4) |
| pinned-reference-resolution | L, P, M (`:504`) | commit then push | exact | drop P (R075.6) |
| Commit-stage pre-commit | LG (`--all-files` on main, diff otherwise), `ci` step "Lint the changed files" (`ci.yml:1852`) | both on a push to main | exact superset | `ci` step gets `if: github.event_name == 'pull_request'` (R075.4); `light-gates` only runs when not a pull request, so a pull request runs it once |
| `cargo fmt --all --check` | LG step `rustfmt`, hook `rustfmt-scope` (P), validator phase `fmt` | every stage | exact on one tree | reuse ledger |
| `cargo xtask checks` | `gates` (`ci.yml:351`), `ci` (`ci.yml:1880`), and 14 of its checks again as manual or pre-push hooks | two parallel jobs on a push to main | exact | `gates` runs it only for schedule and dispatch (R075.4); hooks reuse |
| epistemic-operations-protocol script | hook (P), `gates` (`ci.yml:354`), `ci` whole-repo list | three places | exact | reuse ledger (parallel jobs both miss, so the second is left to reuse across runs) |
| universal-read-rls script | hook (P), `security` (`ci.yml:238`), `ci` whole-repo list | three places | exact | reuse ledger |
| Whole-repo scans (vulture, no-version-suffixes, exact-release-campaigns, persisted-mutation) | P on every push, `ci` on main (`WHOLE_REPO_HOOKS`) | re-run on untouched code each push | exact | keyed on declared inputs (R075.1): a push that touches none of the inputs is satisfied |
| clippy | M `cargo-clippy` (full features), M `cargo-clippy-all-features`, validator phase clippy (`--workspace --all-targets --all-features`), `ci` (affected crates, main feature profiles), `quality-advisory` (workspace all-features and profiles), `clippy-release-profiles` (published-full, slim) | the same sources linted 3 to 5 times | overlap (feature sets differ) | per-package keys (R075.2); an unchanged package under the same flags is skipped |
| Whole-repo scans (vulture, no-version-suffixes, exact-release-campaigns, persisted-mutation) | P on every push, `ci` on main (`WHOLE_REPO_HOOKS`) | re-run on untouched code each push | exact | keyed on declared inputs (R075.1): a push that touches none of the inputs is satisfied |
| clippy | M `cargo-clippy` (full features), M `cargo-clippy-all-features`, validator phase clippy (`--workspace --all-targets --all-features`), `ci` (affected crates, default features), `quality-advisory` (workspace all-features and profiles), `clippy-release-profiles` (published-full, slim) | the same sources linted 3 to 5 times | overlap (feature sets differ) | per-package keys (R075.2); an unchanged package under the same flags is skipped |
| tests | `ci` nextest of affected crates (transitive on main), `gates` (`cargo test` types, core, compute, all features), `gates-crates` (`cargo test --workspace`, main), `gates-variants`, `gates-facade`, the validator round (the same selection as `ci`) | default-feature tests of one crate run in `ci`, `gates-crates` and the validator | overlap and exact between `ci` and the validator | per-package keys (R075.2, R075.3) |
| Targeted rerun of one crate | validator rerun script | always appends `-p medulla-engine --features full`, so a rerun of one unit-test crate builds all 107 engine test binaries (86.2 GB of the executables) | exact waste | `--packages` run lines built like CI (R075.3) |
| Compiler cache on the validator | validator round and rerun scripts (`RUSTC_WRAPPER=sccache`, `SCCACHE_CACHE_SIZE=300G`, 20 GB stored) | a second copy of every artifact beside the target directory; R056.14 removed it; the recorded A/B saved 0.6 percent of a cold build at a 100 percent hit rate | exact waste | unset by `scripts/validator_env.sh` (R075.9) |
| Build temporary files | validator `/tmp` (per-user-quota tmpfs, 124 GB, memory backed) | rustc, linker and test temporary files land in memory and hit the quota | environment | `TMPDIR` on disk, refused on tmpfs (R075.9) |
| Change scope | LG `changes`, `changes` job (`ci.yml:105`), `pr-scope` job, and the scope steps inside `ci` | the diff is classified four times per run | exact | out of scope here; the per-run result is cached by key of the diff (R075.1 declares it) |
| spec gate, spec trailers | P hook `spec`, LG `Spec status lifecycle gates` (88 s), `ci` `Spec trailers` | spec-standard runs at push and in CI | exact across stages | reuse ledger |
| cargo-deny advisories | L (commit stage) and `security` | reads the advisory database | volatile (external state) | declared `volatile`, never reused, scoped to `Cargo.lock` changes |
| Release workflows | `release.yml` runs `verify-release-wheels`; the tag guard (R053.7) already refuses a commit main CI did not pass | tests are not re-run at release; `medulla-release-recovery.yml:79` re-runs the tts-piper tests | exact | no change: a recovery run is an explicit operator action |
| Pipelines reusable workflows called by this repository | `medulla_light_gates.yml`, `required-runtime.yml` (pull requests), `notify_org_site.yml`, `pages_pipeline.yml` | light gates is the only one that repeats a check of `ci` | exact | R075.4 |

### Result reuse design

- Question: can a stage skip a check whose inputs were already proven green?
- Finding: `scripts/push_gate_evidence.py` already does this for clippy inside one pre-commit invocation (HMAC-protected ledger, exact selection, source, dirty diff, lockfile, toolchain and environment must match); it is deliberately per invocation and says reuse is never a coverage waiver. The pipelines `run_gate_on` (`pipelines_hooks/gate_runner.py:64`) already computes an input digest (`tree_digest`, `source_provider.py:99`) and publishes `(gate, input digest, verdict, evidence digest, duration)` records to the engine (PIPE-GATES-R004.1), so the key and a CI-trusted record already exist for the eight blocking gates; what is missing is the lookup before running, the declared per-check inputs, and a local tier.
- Finding: GitHub's cache is exact-key keyed, saved only by a job that succeeded, and readable by a pull request from the default branch only; an entry therefore is a CI-produced green result by construction. A local tier is a directory in the git common directory (shared by every worktree, content addressed, so no write conflict).
- Finding: two parallel jobs of one run cannot reuse each other (both miss); reuse removes repeats across stages and across runs, so same-run repeats are removed by editing the workflow (R075.4).
- Finding (scoping): nextest has `rdeps()` filtersets, but the runs of `cargo xtask ci-affected-crates` already select owners plus reverse dependencies (and spec files that tests read) and carry per-run features and serial flags that a filterset cannot, so selection stays in the xtask and the result key is per package (R075.2).
- Decision: the mechanism is a pipelines row (PIPE-GATES-R110); this folder holds the consumer rows R075.1 to R075.8.
- Finding (targeted reruns): `rerun-nextest.sh` of the validator appends `-p medulla-engine --features full` to every rerun; selecting one unit-test crate therefore still compiles and links the engine and its 107 integration binaries. CI never runs `--workspace`: a pull request runs per package and main per run line of `ci-affected-crates`, and the generated `workspace-hack` crate fixes third-party features for every selection, so a targeted run built from the same run line is feature-identical to CI. `--workspace` with a nextest filterset would still build every test binary of the workspace before filtering.
- Finding (validator environment): the validator scripts still set `RUSTC_WRAPPER=sccache` with a 300 GB cap (20 GB stored) although R056.14 removed it (hosted CI still names a compiler cache in `ci.yml`; that is a separate row of R056.14, not changed here), and `/tmp` is a quota-limited tmpfs, so temporary files must be on disk.

## Decision: Compiler cache scale-up

**Decision.** The compiler cache scales with the device, not with per-host tuning: `scripts/sccache_env.sh` sizes `SCCACHE_CACHE_SIZE` as a floored, reserved fraction of the cache filesystem's free space (MEDULLA-CONTRACT-R079.1); every build environment sets the ceiling, so eviction is always the bound (R079.2); and the lean-build recipe (R079.4) makes a 16 GiB / 200 GB laptop a first-class build device. sccache's shared backends — `SCCACHE_REDIS` (Redis) and `SCCACHE_BUCKET` (object storage) — are the only path whose aggregate cache grows beyond any single host, and the scale-up path beyond the biggest server, on which a laptop draws a server's hits without storing them locally. They stay opt-in per host by env: the local disk-aware cache is the default everywhere and the local ceiling always bounds any local staging; standing up a shared backend is a fleet-infrastructure change with its own owner; and no repository code reads shared-backend state. Rejected: per-host size literals in the repository (one formula carries every class; the host class carries the documented default), and a repository-side cache coordinator (the backend choice is an env on the host that owns the disk).

## Grounding

- Entry point: `crates/medulla-server-router/src/dispatch/router/decision_plane.rs:283` (`dispatch_decision_methods`) routes `Method::Decide` for MEDULLA-CONTRACT-R002.1.
- Refusal: `crates/medulla-handler-decide/src/decide/stat_decide.rs:197` returns the `ACCESS_DENIED` tenant-mismatch refusal that MEDULLA-CONTRACT-R002.1 proves.
- Caller: `medulla/decision_client.py:2281` (`DecisionClient.decide`) is the generated sender the served tests call.
- Caller: `medulla/client.py:20024` (`MedullaClient.call`) is the generic call of MEDULLA-CONTRACT-R059.1.
- Contract: `crates/medulla-method-contract/src/contract_catalog.rs` holds `is_wire_callable` of the served catalog (MEDULLA-CONTRACT-R054, MEDULLA-CONTRACT-R057).
- Contract: `crates/medulla-protocol-types/src/protocol/method/carrier.rs:43` decides wire callability per method.
- Config: `crates/medulla-server-request-context/src/knob_config.rs` holds `KnobConfig` and `KNOB_TABLE` of MEDULLA-CONTRACT-R058.
- Observability: `crates/medulla-server-obs/src/obs/http/mod.rs:25` refuses an oversize log batch as `LOG_BATCH_TOO_LARGE` (MEDULLA-CONTRACT-R099).
- Docs check: `tests/test_documentation_privacy.py:17` declares `PUBLIC_SURFACES` (MEDULLA-CONTRACT-R003).
- Build profiles: `Cargo.toml:2610` (`release-server`), `Cargo.toml:2624` (`release-internal`) and `Cargo.toml:2671` (`dev`) back MEDULLA-CONTRACT-R053.5, MEDULLA-CONTRACT-R068.1 and MEDULLA-CONTRACT-R073.1.
- Release: `.github/workflows/release.yml:68` declares the `guard` job of MEDULLA-CONTRACT-R053.7.
- Version: `medulla/__init__.py:132` exports `medulla_version` (MEDULLA-CONTRACT-R070.2).
- Gates: `tools/xtask/src/crate_size_budget.rs:14`, `tools/xtask/src/test_layout.rs:14`, `tools/xtask/src/crate_digest.rs:18` and `tools/xtask/src/repo_root_parity.rs:10` name the xtask checks of MEDULLA-CONTRACT-R067.1, MEDULLA-CONTRACT-R074.4, MEDULLA-CONTRACT-R075.2 and MEDULLA-CONTRACT-R008.2.
- Build environment: `scripts/sccache_env.sh:68` prints the sized cache ceiling of MEDULLA-CONTRACT-R079.1.
- Workspace hack: `Cargo.toml:1884` declares `medulla-workspace-hack` (MEDULLA-CONTRACT-R069.1).
- Cross-repo row: PIPE-GATES-R110 owns the result-reuse mechanism that MEDULLA-CONTRACT-R075.1 to MEDULLA-CONTRACT-R075.8 consume.
- Cross-repo row: SCION-CENTRALIZED-CAPABILITIES-R018 consumes the typed models through the SDK adapter (MEDULLA-CONTRACT-R001.5).
- Same-repo row: MEDULLA-DURABLE-KERNEL-R860.7 owns the native TCP TLS listener backend that MEDULLA-CONTRACT-R065.2 keeps.

## Assumptions

- A-1: The engine wire catalog describes capability, not a grant. Status: resolved-by-fact `crates/medulla-protocol-types/src/protocol/method/carrier.rs:43`. Decision: external applications check authorization in their own service layer, as spec.md Scope states.
- A-2: Every release artifact builds only from pinned inputs. Status: decided D-1. Decision: MEDULLA-CONTRACT-R053.14 builds one tag twice and compares digests before publication.
- A-3: The merged `medulla-engine` test crate compiles within 6 GiB at opt-level 0. Status: decided D-2. Decision: R074.9 measures it, and a larger peak splits the crate into `integration` and `integration_served` by file prefix.

## Gap sweep

- crud: MEDULLA-CONTRACT-R072.1
- consumers: MEDULLA-CONTRACT-R001.5
- config: MEDULLA-CONTRACT-R058
- docs: MEDULLA-CONTRACT-R052.1
- observability: MEDULLA-CONTRACT-R075.7
- security-privacy: MEDULLA-CONTRACT-R014.1
- performance: MEDULLA-CONTRACT-R074.9
- deploy: MEDULLA-CONTRACT-R053.11
- non-goals: n/a: spec.md Scope lists them, no second method registry, error classifier, model hierarchy or signing implementation

## Contradictions

- same-repo: C-4 to C-10 below; stale line numbers and file paths were fixed in the row text from the code
- cross-repo-index: C-1 and C-2 below
- constitution: C-3 below
- ecosystem-boundaries: none found. The engine serves its own method catalog (MEDULLA-CONTRACT-R057), and arbora's registry stays the operation authority, because `is_wire_callable` grants nothing.
- C-1: MEDULLA-CONTRACT-R050 and R051 named a meristem caller that no repository defines. Resolution: decided D-3; neither row names a caller row. MERISTEM-HARNESS-CYCLE-R070 writes its `RunTrace` records through the same `AddNode` route.
- C-2: MEDULLA-CONTRACT-R065.2 cites the crypto-agility standard `PIPE-GATES-R112`, and the cross-repo row index holds no such row. The index is older than the row. Resolution: resolved pipelines `specs/gates/requirements.md` row PIPE-GATES-R112 on main.
- C-4: MEDULLA-CONTRACT-R047 says every main push publishes the rolling wheel, and the `engine-main-wheel` job of `.github/workflows/ci.yml` runs on the schedule event only. Resolution: decided D-5.
- C-5: MEDULLA-CONTRACT-R055 places the reachability check in the `gates` CI job, and `.config/pre-commit.yaml:466` runs it only as a manual-stage hook. No CI job runs it. Resolution: decided D-5.
- C-6: MEDULLA-CONTRACT-R018 and MEDULLA-CONTRACT-R002.3 name the release workflow, and the code places both steps in `.github/workflows/ci.yml:778` and `.github/workflows/ci.yml:511`. Resolution: decided D-5.
- C-7: MEDULLA-CONTRACT-R074.9 asks for a measured 14 GiB run, and its evidence test asserts the status `NOT MEASURED`. Resolution: decided D-5.
- C-8: The compiler-cache document of MEDULLA-CONTRACT-R079.2 names an active compiler wrapper, and MEDULLA-CONTRACT-R075.9 removes it. Resolution: decided D-6.
- C-9: MEDULLA-CONTRACT-R040 names an entropy scan, and the privacy scanner has none. MEDULLA-CONTRACT-R043 says no allow-list exists, and the secret scanner keeps a reviewed-exceptions register. Resolution: decided D-5.
- C-10: MEDULLA-CONTRACT-R072.1 named `AUDIT_IDEMPOTENCY_CONFLICT`, and `crates/medulla-server-graph-served-methods/src/dispatch/sparql_update.rs` refuses `IDEMPOTENCY_KEY_REUSED`. Resolution: resolved `crates/medulla-server-graph-served-methods/src/dispatch/sparql_update.rs`, the row text now names the served code.
- C-3: Constitution article R-III asks every row for latency and memory budgets and a benchmark. The build and gate rows of this spec state none. Resolution: decided D-4.

## Decisions

- D-1: A release is a fixed point. The tag builds twice and publication requires equal digests (MEDULLA-CONTRACT-R053.14).
- D-2: The merged engine test crate keeps one binary unless R074.9 measures a peak above 6 GiB. Then the R074.4 limit rises to 2 for that package only.
- D-3: R050 is retired because no component calls the client method. The listener bounds stand alone in R099, and R100 removes the method.
- D-4: Runtime rows carry R-III budgets. Build, gate and release rows carry stage time and size budgets instead (MEDULLA-CONTRACT-R067.1, MEDULLA-CONTRACT-R074.5, MEDULLA-CONTRACT-R075.7).

- D-5: Where the code differs from a row by placement or scope, the Trigger and Outcome clauses describe the code. The row text stays the specified target until a change lands it, and status stays computed.
- D-6: MEDULLA-CONTRACT-R075.9 governs the shared validator. The compiler-cache document must describe the wrapper as opt-in, and the owning change edits the document.

## Alternatives

- A committed method-body vector file. Rejected: a second copy of the codec output can drift from the codec (MEDULLA-CONTRACT-R061).
- A second distribution for the server executable. Rejected: one `medulla` wheel per platform carries the server (MEDULLA-CONTRACT-R053.3).
- A typed `IngestRunTrace` method. Rejected: it duplicates the served `AddNode` route (retired MEDULLA-CONTRACT-R051).
- A content-hash identity for graph facts. Rejected: a corrected fact gets a new identity, and supersession breaks.

## Review

- Author: spec-readiness author agent P
- Reviewer: spec-readiness reviewer agent PEC-R
- R-1: A merge script left the Trigger, Outcome and Refuses clauses inside code spans of five rows. Each clause sat before an escaped pipe. Closed by: MEDULLA-CONTRACT-R063.2.4, MEDULLA-CONTRACT-R066.5, MEDULLA-CONTRACT-R072.1, MEDULLA-CONTRACT-R074.1, MEDULLA-CONTRACT-R075.4
- R-2: The R055 Trigger named pre-push or CI. The hook runs only in the manual pre-commit stage. Closed by: MEDULLA-CONTRACT-R055
- R-3: The R060.3 Refuses clause named one code. `scripts/symbolize.sh` also emits SYMBOL_ARTIFACT_DIGEST_MISMATCH, SYMBOL_FILE_MISSING and BUILD_ID_MISMATCH on the same path. Closed by: MEDULLA-CONTRACT-R060.3
- R-4: C-2 said the index lacks PIPE-GATES-R112. The row exists on pipelines main. Closed by: MEDULLA-CONTRACT-R065.2
- R-5: Stale line numbers in row text: `decision_client.py:421`, `graph.py:2607`, `sparql_update.rs:857`, `main.rs:250`, `offline_tools.rs:35` and `:42`. Closed by: MEDULLA-CONTRACT-R002.1, MEDULLA-CONTRACT-R072.1, MEDULLA-CONTRACT-R053.1, MEDULLA-CONTRACT-R060.5
- R-6: Seven duplicate `Depends:` lines sat between table rows and split the table. Each row cell already holds the same IDs. Closed by: MEDULLA-CONTRACT-R061, MEDULLA-CONTRACT-R004, MEDULLA-CONTRACT-R001.1, MEDULLA-CONTRACT-R001.2, MEDULLA-CONTRACT-R001.5, MEDULLA-CONTRACT-R055, MEDULLA-CONTRACT-R059
- R-7: The R060.5 row had no closing pipe. Closed by: MEDULLA-CONTRACT-R060.5
- R-8: Checked C-1 and C-3 to C-10, the R072.1 and R072.2 code IDEMPOTENCY_KEY_REUSED, the R053.9 Depends change and the dependency graph for cycles. All hold against the code. Closed by: MEDULLA-CONTRACT-R072.1
## Decision: release builds leave the unified set

Row: `MEDULLA-CONTRACT-R069.5`.

- **Observation.** The macOS wheel leg of the release workflow took 153 minutes at v3.3.5 (one cold pass: the engine extension in 137 minutes, the numeric module in 13). On main after R069 landed, the same leg was cancelled at the six-hour job cap before its primary pass finished. Both runs started from an empty compile cache.
- **Cause.** The v3.3.5 pass compiled 135 distinct crates. The later pass compiled 476 distinct crates (502 compile lines), including the query engine, dataframe, columnar-format, benchmark, plotting, HTTP client and TLS stacks. None of them is a dependency the wheel crates declare. They arrive through the generated workspace-hack crate, which 176 members depend on and which carries the union of every member's normal, build and dev dependencies. The same cause already took the xtask crate out of the traversal.
- **Server leg.** The macOS server executable leg went from 63 minutes (783 distinct crates) to 114 minutes (881 distinct crates). Part of the increase comes from the same unified set, for example the benchmark and plotting crates. Part comes from the line-table debug information that `MEDULLA-CONTRACT-R060.1` added to the `release-server` profile. That debug information is deliberate and stays.
- **Options considered.**
  - Exclude the wheel crates from the hack. This does not work: their in-workspace dependencies still depend on the hack and pull the union in.
  - Gate the hack line per member with a target cfg, as R069.4 does for wasm32. There is no cfg that tells a release build from a development build on the same target.
  - Run `cargo hakari disable` in each release job. This needs the tool installed on every leg, including inside the manylinux container, and the lock still has to be updated.
  - A standard-library script that makes the same edit to the manifest and the generated crate's lock entry. It proves that every lock entry stays reachable, so `--locked` holds. This was chosen.
- **Proof.** The bound test runs the edit on copies of the real manifest and lock. The release dispatch on the change measures the macOS leg against the budget in the row.

## Decision: structure follows the domain

Rows: `MEDULLA-CONTRACT-R085` to `MEDULLA-CONTRACT-R085.12`. Measured on the 3.3.5 tree at `e12c2fc28c` on 2026-12-17.

- **Inventory.** 247 crates under `crates/`, plus `tools/xtask` and the root package, make 249 workspace packages. They hold 1,782,904 lines of Rust under `crates/*/src` and 8,965 under `src/`. 46 crates sit within 2,000 lines of the 15,000-line cap.
- **Feature forwarding.** The manifests hold 28,821 feature entries, 20,915 of them forwards to another crate. The root manifest has 2,762 lines and 1,725 forwards. Every split re-forwards every feature.
- **Names.** 57 descriptions say "moved partition of" or "split from". The module `decide::` is in 14 crates, `dispatch::` in six and `source_ingestion` in three. 37 crates use the prefix `h`, which stands for method handlers. 178 descriptions start with the retired name `medulla-engine:`. 53 manifests omit `publish = false`. 245 carry the placeholder author `Repository Maintainers`.
- **Workspace-hack.** The crate is the cargo-hakari feature-union crate. 246 members and the root depend on it, 211 unconditionally and 35 under a wasm32 gate. No Rust source names it. Unit-graph counts, measured with `cargo build --unit-graph` and no compilation: `-p medulla-version` builds 947 third-party units with it and 0 without. `-p medulla-types` builds 564 with it and 69 without. `-p medulla-storage` builds 567 and 91, `-p medulla-numeric` 567 and 110, `-p medulla-core` 574 and 172, `-p medulla-handler-graph` 826 and 721. Ten test builds into one shared target compile 860 distinct third-party units with it and 892 without, so it saves 3.7 percent of a warm full sweep. 108 of 759 packages compile under more than one feature set without it. The release workflow already removes it before every release compile (R069.5). Wall-clock seconds were not measured: the build host carried load 6.6 to 12.6 on 8 cores with a virtual machine running, so the timed A/B is part of R085.8.
- **Test crates.** 25 crates, 208,910 lines. Three have a reason that survives the cap: the two helper crates and `medulla-sql-tests`, whose tests live in `tests/`. Two more are partly real: `medulla-server-served-handler-tests` needs all handler crates and `medulla-server-cluster-tests` needs the raft stack. 20 exist because test code counts toward the cap, and 8 of those partition another test crate. 99 dev edges point up the layers, 63 of them to `medulla-test-ambient-auth`.
- **Empty and unreachable crates.** 12 crates have a 7-line `lib.rs` and no dependent. `medulla-quantum-hardware` (one dev dependent), `medulla-quantum-jobs`, `medulla-quantum-workloads` and `medulla-tts-piper` are reachable from no shipped artifact in any feature set; commit `c260ef1b35` removed their links. `MEDULLA-QUANTUM-WISDOM-R001`, `-R004` and `-R008` name the quantum crates as their hosts; no row ships `medulla-tts-piper`.
- **Layers.** `pyproject.toml` has nine layers. The `lib.rs` headers use a second vocabulary ("Layer L5", "Layer F9") and the skill a third (0 to 7). Normal edges never point up. The constitution still says 25,000 lines and cites `scripts/crate_split/manifest.toml`, which does not exist.
- **Alternatives considered.** Keeping the hack and renaming it: rejected as the default because it saves 3.7 percent of a warm sweep and costs every cold leaf build. Renaming `medulla.generated`: rejected, because 350 files in other repositories import it. Deleting the three quantum crates: rejected, because the quantum-wisdom rows host their work there. Lifting the cap for test code: not decided here; R085.5 keeps the cap and lets the compile report decide merges.
