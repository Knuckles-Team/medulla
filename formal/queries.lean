/-
 Root module of the hand-written query-language models
 (MEDULLA-FEDERATED-QUERY-R757.1/.2). It imports every query model so
 `lake build queries` checks all of them.

 Unlike `models.lean`, this file is NOT generated: the statechart drift
 gate (`scripts/export_statecharts.py --check`) owns `models.lean` and
 `models/*.lean` byte-for-byte, so these hand-written modules live
 under `models/` but outside the generated roots (see `lakefile.lean`).

 The theorem files:

 * `models/query_rewrites.lean` — `fq/rewrite_rules_are_sound`
   (R757.1): every rewrite rule of the query rewriter preserves the
   answer set over the source schemas; the engine's answer-preserving
   federation rewrites (bind-join key pushdown, limit pushdown) are
   referenced as data, and the planted answer-changing rules are
   refused by the model's checker.
-/

import models.query_rewrites
