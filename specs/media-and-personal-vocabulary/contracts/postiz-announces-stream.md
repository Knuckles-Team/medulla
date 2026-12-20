# Seam: the post-to-stream mapping that sets `:announcesStream`

Provider: postiz-agent CONN-POSTIZ-AGENT-R009
Consumer: medulla MEDULLA-MEDIA-VOCAB-R652

## Wire shape

Medulla owns the term only: owl:ObjectProperty `:announcesStream` (domain
`:SocialPost`, range `:BroadcastStream`, no open-vocabulary equivalent) is declared in
`crates/medulla-core/ontology/media-v1.ttl` directly after `:SocialPost`, loaded through
`GraphSchemaSources::default()` → `current_core_catalog` → the `module: "media"` core
spec. Setting the link on a post whose body announces a stream URL is the social
scheduling connector's ingest mapping: the connector emits the link, medulla stores it
as mapped. No medulla mapping fixture sets it. Readers reach the link through
`Method::Uql`; the competency consumer is case `owncast.q2` of MEDULLA-CQ-CONN-R067.9.

## Refusal codes

The engine has no per-post refusal: the term is vocabulary-only and no shape in
`media-v1.shapes.ttl` constrains `:announcesStream`. Mapping refusals — a malformed
stream URL, a post that does not announce one — belong to the connector's ingest
mapping and are owned by CONN-POSTIZ-AGENT-R009, outside the engine wire.

## Authoritative types

`:announcesStream` in `crates/medulla-core/ontology/media-v1.ttl`; the domain and range
classes `:SocialPost` and `:BroadcastStream` in the same file.

## Test vectors

`crates/medulla-core/tests/media_vocab_b.rs::announces_stream_declared` (L1) asserts
the type, the domain and the range.
