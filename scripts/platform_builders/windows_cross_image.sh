#!/usr/bin/env bash
# Build the Windows cross-build image (MEDULLA-CONTRACT-R070.5).
#
#   windows_cross_image.sh --base <image@sha256:digest> --tag <name>
#
# Refuses a base image that is not pinned by digest. Every download in the Containerfile
# is verified against docker/platform-builders/windows-cross/pins.env. The image holds no
# Windows C runtime and no Windows SDK. Set CONTAINER_RUNTIME to docker or podman.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
context="$repo/docker/platform-builders/windows-cross"
runtime="${CONTAINER_RUNTIME:-podman}"
base="" tag=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --base) base="$2"; shift 2 ;;
        --tag) tag="$2"; shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done
[ -n "$base" ] && [ -n "$tag" ] || { echo "usage: $0 --base <image@sha256:digest> --tag <name>" >&2; exit 2; }
case "$base" in
    *@sha256:????????????????????????????????????????????????????????????????) ;;
    *) echo "BASE_IMAGE_NOT_PINNED: the base image must end in @sha256:<64 hex digits>" >&2; exit 1 ;;
esac

# shellcheck disable=SC1091
set -a; . "$context/pins.env"; set +a
for name in RUSTUP_VERSION RUSTUP_INIT_SHA256 CARGO_XWIN_VERSION CARGO_XWIN_SHA256 \
            MATURIN_VERSION MATURIN_WHEEL_SHA256 RUST_TOOLCHAIN RUST_TARGET; do
    [ -n "${!name:-}" ] || { echo "PIN_EMPTY: $name" >&2; exit 1; }
done
# The image carries the toolchain of the checkout, never another one.
channel="$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$repo/rust-toolchain.toml")"
[ "$channel" = "$RUST_TOOLCHAIN" ] || {
    echo "TOOLCHAIN_PIN_DRIFT: rust-toolchain.toml says $channel, pins.env says $RUST_TOOLCHAIN" >&2
    exit 1
}

"$runtime" build --pull=never --file "$context/Containerfile" --tag "$tag" \
    --build-arg "BASE_IMAGE=$base" \
    --build-arg "RUSTUP_VERSION=$RUSTUP_VERSION" --build-arg "RUSTUP_INIT_SHA256=$RUSTUP_INIT_SHA256" \
    --build-arg "CARGO_XWIN_VERSION=$CARGO_XWIN_VERSION" --build-arg "CARGO_XWIN_SHA256=$CARGO_XWIN_SHA256" \
    --build-arg "MATURIN_VERSION=$MATURIN_VERSION" --build-arg "MATURIN_WHEEL_SHA256=$MATURIN_WHEEL_SHA256" \
    --build-arg "RUST_TOOLCHAIN=$RUST_TOOLCHAIN" --build-arg "RUST_TARGET=$RUST_TARGET" \
    "$context"
"$runtime" image inspect --format '{{.Id}}' "$tag"
