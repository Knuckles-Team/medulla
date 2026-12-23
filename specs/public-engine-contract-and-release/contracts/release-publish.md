# Seam: the candidate set that is signed off and published byte for byte

Provider: pipelines PIPE-RELEASE-R029.7
Consumer: medulla MEDULLA-CONTRACT-R070.13
Consumer: medulla MEDULLA-CONTRACT-R070.15

## Wire shape

`scripts/release_candidate_set.py` writes `candidate.json` and `SHA256SUMS` beside the wheels, the source archive and the OCI archive of the server images. The provider's contract `release-publish.md` states both shapes. `candidate.json` holds `commit`, `version`, `latest`, `images`, `github_release`, `starts` and `symbols`; an entry of `symbols` holds `name` (the wheel), `file` (the archive) and `build_id`; a start proof holds `name`, `digest`, `by` and `steps`; an entry of `follows` holds `name`, `decided` and `reason`.

## Refusal codes

`START_PROOF_MISSING`, `START_PROOF_FOREIGN`, `RELEASE_FOLLOWS_INVALID`, `RELEASE_FOLLOWS_DIFFER`, `SYMBOL_ARTIFACT_MISSING`, `SYMBOL_ARTIFACT_DIGEST_MISMATCH` and `SHIPPED_SERVER_REFUSED` refuse the set here. `pipelines-hook release-publish` refuses a set or a proof of another shape with `CANDIDATE_SET_INVALID`, a program without a proof with `NOT_STARTED`, a platform wheel without its symbol file with `SYMBOLS_MISSING`, and an announced file that nobody named by hand with `FOLLOWS_NOT_ACCEPTED`.

## Authoritative types

The provider owns the shapes. This repository only writes them.

## Test vectors

`tests/test_release_candidate_set.py` writes a set with two wheels and two image platforms, and refuses it with one missing and one foreign proof. It also writes the two sets of a version with announced files.
