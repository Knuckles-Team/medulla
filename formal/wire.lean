/-
 Root module of the hand-written wire-contract models
 (MEDULLA-CONTRACT-R081.1). It imports every wire model so `lake build
 wire` checks all of them.

 Unlike `models.lean`, this file is NOT generated: the statechart drift
 gate (`scripts/export_statecharts.py --check`) owns `models.lean` and
 `models/*.lean` byte-for-byte, so these hand-written modules live
 under `models/` but outside the generated roots (see `lakefile.lean`).

 The theorem file:

 * `models/wire_round_trip.lean` — `WireRoundTrip.wire_round_trip`
   (R081.1): every served method, request envelope, and result in the
   modelled fragment survives the encode/decode round-trip unchanged —
   the engine's wire contract is referenced as data (the value shapes
   `rmp_serde` writes, the adjacent-tagged method fragment of
   `method_00.rs`, the flattened `Request` envelope, the served result
   shapes) — and the planted decoders are refused by the model's checker.
-/

import models.wire_round_trip
