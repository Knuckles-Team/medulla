/-
 Root module of the hand-written reasoning models
 (MEDULLA-FEDERATED-QUERY-R757.3/.4/.5/.7). It imports every reasoning
 model so `lake build` checks all of them.

 Unlike `models.lean`, this file is NOT generated: the statechart drift
 gate (`scripts/export_statecharts.py --check`) owns `models.lean` and
 `models/*.lean` byte-for-byte, so the rule-language lane keeps its
 modules out of those roots (see `lakefile.lean`).

 The four theorem files:

 * `models/reasoning_language.lean` — the ONE hand-written mirror of the
   rule engine sources (syntax.rs / engine.rs / builtins.rs): the rule
   AST, the accepted-language refusals, the body join, the confidence
   merge, and the bounded round-based fixpoint.
 * `models/reasoning_soundness.lean` — `fq/rules_are_sound` (R757.3):
   every fact the fixpoint derives is a logical consequence of the
   premises and the rule set.
 * `models/reasoning_stratification.lean` —
   `fq/stratified_programs_have_unique_models` (R757.4): the accepted
   language has no negation, so every program stratifies at level 0, and
   the well-founded model (the least Herbrand model) exists and is
   unique.
 * `models/reasoning_fixpoint.lean` — `fq/fixpoint_computation_terminates`
   (R757.5): on a finite Herbrand base the fixpoint is reached in at most
   |B| + 1 rounds, and the engine's step bound is a safety property.
 * `models/reasoning_equivalence.lean` —
   `fq/reasoning_matches_reference_semantics` (R757.7): on the shipped
   core schema's Horn (RDFS/RL) fragment, the interactive path's answers
   equal the reference semantics (soundness both ways).
-/

import models.reasoning_language
import models.reasoning_soundness
import models.reasoning_stratification
import models.reasoning_fixpoint
import models.reasoning_equivalence
