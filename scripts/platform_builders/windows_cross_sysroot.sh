#!/usr/bin/env bash
# Assemble the Windows C runtime and SDK sysroot ONCE (MEDULLA-CONTRACT-R070.5).
#
#   windows_cross_sysroot.sh --image <ref> --out <dir> --accept-microsoft-licence [--discover]
#
# The files this downloads are licensed by Microsoft to the operator who accepts the terms
# at https://go.microsoft.com/fwlink/?LinkId=2086102. The flag below is that acceptance:
# the script refuses to run without it. Never publish, bake into a public image or
# redistribute the output. With --discover the newest versions are fetched and printed so
# the operator can pin them in pins.env; without it the pinned versions are required.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
runtime="${CONTAINER_RUNTIME:-podman}"
image="" out="" accepted=no discover=no
while [ "$#" -gt 0 ]; do
    case "$1" in
        --image) image="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        --accept-microsoft-licence) accepted=yes; shift ;;
        --discover) discover=yes; shift ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done
[ -n "$image" ] && [ -n "$out" ] || { echo "usage: $0 --image <ref> --out <dir> --accept-microsoft-licence [--discover]" >&2; exit 2; }
[ "$accepted" = yes ] || { echo "LICENCE_NOT_ACCEPTED: pass --accept-microsoft-licence after reading the terms" >&2; exit 1; }

# shellcheck disable=SC1091
set -a; . "$repo/docker/platform-builders/windows-cross/pins.env"; set +a
if [ "$discover" = no ]; then
    [ -n "${XWIN_SDK_VERSION:-}" ] && [ -n "${XWIN_CRT_VERSION:-}" ] || {
        echo "SYSROOT_VERSIONS_UNPINNED: run once with --discover, then pin XWIN_SDK_VERSION and XWIN_CRT_VERSION" >&2
        exit 1
    }
fi
mkdir -p "$out"
sdk_env=() ; crt_env=()
[ -n "${XWIN_SDK_VERSION:-}" ] && sdk_env=(--env "XWIN_SDK_VERSION=$XWIN_SDK_VERSION")
[ -n "${XWIN_CRT_VERSION:-}" ] && crt_env=(--env "XWIN_CRT_VERSION=$XWIN_CRT_VERSION")
"$runtime" run --rm --user "$(id -u):$(id -g)" \
    --volume "$out:/xwin" --env XWIN_CACHE_DIR=/xwin --env "XWIN_VERSION=$XWIN_MANIFEST_MAJOR" \
    "${sdk_env[@]}" "${crt_env[@]}" \
    "$image" -c 'cargo xwin cache xwin'
echo "sysroot digest:"
python3 "$here/job_receipt.py" tree-digest "$out"
if [ "$discover" = yes ]; then
    echo "resolved versions (pin these in pins.env):"
    ls "$out/xwin/crt/include" >/dev/null 2>&1 && ls "$out/xwin/sdk/include" || true
    cat "$out/xwin/DONE" 2>/dev/null || true
fi
