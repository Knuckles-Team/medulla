/-
 Root module of the hand-written incremental-view models
 (MEDULLA-INCREMENTAL-VIEWS-R017.1). It imports every incremental-view
 model so `lake build incremental` checks all of them.

 Unlike `models.lean`, this file is NOT generated: the statechart drift
 gate (`scripts/export_statecharts.py --check`) owns `models.lean` and
 `models/*.lean` byte-for-byte, so these hand-written modules live
 under `models/` but outside the generated roots (see `lakefile.lean`).

 The theorem file:

 * `models/incremental_views.lean` — `iv/incremental_equals_full_recompute`
   (R017.1): the incremental view maintenance over an input sequence yields
   the same view as a full recomputation over the same sequence — the
   engine's set-mode membership circuit is referenced as data (the signed-row
   delta derivation of R001.1, the per-stage weight fold, the read-time
   recurrence, the from-scratch recompute), and the planted drift rules are
   refused by the model's checker.
-/

import models.incremental_views
