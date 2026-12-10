# Local patches to pgwire 0.43.0

The patched spot carries a `medulla patch:` comment.

The upstream `examples/ssl/` key and certificate fixtures are not vendored. Only
the examples read them, at run time, and the examples are never built here.

## aws-lc-rs without its default features

**What changed.** The optional `aws-lc-rs` dependency is declared with
`default-features = false` and `features = ["aws-lc-sys"]`.

**Why.** pgwire uses aws-lc-rs only for `digest`, `hmac` and `pbkdf2` (SCRAM
authentication). Those modules need the `aws-lc-sys` backend and no other
feature. The default features also enable `ring-io` and `ring-sig-verify`, which
pull `untrusted` 0.7 for modules pgwire never uses. That puts a second version of
`untrusted` in the lock beside the 0.9 release the rest of the TLS stack uses.
Without the defaults, the lock holds one version.

**Removal.** This patch is dropped once upstream declares the dependency without
its default features.
