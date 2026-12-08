#!/usr/bin/env bash
# Package the split debug symbols of one release platform (MEDULLA-CONTRACT-R060.2).
#
#   package_release_symbols.sh <platform> <binary> <symbols-dir> <out-dir>
#
# Writes <out-dir>/symbols-<platform>-<build-id>.tar.zst and its .sha256. The build-id
# is read from the shipped <binary> by scripts/read_build_id.py. The archive is a tar
# of <symbols-dir> with sorted names, mtime SOURCE_DATE_EPOCH and owner 0, compressed
# with `zstd -19`, so one input yields one archive. The archive and the sidecar are
# written by Python (scripts/write_deterministic_tar.py and hashlib), never by GNU
# tar or the coreutils checksum tool: the macOS runners carry BSD tar and no such
# tool, and the GNU-only flags cost the macos-aarch64 leg of dispatch run 48022692762.
set -euo pipefail

if [ "$#" -ne 4 ]; then
    echo "usage: $0 <platform> <binary> <symbols-dir> <out-dir>" >&2
    exit 2
fi
platform="$1"
binary="$2"
symbols="$3"
out="$4"
[ -f "$binary" ] || { echo "no such binary: $binary" >&2; exit 1; }
[ -d "$symbols" ] || { echo "no such symbols directory: $symbols" >&2; exit 1; }
: "${SOURCE_DATE_EPOCH:?SOURCE_DATE_EPOCH must be set}"

here="$(dirname "${BASH_SOURCE[0]}")"
build_id="$(python3 "$here/read_build_id.py" "$binary")"
mkdir -p "$out"
archive="$out/symbols-$platform-$build_id.tar.zst"
command -v zstd >/dev/null 2>&1 || { echo "zstd is required to compress the symbol archive" >&2; exit 1; }
python3 "$here/write_deterministic_tar.py" "$symbols" "$SOURCE_DATE_EPOCH" \
    | zstd -19 -q -f -o "$archive"
# The sidecar keeps the "<hash>  <name>" format of the coreutils checksum
# tool, written by hashlib because that tool is another GNU-ism the macOS
# runners do not carry.
python3 - "$archive" <<'PY'
import hashlib
import pathlib
import sys

archive = pathlib.Path(sys.argv[1])
digest = hashlib.sha256()
with archive.open("rb") as handle:
    for chunk in iter(lambda: handle.read(1 << 20), b""):
        digest.update(chunk)
(archive.parent / f"{archive.name}.sha256").write_text(
    f"{digest.hexdigest()}  {archive.name}\n", encoding="utf-8"
)
PY
echo "symbols: $archive"
