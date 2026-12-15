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

* `models/query_translation.lean` — `fq/translation_equivalence`
  (R757.2): translating a query between the supported query languages
  and executing the translation returns the same answer set as
  executing the original — the engine's openCypher → SPARQL SELECT
  compile is referenced as data, and the planted translation errors are
  refused by the model's checker.

* `models/shape_validation.lean` — `fq/shacl_shex_validation_semantics`
  (R757.6): the SHACL and ShEx validators report exactly the violations
  the standards define — the engines' report pipelines and the declared
  shape semantics are both referenced as data, and the planted invented
  or missed violations are refused by the model's checkers.
-/

import models.query_rewrites
import models.query_translation
import models.shape_validation
