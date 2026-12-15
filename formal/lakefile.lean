import Lake
open Lake DSL

-- MEDULLA-FORMAL-VERIFICATION-R001.8: the generated statechart models.
--
-- No mathlib and no network: every proof is computation on finite data
-- (`decide`, `rfl`) or the inductive definitions themselves, so the project
-- builds against the pinned toolchain alone (`formal/lean-toolchain`).
--
-- `models.lean` is the generated root module: it imports every emitted
-- machine module, so `lake build` checks all of them. The machine modules
-- under `models/` are emitted by `scripts/export_statecharts.py`; the drift
-- gate re-runs the generator and compares content hashes against
-- `formal/models/manifest.json`.
package formal where
  leanOptions := #[⟨`autoImplicit, false⟩]

@[default_target]
lean_lib models where
  globs :=
    #[.one `models,
      .one `models.durable_kernel_consensus,
      .one `models.durable_kernel_commit,
      .one `models.durable_kernel_writes,
      .one `models.durable_kernel_trace]

-- MEDULLA-FEDERATED-QUERY-R757.3/.4/.5/.7: the rule-language models.
--
-- Independent of the generated `models` lib (whose root module and content
-- the statechart drift gate owns — `scripts/export_statecharts.py`
-- regenerates `models.lean` and `models/*.lean` byte-identically, so the
-- hand-written reasoning modules must NOT live under those roots). The
-- `reasoning` lib is the import closure of `formal/reasoning.lean`, which
-- pulls in every hand-written reasoning model; `lake build` checks both.
-- Core-only: no mathlib, no network, pinned toolchain (`lean-toolchain`).
lean_lib reasoning

-- MEDULLA-FEDERATED-QUERY-R757.1/.2: the query-language models.
--
-- The same discipline as the `reasoning` lib: the import closure of
-- `formal/queries.lean`, pulling in every hand-written query model
-- outside the generated `models` roots the drift gate owns.
-- Core-only: no mathlib, no network, pinned toolchain (`lean-toolchain`).
lean_lib queries

-- MEDULLA-INCREMENTAL-VIEWS-R017.1: the incremental-view models.
--
-- The same discipline again: the import closure of
-- `formal/incremental.lean`, pulling in every hand-written incremental-view
-- model outside the generated `models` roots the drift gate owns.
-- Core-only: no mathlib, no network, pinned toolchain (`lean-toolchain`).
lean_lib incremental

-- MEDULLA-CONTRACT-R081.1: the wire-contract models.
--
-- The same discipline once more: the import closure of `formal/wire.lean`,
-- pulling in every hand-written wire model outside the generated `models`
-- roots the drift gate owns. Core-only: no mathlib, no network, pinned
-- toolchain (`lean-toolchain`).
lean_lib wire

-- MEDULLA-IDENTITY-R764: the identity isolation models. `Identity.lean` is
-- the hand-written root; the committed cells under `models/identity_cases.lean`
-- are emitted by `scripts/export_identity_models.py` and pinned by content
-- hash in `formal/identity-manifest.json`.
@[default_target]
lean_lib Identity
