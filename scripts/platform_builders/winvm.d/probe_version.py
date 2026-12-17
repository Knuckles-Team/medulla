"""The packaged server prints the wheel version (as release_wheel_smoke.sh)."""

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
print(out)
