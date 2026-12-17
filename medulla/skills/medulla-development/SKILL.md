---
name: medulla-development
skill_type: skill
description: >
  Develop, build, test, and gate changes in the medulla engine repository. Use
  before adding a capability, changing the wire contract, or running the test/gate suite
  in this repo. Covers the Rust-native rule (new behaviour is a Rust crate exposed through
  the generated wire contract; Python/Go/JS are clients, not a second implementation),
  where heavy builds run, how to regenerate and check the contract, and the commit vs.
  manual pre-commit stages. Not for using the engine (use using-arbora) and not for live Kubernetes promotion (see medulla-deploy).
domain: development
license: MIT
tags: [medulla, rust, development, build, test, wire-contract, gates]
metadata:
  author: Genius
  version: '1.0.0'
---

# Medulla development

Use this skill from an medulla checkout before changing an engine
capability or its public contract. Start with the repository's
[engineering guide](https://github.com/Knuckles-Team/medulla-engine/blob/main/AGENTS.md)
and the instructions for your assigned lane; they own the current setup,
commands, resource limits, and publication rules.

## Step 0: route the feature

Route the feature before any code.

1. Read the [ecosystem boundaries standard](https://github.com/Knuckles-Team/pipelines/blob/main/reference/ecosystem-boundaries.md).
2. Split the feature into parts with its routing procedure.
3. If a part is not owned by medulla, stop work on that part. Write its row in the owner's `specs/`, then link it by ID.
4. Continue here only with the parts that medulla owns.

## Spec-driven flow

Run this before any code. Full table and gates: the Spec-driven development section of `AGENTS.md` and the [spec standard](https://github.com/Knuckles-Team/pipelines/blob/main/reference/spec-standard.md).

1. Read `.specify/memory/constitution.md`; create it from `.specify/templates/constitution-template.md` if absent (`speckit-constitution`).
2. Specify the feature: `speckit-specify` gathers the inputs and writes `specs/<stable-id>/spec.md` and `requirements.md`.
3. Clarify: resolve every `[NEEDS CLARIFICATION: ...]` marker (`speckit-clarify`).
4. Plan: `plan.md` from `.specify/templates/plan-template.md`, including Build contract, Production caller chain and Cross-repo seams (`speckit-plan`).
5. Tasks: `tasks.md` lines `- [ ] T001 [P] [US1] <ROW-ID> ...` (`speckit-tasks`).
6. Analyze: fix the gaps and fill `checklists/requirements.md` (`speckit-analyze`).
7. Implement and land with the delivery contract in this skill (`speckit-implement`); release through pipelines `releases/*.yml` bundles.

Never write code for a row that is not SPECIFIED. Feature directories use the stable spec ID, never a numbered prefix. The state is computed from rows, `Spec:` trailers and test bindings; never write `status.json` or a `Status:` line.

## Delivery contract

Specs are already designed. The work is implementation.

**A row is delivered when**
- its behaviour is fully implemented, as the row says;
- it is wired to its production entry point (a production caller exists outside the new code and its tests);
- every test level its test-spec names passes;
- the tests are bound to the row;
- the gates verify it.

There is no time limit, no size limit per agent or per change, and no rule about how many agents deliver a row.

**Recommendations (optional)**
- Extend first: find the spec row that owns the behaviour (`git grep -n "<term>" -- specs`), cite its ID in the commit `Spec:` trailer, and reuse the existing function or module rather than adding a second implementation.
- Group rows that share an entry point into one bundle and deliver bundles in dependency order, producer first. Split a requirement into `<ID>.<n>` children when it names more than 2 code roots or is cross-repo; the destination repository copies a behaviour first, then the source switches importers and deletes.
- Net-new work can be sliced: `.1` typed model plus validation and refusal tests, `.2` the one entry point that uses it, `.3`+ each further behaviour.
- Every delivered ID gets at least one test bound to it in the same PR. Python: `@pytest.mark.spec("<ID>")`. Rust and TypeScript: a `// spec: <ID>` line directly above the test. Never write generated status files; the state is computed.
- Run the targeted tests for the change; leave the full suite to the main-branch gates.
- Report the PR URL, requirement IDs, test result, and any `ID:<main sha>` proof for rows already on main.

**Before every push**
- Work in a real `git worktree add` from `origin/main`. Never edit a shared checkout, never `git stash`, never `git add -A`, never force-push.
- Run the repo's own pre-commit on the changed files: `uvx --from pre-commit==4.6.0 pre-commit run --files $(git diff --name-only origin/main...HEAD)`. Fix every failure. No `noqa`, `type: ignore`, skip, xfail or whitelist entries to pass a gate.

**Landing**
- Open the pull request and merge it when every required check is green. Mechanical conflicts (generated files, Markdown) resolve by merging `origin/main`; real conflicts are additive in most cases and are resolved, not deferred.
- Full CI on main catches what the pull-request subset missed; regressions are fixed forward.

## Bulk delivery

High-rate delivery follows the [bulk delivery standard](https://github.com/Knuckles-Team/pipelines/blob/main/reference/bulk-delivery.md).

- Four separate stages, run by different workers: writing, batched validation, fixing red results only, and automatic merge on green.
- Writers implement one served-method slice of at most 8 rows, push the branch, and never build, test or wait on CI. They format only and run both hook stages.
- Validation workers build branches in batches and record green as a commit status on the exact head SHA.
- A writer never makes an open design choice. It records the question; the decision is written into the owning spec row first, then the row is implemented.
- Only rows implemented completely, with their bound test, go in the `Spec:` trailer. Remainders are re-queued.

## Choose the owning implementation

Engine behavior belongs in Rust: locate the responsible crate under `crates/`
or the server/facade under `src/` before editing a client. The Python package
contains the client and generated type projections. Go and JavaScript bindings
consume the generated contract. A client-only implementation does not make an
engine capability available.

Keep orchestration and source connectors in their own repositories. Treat
existing descriptors and dispatch code as authoritative when prose has drifted.

## Plan bounded validation

Identify the touched crate and the tests that reach its public entry point.
Coordinate a build-host slot before starting native work; use the assigned CPU,
memory, time, and artifact limits. A narrow local check cannot establish the
full feature matrix or qualify a release wheel.

The relative output directory in `.cargo/config.toml` separates worktree build
artifacts. Do not redirect concurrent worktrees into one shared Cargo target.
Consult the engineering guide's setup section for bootstrap and general
per-crate commands; the scoped `medulla-types` shortcut below is for local feedback.

Record the tested source identity, enabled features, executed checks, and any
unexecuted work. A missing prerequisite is an evidence gap, not a passed gate.

### Fast scoped `medulla-types` validation

For producer-only batches, reuse the assigned warm validation worktree and its
existing `target-isolated` across sequential batches. Integrate published
changes with normal merges, preserve original branches and cached artifacts,
and freeze the tested source before compiling. Keep concurrent worktrees on
their own targets.

Use the package-only override below for fast local feedback. It changes only
`medulla-types` test optimization to 0; preserve assertions, selected tests, dependency
profiles, features, and incremental settings. Do not edit repository Cargo
profiles or change full optimized CI. Keep three jobs and the existing test
profile's debug level 0, incremental compilation, and 256 codegen units.

Select affected filters and build once with `contract-schema`; later filters
reuse that binary. For the harness and guardrail producer batch:

```bash
for filter in harness_config measured_fact decision::guardrail; do
  CARGO_BUILD_JOBS=3 CARGO_PROFILE_DEV_DEBUG=0 \
    cargo --config 'profile.test.package.medulla-types.opt-level=0' \
    test -p medulla-types --lib --offline --no-default-features \
    --features contract-schema "$filter" || exit
done
```

Avoid a second normal-feature build when schema-enabled tests cover the same
producer code. Keep the assigned time bound; report the exact source, selected
filters, terminal results, and Cargo compile time separately from setup and
cached test time. This local shortcut does not establish optimized, facade, or
served acceptance.

## Change a wire capability

Find the capability's descriptor in `crates/medulla-capabilities/src/domains/` and
trace it through the server dispatch. The method catalog and its digest are
computed from the descriptor rows at run time; update the Python wire model in
`medulla/generated/` by hand to match the Rust serde types.

The generator invocation and its configured features are maintained in
`.config/pre-commit.yaml` under `engine-contract-check`. For the Go and
JavaScript codec artifacts, use `scripts/build_method_codec_wasm.py` and its
check mode; changing only one embedded copy leaves clients inconsistent.

If a contract must land before its implementation, inspect
`src/server/contract_wave.rs`. Its pending-method machinery exposes an explicit
`METHOD_NOT_YET_SERVED` result. Keep that declaration until the real handler
lands; a generated client method alone is not serving evidence.

## Run the applicable gates

Use the engineering guide's command section and `.config/pre-commit.yaml` as
the gate definitions. Commit-stage checks cover the fast source boundaries;
manual and hosted checks cover the broader feature, scanner, and wheel work.
`scripts/ci_parity.sh` composes the local tiers when that workload is authorized.

### Publish a frozen, explicit range

Fetch the intended target's remote refs before the first push (for example,
`git fetch origin refs/heads/main:refs/remotes/origin/main`). Finish generators,
including spec status, and commit their outputs before freezing the candidate.
Record the immutable source `HEAD_SHA`, the PR merge-base against the fetched
target, and the actual outgoing push base `BASE_SHA`; these can differ. For an
existing remote branch, the push base is its advertised old SHA. For a new branch,
pre-commit 4.6.2 finds commits absent from local `--remotes=origin` refs and uses
the first outgoing commit's parent; a root commit selects all files. Stale remote
refs can therefore widen the push range beyond the PR diff.

With those recorded SHAs, run both configured stages:

```bash
pre-commit run --config .config/pre-commit.yaml --hook-stage pre-commit \
  --from-ref "$BASE_SHA" --to-ref "$HEAD_SHA"
pre-commit run --config .config/pre-commit.yaml --hook-stage pre-push \
  --from-ref "$BASE_SHA" --to-ref "$HEAD_SHA"
```

Check the PR merge-base range too if it includes files outside the push range.
Record the checked file count and each stage's result. Keep the checkout frozen
through both stages: 4.6.2 compares the entire worktree diff before/after each hook,
so another writer can falsely produce “files modified by this hook.” If a hook or
generator changes files, commit the result and check the new immutable range.
Verify `git status --short` and `git rev-parse HEAD` before ordinary `git push`;
preserve and explicitly account for pre-existing unrelated dirty/untracked files.
Do not disable installed hooks or suppress genuine manifest-triggered full Rust
checks. Setting `PRE_COMMIT_FROM_REF` externally does not fix a push range: the
hook runner overwrites it from its computed arguments.

Record pre-commit's version and the resolved pipelines checkout SHA. Its cache
lookup uses the literal repository/ref key, so `pipelines@main` can reuse an old
checkout. Keep the sanctioned `rev: main`; when refresh is needed, use a separate
refreshed `PRE_COMMIT_HOME` and preserve shared caches. These behaviors were
checked in pre-commit 4.6.2's `commands/hook_impl.py::_pre_push_ns`,
`commands/run.py` (range environment and worktree diff comparison), and
`store.py::_new_repo`; recheck those sources when upgrading the runner.

Investigate each failure at the failing source and revision. Do not hide an
unavailable tool with a skip, weaken a scanner, or call an advisory result a
clean census. Passing focused tests does not waive a red security check.

## Keep shared work isolated

Create a separate checkout or ordinary Git worktree for the assigned change.
Avoid harness-managed worktree setup that can alter shared Git configuration.
The stash belongs to the whole repository, so it is not a lane-local backup.
Stage reviewed paths explicitly and inspect the resulting patch before commit.
Leave other owners' changes, build slots, and publication decisions alone.

## Server package

The server and its subcommands (`restore`, `migrate-shards`, `rf019-observe`,
`lake-fixture-export`) are engine code in this repository, and so is its packaging. There
is one PyPI distribution, `medulla`: every platform wheel carries the server executable
for its platform at `medulla/_bin/medulla-server` (`.exe` on Windows).

- `.github/actions/folded-wheel` builds it with `scripts/build_release_server.sh`
  (`--profile release-server --features full,ast-extended`; inside the manylinux
  container on Linux, natively on macOS and Windows) and folds it in with
  `cargo xtask inject-server-binary`. `cargo xtask wheel-completeness --require-server-binary`
  requires it. Build it on a build host, never on a workstation. The `release-server`
  Cargo profile is size-optimised with `panic = "unwind"`.
- `medulla/server_binary.py` `resolve_server_binary()` returns the packaged path only and
  raises `ServerBinaryNotFoundError` when it is absent (an sdist or source install).
  `medulla-server --version` prints the release version.
- `docker/Dockerfile` builds the server image from the Linux `medulla` wheel staged in
  `docker/wheels`; `release.yml` jobs `server-image` and `server-manifest` push one image
  per architecture by digest and join them into one tag on `v*` tags.
- The version moves with the engine through `.config/bumpversion.cfg`; the server has no
  separate version.

## Guardrails and the layer model

Before adding a crate, constant, predicate, table list, helper, gate or a second route to an existing capability, read `references/guardrails.md`: twelve guardrails with what enforces each, the authorization model, the crate layer model, the gate-authoring rules, the MutationBatch scope-versus-domain contract, an anti-sprawl checklist and the seven failure patterns. The deep material sits beside it: `references/authorization-reference.md`, `references/architecture-reference.md`, `references/gates-reference.md`, `references/mutation-batch-reference.md`, `references/failure-patterns-reference.md` and `references/build-and-test-reference.md`; the full text of sections 1, 4 and 8 is in `references/authorization-model-section.md`, `references/gate-authoring-section.md` and `references/build-and-test-rules-section.md`. Counts and paths in them are dated; re-derive a number with the command beside it before you cite it.

## Release

Summary in `AGENTS.md` "Release". Bump first, tag last. A tag on a commit with the previous version rebuilds the old version. PyPI then refuses it.

1. Bump first: run `bump2version --config-file .config/bumpversion.cfg --no-tag patch` (or `minor`, `major`, or `--new-version X.Y.Z`). The wheel version is dynamic from `crates/medulla-pyengine/Cargo.toml` `[package].version`. The config also moves root `Cargo.toml`, `Cargo.lock`, `README.md` and `docker/Dockerfile`. Refresh the lock (`cargo update --workspace`) and any fixture that embeds the version. Then open the PR.
2. Merge the bump PR to `main`.
3. On the merged `main` commit, confirm `crates/medulla-pyengine/Cargo.toml` and `current_version` in `.config/bumpversion.cfg` equal the intended `X.Y.Z`. PyPI must not have that version: `curl -s -o /dev/null -w '%{http_code}' https://pypi.org/pypi/medulla/X.Y.Z/json` prints `404`. Alternatively run `python3 -I <pipelines>/.github/actions/verify-release-version/verify_release_version.py --root . --ref refs/tags/vX.Y.Z` once it is on pipelines `main`.
4. Only then push the tag `vX.Y.Z` on that commit; `release.yml` triggers on `v*`.
5. Confirm the `medulla` wheels and sdist are on PyPI at `X.Y.Z`.
6. Tag on the wrong commit and nothing published: delete the tag and re-tag. Anything published: cut the next patch, because PyPI never accepts a file twice.

## Operations are separate

Use `medulla-deploy` for rollout, `medulla-migrations` for store
changes, and `medulla-troubleshooting` for runtime diagnosis. A source
repair or development wheel is not authorization for production promotion.
