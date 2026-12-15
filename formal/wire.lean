/-
 Root module of the hand-written wire-contract models
 (MEDULLA-CONTRACT-R081.1). It imports every wire model so `lake build
 wire` checks all of them.

 Unlike `models.lean`, this file is NOT generated: the statechart drift
 gate (`scripts/export_statecharts.py --check`) owns `models.lean` and
 `models/*.lean` byte-for-byte, so these hand-written modules live
 under `models/` but outside the generated roots (see `lakefile.lean`).

 The theorem files:

 * `models/wire_round_trip.lean` — `WireRoundTrip.wire_round_trip`
   (R081.1): every served method, request envelope, and result in the
   modelled fragment survives the encode/decode round-trip unchanged —
   the engine's wire contract is referenced as data (the value shapes
   `rmp_serde` writes, the adjacent-tagged method fragment of
   `method_00.rs`, the flattened `Request` envelope, the served result
   shapes) — and the planted decoders are refused by the model's checker.
 * `models/schema_evolution.lean` — `SchemaEvolution.schema_evolution_compatibility`
   (R081.2): over every declared additive chain of schema generations,
   every pair reads each other's payloads — the `ChangeEnvelope` field
   table and the strict version gate are referenced as data, and the
   planted evolutions (append a required field, remove a core field,
   promote an optional one) are refuted with witnesses.
-/

import models.wire_round_trip
import models.schema_evolution
