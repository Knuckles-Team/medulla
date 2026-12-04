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

## Unmaintained date-time crates

- Question: can the engine drop the four unmaintained date-time crates, and what replaces them?
- Finding: the advisories are unmaintained notices, not vulnerabilities. The workspace itself uses date-time parsing in one place, the `xsd:date` and `xsd:dateTime` checks in `medulla-h-ingest`. Most of the graph reaches the crates through the columnar, lake, query, object-store and consensus libraries.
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

## Open questions

- Does the merged `medulla-engine` test crate compile within 6 GiB? Recommended answer: yes at opt-level 0; if R074.9 shows more, split into two binaries named `integration` and `integration_served` by file prefix and raise the R074.4 limit to 2 for that package only.
