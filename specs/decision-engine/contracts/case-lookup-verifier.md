# Seam: the non-terminal case lookup used by the verifier port

Provider: medulla MEDULLA-DECISION-ENGINE-R911.8
Consumer: medulla MEDULLA-DECISION-ENGINE-R911.8

## Wire shape

Lookup `case_exists_nonterminal` takes a tenant and either a root cause key or a fingerprint with `starts_at`, and answers `exists`, the case id, the case state and the lease holder (empty when no lease is held). The lookup is read-only.

## Refusal codes

A tenant claim that differs from the caller refuses as every tenant-scoped lookup does; the codes are those of R911.8.

## Authoritative types

The answer type is the lookup answer of R911.8 in the engine; the verifier port reads `exists` and the lease holder and answers `holds_lease`.

## Test vectors

The tests of R911.8 hold the vectors: a case in `Suppressed` or `Closed` answers `exists` false, any other state answers true with the holder.
