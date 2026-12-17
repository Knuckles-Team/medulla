#!/usr/bin/env bash
# Build the Windows x86_64 release set for one commit on a Linux host
# (MEDULLA-CONTRACT-R070.5, job contract of MEDULLA-SDLC-R018.6).
#
#   windows_cross_build.sh --source <git dir> --commit <sha> --image <ref> \
#       --sysroot <dir> --sysroot-digest <sha256> --cache <dir> --out <dir> \
#       --builder <id> [--pass primary|reproduction] [--jobs N] [--memory 48g]
#
# Input: a commit, a toolchain (image plus sysroot digests) and the target. Output in
# <out>/<pass>/: wheel/, server/, symbols/, toolchain.txt, build.log and receipt.json.
# Phase 1 runs with network access and fetches only the locked crates and the pinned
# database library. Phase 2 runs with NO network, a read-only sysroot, no
# capabilities and the invoking user, so the build can reach nothing.
# No credential is mounted or passed in either phase.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
runtime="${CONTAINER_RUNTIME:-podman}"
source_dir="" commit="" image="" sysroot="" sysroot_digest="" cache="" out="" builder=""
pass=primary jobs=4 memory=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --source) source_dir="$2"; shift 2 ;;
        --commit) commit="$2"; shift 2 ;;
        --image) image="$2"; shift 2 ;;
        --sysroot) sysroot="$2"; shift 2 ;;
        --sysroot-digest) sysroot_digest="$2"; shift 2 ;;
        --cache) cache="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        --builder) builder="$2"; shift 2 ;;
        --pass) pass="$2"; shift 2 ;;
        --jobs) jobs="$2"; shift 2 ;;
        --memory) memory="$2"; shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done
for name in source_dir commit image sysroot sysroot_digest cache out builder; do
    [ -n "${!name}" ] || { echo "missing --${name//_/-}" >&2; exit 2; }
done
case "$pass" in primary | reproduction) ;; *) echo "bad --pass: $pass" >&2; exit 2 ;; esac
target=x86_64-pc-windows-msvc

# The commit must exist, and a build never reads a working tree: it reads `git archive`.
commit="$(git -C "$source_dir" rev-parse --verify "$commit^{commit}")"
tree="$(git -C "$source_dir" rev-parse "$commit^{tree}")"
epoch="$(git -C "$source_dir" log -1 --format=%ct "$commit")"
case "$epoch" in '' | *[!0-9]*) echo "bad commit time" >&2; exit 1 ;; esac

actual="$(python3 "$here/job_receipt.py" tree-digest "$sysroot")"
[ "$actual" = "$sysroot_digest" ] || {
    echo "SYSROOT_DIGEST_MISMATCH: the sysroot is $actual, the job names $sysroot_digest" >&2
    exit 1
}
image_id="$("$runtime" image inspect --format '{{.Id}}' "$image")"
toolchain_digest="$(
    { printf '%s\n%s\n' "$image_id" "$sysroot_digest"; cat "$here/../../docker/platform-builders/windows-cross/pins.env"; } \
        | sha256sum | cut -d' ' -f1
)"

work="$out/work-$pass"
result="$out/$pass"
rm -rf "$work" "$result"
mkdir -p "$work/source" "$work/target" "$result" "$cache/cargo" "$cache/duckdb"
git -C "$source_dir" archive --format=tar "$commit" | tar -x -C "$work/source"

common=(--rm --user "$(id -u):$(id -g)" --cap-drop all --security-opt no-new-privileges
    --env "HOME=/tmp/home" --env "SOURCE_DATE_EPOCH=$epoch" --env "PB_PASS=$pass"
    --env "PB_JOBS=$jobs" --env "PB_OUT=/out" --env "PB_TARGET=$target"
    --volume "$work/source:/build/source" --volume "$cache:/cache" --volume "$result:/out"
    --workdir /build/source)
[ -z "$memory" ] || common+=(--memory "$memory")

echo "== phase 1: fetch (network on)"
"$runtime" run "${common[@]}" --entrypoint /bin/bash "$image" \
    /build/source/scripts/platform_builders/windows_cross_inside.sh fetch 2>&1 | tee "$result/fetch.log"

echo "== phase 2: build (network off)"
set +e
"$runtime" run "${common[@]}" --network none --tmpfs /tmp:rw,exec,size=4g \
    --volume "$work/target:/build/target" \
    --volume "$sysroot:/xwin:ro" --env XWIN_CACHE_DIR=/xwin \
    --entrypoint /bin/bash "$image" \
    /build/source/scripts/platform_builders/windows_cross_inside.sh build 2>&1 | tee "$result/build.log"
status="${PIPESTATUS[0]}"
set -e
[ "$status" = 0 ] || { echo "BUILD_FAILED: exit $status, see $result/build.log" >&2; exit "$status"; }

python3 "$here/job_receipt.py" receipt --target "$target" --source-commit "$commit" \
    --source-tree "$tree" --toolchain-digest "$toolchain_digest" --builder "$builder" \
    --pass "$pass" --log "$result/build.log" \
    --artifacts "$result/wheel" "$result/server" "$result/symbols" --out "$result/receipt.json"
echo "built $commit ($pass); receipt $result/receipt.json"
