#!/usr/bin/env bash
set -euo pipefail
python -m pip install --upgrade pip
# Install the BARE wheel — NO compatibility extra. The native kernel retired its
# interpreter-side NumPy dependency; `cargo xtask wheel-completeness` rejects both
# base and extra-gated NumPy metadata. Keep this smoke test independent from the
# developer-only parity environment below.
pip install --force-reinstall "$(ls dist/medulla-*.whl)"
# (1) The wheel installs no console script: the server is package data at
#     medulla/_bin/medulla-server, reached through medulla.server_binary.
if command -v medulla-server >/dev/null 2>&1; then
  echo "unexpected medulla-server console script from the wheel" >&2
  exit 1
fi
# (2) Import + compute the kernel FROM THE INSTALLED WHEEL. Run from a neutral
#     dir ($RUNNER_TEMP) — the repo checkout root holds the `medulla/`
#     SOURCE package (no compiled `.so`), and cwd is on sys.path for `python -c`,
#     so importing at the repo root would shadow the wheel and always fail.
wheel="$(ls "$PWD"/dist/medulla-*.whl)"
roundtrip="$PWD/scripts/release_server_roundtrip.py"
if command -v cygpath >/dev/null 2>&1; then roundtrip="$(cygpath -w "$roundtrip")"; fi
signing="$PWD/scripts/release_client_signing.py"
if command -v cygpath >/dev/null 2>&1; then signing="$(cygpath -w "$signing")"; fi
cd "${RUNNER_TEMP:-/tmp}"
python - <<'PY'
import importlib.metadata as metadata
import re

requirements = metadata.requires("medulla") or []
assert not any(
    re.split(r"[\\[<>=!~;]", requirement, maxsplit=1)[0].lower() == "numpy"
    for requirement in requirements
), requirements
PY
python -c "import medulla.numeric as n; values=[1.,2.,3.,4.]; assert n.sum(values)==10.0 and n.mean(values)==2.5, (n.sum(values), n.mean(values)); print('numeric kernel OK:', n.__file__, '| sum=', n.sum(values), 'mean=', n.mean(values), 'std=', n.std(values))"
python -c "import medulla.engine as e; print('engine kernel OK:', e.__file__, '| __engine__=', getattr(e, '__engine__', None))"
# (2b) The wheel's own codec signs each request body in the form of the last release
#      (MEDULLA-CONTRACT-R081.6). A codec that keeps the caller's key order passes every
#      test with sorted values and is refused by the engine for all others.
python -I "$signing"
# (3) The packaged server runs and reports the wheel's own version. The server binary
#     prints the Cargo (semver) spelling of the version and the package metadata the
#     PEP 440 spelling: a dev stamp reads `3.4.0-dev17` and `3.4.0.dev17` — one version,
#     two spellings (MEDULLA-CONTRACT-R084.5); a plain release has one spelling and the
#     two tuple members coincide.
python - <<'PY'
import importlib.metadata as metadata
import re
import subprocess

from medulla.server_binary import resolve_server_binary

binary = resolve_server_binary()
version = metadata.version("medulla")
out = subprocess.run(
    [binary, "--version"], capture_output=True, text=True, check=True
).stdout.strip()
semver = re.sub(r"\.dev(\d+)$", r"-dev\1", version)
assert out in (f"medulla-server {version}", f"medulla-server {semver}"), (out, version)
print("packaged server OK:", binary, "|", out)
PY
# (4) The package reports its own version (MEDULLA-CONTRACT-R070.2), and that is the
#     release version: RELEASE_VERSION is the pushed tag (`v1.2.3`) when this runs for a
#     release, otherwise the version in the built wheel's file name.
wheel_version="$(basename "$wheel" | sed -E 's/^medulla-([^-]+)-.*/\1/')"
EXPECTED_VERSION="${RELEASE_VERSION:-}"
EXPECTED_VERSION="${EXPECTED_VERSION#v}"
export EXPECTED_VERSION="${EXPECTED_VERSION:-$wheel_version}"
python -c "import os, medulla; reported = medulla.medulla_version(); assert reported == os.environ['EXPECTED_VERSION'] == medulla.__version__, (reported, os.environ['EXPECTED_VERSION']); print('medulla_version OK:', reported)"
# (5) The Windows wheel carries the Windows server executable.
case "${MEDULLA_WHEEL_TARGET:-}" in
  *-windows-*)
    WHEEL_PATH="$wheel" python - <<'PY'
import os
import zipfile

with zipfile.ZipFile(os.environ["WHEEL_PATH"]) as archive:
    names = set(archive.namelist())
assert "medulla/_bin/medulla-server.exe" in names, sorted(
    n for n in names if n.startswith("medulla/_bin/")
)
print("windows server executable OK: medulla/_bin/medulla-server.exe")
PY
    ;;
esac
# (6) The packaged server STARTS, WRITES, restarts and READS on this platform
#     (MEDULLA-CONTRACT-R070.10). A wheel whose server cannot open its store must never be
#     published: 3.3.3's Windows wheel installed and answered `--version`, yet its server
#     exited at startup. This runs on every platform leg before its publish step; -I keeps
#     the working directory off sys.path so the installed wheel is what is tested.
python -I "$roundtrip"
# (7) The same after a hard kill. A release leg sets START_PROOF: the file then says which
#     wheel, by digest, started, wrote, was killed, started again and read
#     (MEDULLA-CONTRACT-R070.13).
subject="$wheel"
if command -v cygpath >/dev/null 2>&1; then subject="$(cygpath -w "$subject")"; fi
python -I "$roundtrip" --hard-kill ${START_PROOF:+--proof "$START_PROOF" --subject "$subject"}
