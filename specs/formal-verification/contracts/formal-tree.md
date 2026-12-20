# Contract: the formal tree, the pin and the check runner

Provider: medulla MEDULLA-FORMAL-VERIFICATION-R001.1
Consumer: medulla MEDULLA-FORMAL-VERIFICATION-R001.2
Consumer: medulla MEDULLA-FORMAL-VERIFICATION-R001.3

Owner: `MEDULLA-FORMAL-VERIFICATION-R001.1`. Consumers: every row whose test-spec entry binds a `tests/formal/` test, in this family and in the durable-kernel, branch-merge, placement, federated-query, lean-justification and decision-engine families. This document is the one place that states the toolchain version, the file layout, the commands and the naming rules; a row cites it and never restates a value that differs.

## The toolchain pin (exact values)

| Item | Value |
|---|---|
| Prover | Lean 4, release `v4.37.1` (`lean --version` reports version `4.37.1`, commit `6be762c4573d467cf3159beda61a8e74cc269a36`) |
| Elan toolchain name | `leanprover/lean4:v4.37.1` (the single line of `formal/lean-toolchain`, newline-terminated) |
| Math library | Mathlib, git tag `v4.37.1`, commit `58f6e1abecd1dd1ec62c854c5c1d0aa266502bcf`; its own `lean-toolchain` at that tag is `leanprover/lean4:v4.37.1`, so the project and the library share one compiler |
| Version digest | `12498fdd20192261366a6e6e9c3bbe81efd80a16f711ca1f3aa53ec00b5a8651`, the lowercase-hex SHA-256 of the bare string `4.37.1` (no newline). This is the value of `MEDULLA_LEAN_TOOLCHAIN_PIN` that the engine side holds (`MEDULLA-LEAN-JUSTIFICATION-R001`) and the `toolchain_digest` of a receipt (`R012`), because the lean-mcp connector reports `toolchain_version` as the bare version. |
| Library cache digest | the lowercase-hex SHA-256 of the bytes of the committed `formal/lake-manifest.json` (the lock that fixes Mathlib and every transitive package by commit); the prebuilt library files come from `lake exe cache get`, never from a build |

The standard version moves in one place: the implementing change edits `formal/lean-toolchain`, the Mathlib tag in `formal/lakefile.toml`, `formal/lake-manifest.json` (by `lake update`) and `formal/toolchain.toml` together, and the pin test fails when any one disagrees with the others. A move needs a Mathlib tag whose `lean-toolchain` equals the new Lean release; if none exists the standard stays.

## File layout (every path is new in 3.3.7)

| Path | Content |
|---|---|
| `formal/lean-toolchain` | `leanprover/lean4:v4.37.1` |
| `formal/lakefile.toml` | `name = "medulla_formal"`, one `[[require]]` with `name = "mathlib"`, `git = "https://github.com/leanprover-community/mathlib4.git"`, `rev = "v4.37.1"`; no `lean_lib` and no `lean_exe` (each model file is checked as a file, see below) |
| `formal/lake-manifest.json` | written by `lake update`, committed like `Cargo.lock` |
| `formal/toolchain.toml` | the pin data of the next section; read by the runner |
| `formal/bindings.toml` | the content bindings of `R001.3` |
| `formal/models/<name>.lean` | one model file per subsystem, `kebab-case` name, standalone: it imports only `Mathlib.*` modules and never another model file, because the lakefile declares no library for the models |
| `formal/bounds/<kernel>.toml` | one float bound declaration per float kernel (`R001.6`) |
| `target/formal/` | never committed: `registry.json`, `metrics.prom`, `tmp/`, `generated/` (statechart models), `repair/` |
| `tests/formal/_check.py`, `tests/formal/test_*.py`, `tests/formal/fixtures/` | the Python adapter and the bound tests |

`formal/toolchain.toml`:

```toml
schema = 1
[prover]
lean_version = "4.37.1"
elan_toolchain = "leanprover/lean4:v4.37.1"
lean_commit = "6be762c4573d467cf3159beda61a8e74cc269a36"
version_digest = "12498fdd20192261366a6e6e9c3bbe81efd80a16f711ca1f3aa53ec00b5a8651"
[library]
name = "mathlib"
rev = "v4.37.1"
commit = "58f6e1abecd1dd1ec62c854c5c1d0aa266502bcf"
manifest_sha256 = "<sha256 of formal/lake-manifest.json, written by the implementing change>"
```

The toolchain digest of a registry record is the lowercase-hex SHA-256 of the string `<lean_version>\n<lean_commit>\n<library.commit>\n<manifest_sha256>`.

## Naming

A formal id is `<ns>/<name>`, as in `bm/merge_laws`. Its Lean declaration is `Medulla.<ns>.<name>`, so a model file opens `namespace Medulla.bm` and declares `theorem merge_laws`. The namespaces of this repository: `bm` (branch merge), `dk` (durable kernel), `fq` (federated query), `lj` (lean justification), `fv` (formal verification), `plc` (placement), `qs` (quantum simulator), `sg` (statistical geometry), `ts` (time series), `sc_<machine>` (generated statechart models).

