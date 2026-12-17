#!/usr/bin/env bash
# Runs INSIDE the windows-cross image (MEDULLA-CONTRACT-R070.5). Do not run it on a host.
#
#   windows_cross_inside.sh fetch   network on: locked crates and the pinned database library
#   windows_cross_inside.sh build   network off: server, wheels, fold, audits
#
# Reads from the environment: PB_PASS (primary|reproduction), PB_JOBS, SOURCE_DATE_EPOCH.
# The tree at /build/source is a clean `git archive` of one commit. Outputs go to /out.
set -euo pipefail

phase="${1:?usage: windows_cross_inside.sh fetch|build}"
target="${PB_TARGET:-x86_64-pc-windows-msvc}"
pass="${PB_PASS:-primary}"
jobs="${PB_JOBS:-4}"
env_target="${target//-/_}"
upper_target="$(printf '%s' "$env_target" | tr '[:lower:]' '[:upper:]')"
duckdb_zip_dir=/cache/duckdb

cd /build/source
mkdir -p "$HOME"

# A release artifact compiles only the dependencies its own crates declare
# (MEDULLA-CONTRACT-R069.5). Both phases apply it first so they see one lock file.
python3 scripts/release_dependency_closure.py

duckdb_archive_name() {
    python3 - "$target" <<'PY'
import sys
sys.path.insert(0, "scripts")
import fetch_duckdb_lib as f
pin = f.read_pin(f.DEFAULT_PIN)
platform = f.platform_for(pin, sys.argv[1])
print(pin[""]["url"].format(version=pin[""]["version"], platform=platform))
PY
}

if [ "$phase" = fetch ]; then
    cargo fetch --locked
    mkdir -p "$duckdb_zip_dir"
    url="$(duckdb_archive_name)"
    curl --proto '=https' --tlsv1.2 -fsSL "$url" -o "$duckdb_zip_dir/$(basename "$url")"
    echo "fetched $(cargo metadata --locked --offline --format-version 1 | python3 -c 'import json,sys; print(len(json.load(sys.stdin)["packages"]))') packages"
    exit 0
fi
[ "$phase" = build ] || { echo "unknown phase: $phase" >&2; exit 2; }

export CARGO_NET_OFFLINE=true
export CARGO_TARGET_DIR=/build/target
export CARGO_BUILD_JOBS="$jobs"
: "${SOURCE_DATE_EPOCH:?SOURCE_DATE_EPOCH must be set}"
[ -d /xwin/xwin ] || { echo "SYSROOT_MISSING: /xwin/xwin is not mounted" >&2; exit 1; }

# Toolchain facts for the receipt: one line per tool, no path of the host.
{
    rustc --version
    cargo --version
    cargo-xwin --version
    maturin --version
    clang-cl --version | head -n 1
    lld-link --version | head -n 1
    nasm -v
} > "${PB_OUT:-/out}/toolchain.txt"

# Path remaps. The one mechanism of the hosted legs (configure_rust_path_remap.py) writes
# CARGO_ENCODED_RUSTFLAGS, which cargo ranks above the target-specific variable the cross
# driver fills with its own search paths and linker flavour. Cargo reference: "Four
# mutually exclusive sources ... checked in order, with the first one being used:
# CARGO_ENCODED_RUSTFLAGS, RUSTFLAGS, target.<triple>.rustflags, build.rustflags".
# So the flags move into the target-specific variable, which the driver merges.
export "CC_${env_target}=clang-cl" "CXX_${env_target}=clang-cl"
remap_env="$(mktemp)"
python3 scripts/configure_rust_path_remap.py --github-env "$remap_env" --target "$target"
eval "$(python3 - "$remap_env" "$upper_target" <<'PY'
import shlex
import sys

values = {}
for line in open(sys.argv[1], encoding="utf-8", newline="\n").read().split("\n"):
    key, sep, value = line.partition("=")
    if sep:
        values[key] = value
flags = [f for f in values.get("CARGO_ENCODED_RUSTFLAGS", "").split("\x1f") if f]
for flag in flags:
    if any(ch.isspace() for ch in flag):
        sys.exit(f"RUSTFLAG_HAS_WHITESPACE: {flag!r}")
print(f"export CARGO_TARGET_{sys.argv[2]}_RUSTFLAGS={shlex.quote(' '.join(flags))}")
print("unset CARGO_ENCODED_RUSTFLAGS RUSTFLAGS")
for key, value in values.items():
    if key.startswith(("CFLAGS_", "CXXFLAGS_")):
        print(f"export {key}={shlex.quote(value)}")
PY
)"
rm -f "$remap_env"
flags_var="CARGO_TARGET_${upper_target}_RUSTFLAGS"
case "${!flags_var}" in
    *"-Clink-arg=/Brepro"*) ;;
    *) echo "BREPRO_MISSING: the link is not deterministic without /Brepro" >&2; exit 1 ;;
esac

# The prebuilt database library is the pinned archive the fetch phase downloaded.
export MEDULLA_WHEEL_TARGET="$target"
export MEDULLA_CARGO_BUILD="cargo xwin build"
url="$(duckdb_archive_name)"
export MEDULLA_DUCKDB_ARCHIVE="$duckdb_zip_dir/$(basename "$url")"
[ -f "$MEDULLA_DUCKDB_ARCHIVE" ] || { echo "DUCKDB_ARCHIVE_MISSING: run the fetch phase" >&2; exit 1; }

echo "== server"
bash scripts/build_release_server.sh

echo "== wheels"
unset MEDULLA_CARGO_BUILD
dist="/build/dist-$pass"
numdist="/build/numdist-$pass"
maturin build --release --locked --target "$target" --jobs "$jobs" --out "$dist"
maturin build --release --locked --target "$target" --jobs "$jobs" --out "$numdist" \
    -m crates/medulla-numeric/Cargo.toml --features python

echo "== fold"
# The same order as .github/actions/folded-wheel; the host tools below are native builds.
export CARGO_TARGET_DIR=/build/xtask-target
python3 scripts/inject_numeric_kernel.py "$(ls "$dist"/medulla-*.whl)" "$(ls "$numdist"/*.whl)"
python3 scripts/inject_ontology.py "$(ls "$dist"/medulla-*.whl)"
cargo --locked xtask inject-server-binary "$(ls "$dist"/medulla-*.whl)" \
    dist-server-bin/medulla-server.exe dist-server-bin/duckdb.dll
python3 scripts/strip_wheel_executables.py "$dist"/*.whl
python3 scripts/normalize_wheel_sbom.py "$dist"/*.whl
python3 scripts/normalize_wheel_build_paths.py "$dist"/*.whl
cargo --locked xtask wheel-privacy "$dist"/*.whl
cargo --locked xtask wheel-completeness --require-engine-kernel --require-server-binary "$dist"/*.whl

echo "== collect"
out="${PB_OUT:-/out}"
mkdir -p "$out/wheel" "$out/server" "$out/symbols"
cp "$dist"/medulla-*.whl "$out/wheel/"
cp dist-server-bin/medulla-server.exe dist-server-bin/duckdb.dll "$out/server/"
cp -r dist-server-symbols/. "$out/symbols/"
# The shipped wheel names exactly one platform: a cross build must not mislabel it.
case "$(ls "$out"/wheel)" in
    *win_amd64.whl) ;;
    *) echo "WHEEL_PLATFORM_WRONG: $(ls "$out"/wheel)" >&2; exit 1 ;;
esac
