# Builder jobs: the scripts a served build and test job runs

Provider: medulla MEDULLA-CONTRACT-R070.14
Provider: medulla MEDULLA-CONTRACT-R070.8
Provider: medulla MEDULLA-CONTRACT-R070.9
Consumer: arbora ARBORA-OPS-R070.5
Consumer: arbora ARBORA-OPS-R070.7

## Wire shape

A build job takes `source_commit`, `target` and `toolchain_digest` and returns the directories `wheel`, `server` and `symbols`, a build log and `receipt.json`. The receipt holds `kind`, `builder`, `target`, `source_commit`, `source_tree`, `toolchain_digest`, `inputs_digest`, `pass`, `result`, `log_digest`, `artifact_set` (a list of `{name, sha256, size}`) and `time`. It holds digests and names only.

A test job takes the wheel, a directory of dependency wheels, the golden image digest and the release version. It returns `smoke-receipt.json` with `result`, `checks`, `missing_checks`, `failed_checks`, `wheel_sha256` and `golden_image_sha256`.

## Refusal codes

- `BASE_IMAGE_NOT_PINNED`, `TOOLCHAIN_PIN_DRIFT`, `LICENCE_NOT_ACCEPTED`, `SYSROOT_VERSIONS_UNPINNED` and `SYSROOT_DIGEST_MISMATCH` for the image and sysroot steps.
- `BREPRO_MISSING` for a Windows link without the deterministic-hash flag.
- `GOLDEN_DIGEST_MISMATCH`, `WHEEL_NOT_WINDOWS`, `KVM_UNAVAILABLE` and `TOOL_MISSING` for the VM test.
- `INPUTS_DIFFER`, `ARTIFACT_NAME_DIFFERS` and `ARTIFACT_DIGEST_DIFFERS` for the repeat comparison.

## Authoritative types

- `scripts/platform_builders/job_receipt.py` receipt fields.
- `scripts/platform_builders/smoke_receipt.py` test receipt fields.

## Test vectors

- `tests/test_platform_builders.py::test_the_receipt_holds_digests_and_names_only`.
- `tests/test_platform_builders.py::test_two_builds_of_one_input_are_equal_and_a_differing_digest_is_named`.

## Owner rows

- Provider: medulla MEDULLA-CONTRACT-R070.14, MEDULLA-CONTRACT-R070.8 and MEDULLA-CONTRACT-R070.9.
- Consumer: arbora ARBORA-OPS-R070.5 and ARBORA-OPS-R070.7.