## Commands

All commands run from the repository root. The runner is the binary `formal_check` of the crate `medulla-prover`, built only with the cargo feature `formal-check` (off by default and absent from `default`, `full` and `all`, so no served build contains a process spawn).

| Purpose | Command |
|---|---|
| Install the pinned compiler (an operator step, never run by the runner) | `elan toolchain install leanprover/lean4:v4.37.1` |
| Fetch the prebuilt library | `cd formal && lake exe cache get` |
| Check one theorem | `cargo run --locked -p medulla-prover --features formal-check --bin formal_check -- check --model formal/models/branch-merge.lean --theorem bm/merge_laws` |
| Read one proof state | `... --bin formal_check -- state --model <path> --theorem <id>` |
| Validate a trace | `... --bin formal_check -- trace --subsystem <name> --trace <file> [--window]` |
| Differential oracle | `... --bin formal_check -- oracle --kernel <name> --seed <u64> --cases <n>` |
| Repair loop | `... --bin formal_check -- repair --model <path> --theorem <id> --proposer-cmd <command>` |
| The touched-proof gate | `python3 scripts/check_touched_proofs.py --base <sha> --head <sha>` |
| The tests | `python3 -m pytest tests/formal -q` |

The check itself is `lake env lean <wrapper>` run with the working directory `formal/`, where `<wrapper>` is the model file followed by the line `#print axioms Medulla.<ns>.<name>`, written to `target/formal/scratch/`. The runner never calls `lake build` and never downloads anything. Exit codes of every subcommand: 0 success, 1 a refusal (the JSON verdict is on stdout), 2 a usage error.

## Wire shape: the verdict

`formal_check check` prints one JSON object and `tests/formal/_check.py::check_theorem` returns it as the dataclass `CheckVerdict`:

```json
{"model": "formal/models/branch-merge.lean", "theorem": "bm/merge_laws", "proved": true,
 "seconds": 12.4, "refusal": null, "detail": "", "content_hash": "<64 lowercase hex>"}
```

A theorem is proved when the wrapper elaborates with no `error` message, no `sorry` warning, the named declaration exists, and `#print axioms` lists only `propext`, `Classical.choice` and `Quot.sound` (the same set as `PROOF_STANDARD_AXIOMS` of `MEDULLA-LEAN-JUSTIFICATION-R009`) or none.

## Refusal codes: the refusal codes of the family

All eleven codes are declared once, as the enum `FormalRefusal` in `crates/medulla-prover/src/proof_check.rs`; the Python adapter reads them from the verdict JSON and declares none.

`FORMAL_TOOLCHAIN_MISMATCH`, `FORMAL_TOOLCHAIN_MISSING`, `FORMAL_CHECK_FAILED`, `FORMAL_PROOF_STALE`, `FORMAL_TRACE_REJECTED`, `FORMAL_ORACLE_MISMATCH`, `FORMAL_EXACTNESS_CLAIMED_FOR_FLOAT`, `FORMAL_BOUND_EXCEEDED`, `FORMAL_REPAIR_EXHAUSTED`, `FORMAL_MACHINE_UNTOTAL`, `FORMAL_MACHINE_DEAD_STATE`.

None is a served wire code: no `ServerErrorCode` variant is added, no method returns them, and the engine binary never contains the runner.

## The content hash

The content hash of a binding is the lowercase-hex SHA-256 of the byte stream built from the files of the binding in ascending byte order of their repository-relative path: for each file, the path in UTF-8, one 0x00 byte, the decimal length of the file in bytes, one 0x00 byte, the file bytes as stored in git, and one 0x0A byte. A file that does not exist contributes the path, 0x00, the single character `-`, 0x00 and 0x0A. The files are: the model file and every path in `covers` of the binding.

## Metric and log line names (one set for every row)

- Log line, one JSON object per check on stderr: `formal check finished` with fields `model`, `theorem`, `verdict` (`proved` or the refusal code) and `seconds`.
- Metric, one gauge line per check appended to `target/formal/metrics.prom` in Prometheus text format: `medulla_formal_check_seconds{model="<path>",theorem="<id>",verdict="<proved|CODE>"} <seconds>`.

## Authoritative types

`FormalRefusal`, `ToolchainPin`, `CheckLimits` and `CheckVerdict` in `crates/medulla-prover/src/proof_check.rs` (new, MEDULLA-FORMAL-VERIFICATION-R001.1) are authoritative on the Rust side; `CheckVerdict` in `tests/formal/_check.py` mirrors the verdict JSON field for field.

## Test vectors

`tests/formal/fixtures/trivial.lean` (one theorem `fv/trivial`, proved) and the verdict JSON of the verdict section are the vectors every runner and adapter test loads; the fixtures named by each row's test-spec entry extend them.
