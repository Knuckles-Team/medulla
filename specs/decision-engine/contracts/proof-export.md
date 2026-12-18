# Seam: the proof export for the independent check

Provider: medulla MEDULLA-DECISION-ENGINE-R652.17
Consumer: medulla MEDULLA-DECISION-ENGINE-R652.17
Consumer: medulla MEDULLA-DECISION-ENGINE-R652.18

## Wire shape

The connector tool `lean_export` returns, for one declaration, an artifact reference in the connector's store (never a path). It also returns the metadata `export_digest` (SHA-256 of the artifact bytes), `export_format_version`, `declaration`, `statement_digest`, `toolchain_version`, `byte_length` and `axioms`. The artifact is the plain-text declaration export of the dependency closure of the one declaration. The engine worker reads the artifact by digest from the door. It checks the artifact with the permitted-axiom list of its own configuration.

## Refusal codes

`DECLARATION_NOT_FOUND`, `EXPORT_TOO_LARGE` (over the connector's `LEAN_EXPORT_MAX_BYTES`), `TOOLCHAIN_MISMATCH`, `TOOLCHAIN_MISSING`. The engine maps an oversize export to `INDEPENDENT_CHECK_TOO_LARGE`. It maps an unsupported format version to `INDEPENDENT_CHECK_FORMAT_UNSUPPORTED` and a truncated file to `INDEPENDENT_CHECK_EXPORT_INVALID`.

## Authoritative types

The export metadata is authoritative in lean-mcp (`lean_mcp/export.py`, planned). The engine type is `IndependentCheck` at `crates/medulla-epistemic/src/evidence.rs` (planned).

## Test vectors

`tests/test_export.py` in lean-mcp (planned) and `crates/medulla-proof-checker/tests/limits.rs` (planned) load the same vectors: a valid closure, a truncated file and an unsupported format version.
