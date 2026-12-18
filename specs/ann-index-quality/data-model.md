# MEDULLA-ANN-INDEX-QUALITY — Data model

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Entities

### ElementType

- Values: `f32`, `bf16`, `f16`. The default is `f32`.
- Owner: `crates/medulla-ann/src/lib.rs`, with the persisted tag in the header of `crates/medulla-ann/src/persist.rs` (`MEDULLA-ANN-INDEX-QUALITY-R007`).
- Rule: an index declares its element type once, at creation. A half index stores two bytes per element and compares in f32. A persisted header with an unknown tag refuses.
