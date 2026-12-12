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
lean_lib models

-- MEDULLA-IDENTITY-R764: the identity isolation models. `Identity.lean` is
-- the hand-written root; the committed cells under `models/identity_cases.lean`
-- are emitted by `scripts/export_identity_models.py` and pinned by content
-- hash in `formal/identity-manifest.json`.
@[default_target]
lean_lib Identity
