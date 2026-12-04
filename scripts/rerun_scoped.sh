#!/usr/bin/env bash
# MEDULLA-CONTRACT-R075.3: rerun the tests of exactly the named packages, with the features and
# the serial flag CI gives each, and never add the engine package.
#
#   scripts/rerun_scoped.sh <tag> <package>... [-- <nextest filter>...]
#
# The run lines come from `cargo xtask ci-affected-crates --packages ... --no-dependents`, the
# function CI uses, so a unit built here is the unit CI builds (the generated workspace-hack
# crate fixes the third-party feature set). `--workspace` is never used: nextest builds every
# test binary of the workspace before it filters. Refuses an unknown package with
# `RERUN_UNKNOWN_PACKAGE: <name>` and exit 2.
set -uo pipefail

if [ "$#" -lt 2 ]; then
  echo "usage: $0 <tag> <package>... [-- <nextest filter>...]" >&2
  exit 2
fi
tag="$1"
shift
packages=()
while [ "$#" -gt 0 ] && [ "$1" != "--" ]; do
  packages+=("$1")
  shift
done
[ "${1:-}" = "--" ] && shift
filters=("$@")
[ "${#packages[@]}" -gt 0 ] || { echo "usage: $0 <tag> <package>... [-- <nextest filter>...]" >&2; exit 2; }

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
work="$(mktemp -d "${TMPDIR:-/var/tmp}/rerun-scoped.XXXXXX")"
trap 'rm -rf "$work"' EXIT

cargo metadata --format-version 1 --no-deps --locked > "$work/metadata.json" || exit 2
for name in "${packages[@]}"; do
  if ! grep -q "\"name\":\"$name\"" "$work/metadata.json"; then
    echo "RERUN_UNKNOWN_PACKAGE: $name" >&2
    exit 2
  fi
done
cargo --locked xtask ci-affected-crates "$work/metadata.json" --packages "${packages[@]}" --no-dependents > "$work/runs.txt" || exit 2

rc=0
while IFS= read -r run; do
  [ -z "$run" ] && continue
  args="${run#\{tool\} }"
  args="${args/\{serial\}/}"
  threads=""
  case "$run" in *"{serial}"*) threads="--test-threads 1" ;; esac
  echo "::group::rerun $tag: nextest $args"
  # shellcheck disable=SC2086
  cargo nextest run --locked --no-fail-fast $args $threads "${filters[@]}" || rc=1
  echo "::endgroup::"
done < "$work/runs.txt"
exit "$rc"
