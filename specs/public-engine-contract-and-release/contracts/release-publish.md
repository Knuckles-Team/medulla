# Seam: the candidate set that is signed off and published byte for byte

Provider: pipelines PIPE-RELEASE-R029.7
Consumer: medulla MEDULLA-CONTRACT-R070.13

## Wire shape

`scripts/release_candidate_set.py` writes `candidate.json` and `SHA256SUMS` beside the wheels and the source archive. The provider's contract `release-publish.md` states both shapes. `candidate.json` holds `commit`, `version`, `latest`, `images`, `github_release` and `starts`; a start proof holds `name`, `digest`, `by` and `steps`.

## Refusal codes

`START_PROOF_MISSING` and `START_PROOF_FOREIGN` refuse the set here. `pipelines-hook release-publish` refuses a set or a proof of another shape with `CANDIDATE_SET_INVALID`, and a program without a proof with `NOT_STARTED`.

## Authoritative types

The provider owns the shapes. This repository only writes them.

## Test vectors

`tests/test_release_candidate_set.py` writes a set with two wheels and two image platforms, and refuses it with one missing and one foreign proof.
