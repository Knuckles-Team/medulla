# Seam: the release-candidate check run by the publication recovery script

Provider: medulla MEDULLA-CONTRACT-R070.5
Consumer: medulla MEDULLA-CONTRACT-R070.5

## Wire shape

`scripts/release_publication_recovery.py` hands every staged file to the release-candidate check, which exits 0 only when the sha256 of each file is listed in a passing evidence file for the commit. The rule is held by the provider and is not copied.

## Refusal codes

A host without the checker, an empty or absent staging directory, and an unlisted file each refuse and publish nothing.

## Authoritative types

The evidence file is owned by the provider; the script reads its pass flag and the listed digests only.

## Test vectors

The tests of R070.5 stage one listed and one unlisted file and assert the refusal of the second.
