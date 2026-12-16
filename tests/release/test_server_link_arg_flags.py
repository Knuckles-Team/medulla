"""The release server's link-arg flags reach the rustc invocation.

MEDULLA-CONTRACT-R066.3 requires the shipped server to resolve the library
riding beside it through its own directory; MEDULLA-CONTRACT-R060.1 requires
the GNU build-id link flag. EVIDENCED (dispatch run 48157884012): every
release job sets CARGO_ENCODED_RUSTFLAGS before scripts/build_release_server.sh
runs, and cargo reads that variable instead of RUSTFLAGS -- the script's plain
RUSTFLAGS export was silently dropped, the aarch64 server linked with
NEEDED libduckdb.so and no RUNPATH at all, and the packaged server exited 127
in the wheel smoke test. These contracts pin the flag routing without cargo.
"""

from __future__ import annotations

import os
import subprocess
from pathlib import Path

import pytest

pytestmark = [pytest.mark.no_engine]

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "build_release_server.sh"
UNIT = "\x1f"
HELPER = "medulla_append_rustc_link_arg"


def _helper_source() -> str:
    """The shipped helper definition, extracted verbatim from the script."""
    text = SCRIPT.read_text(encoding="utf-8")
    start = text.index(f"{HELPER}() {{")
    end = text.index("\n}\n", start) + len("\n}\n")
    return text[start:end]


def _invoke(flag: str, *, encoded: str | None, rustflags: str | None) -> dict[str, str]:
    env = {"PATH": os.environ["PATH"], "PYTHONDONTWRITEBYTECODE": "1"}
    if encoded is not None:
        env["CARGO_ENCODED_RUSTFLAGS"] = encoded
    if rustflags is not None:
        env["RUSTFLAGS"] = rustflags
    done = subprocess.run(
        [
            "bash",
            "-c",
            "set -eu\n"
            + _helper_source()
            + f'\n{HELPER} "$1"\n'
            + 'printf "ENCODED=%s\\nRUSTFLAGS=%s\\n"'
            + ' "${CARGO_ENCODED_RUSTFLAGS-}" "${RUSTFLAGS-}"',
            "probe",
            flag,
        ],
        capture_output=True,
        text=True,
        env=env,
        check=False,
    )
    assert done.returncode == 0, done.stderr
    out: dict[str, str] = {}
    for line in done.stdout.splitlines():
        key, _, value = line.partition("=")
        out[key] = value
    return out


@pytest.mark.spec("MEDULLA-CONTRACT-R066.3")
def test_the_rpath_flag_appends_to_the_encoded_variable_cargo_reads():
    remaps = UNIT.join(
        ["--remap-path-prefix=/build/home", "--remap-path-prefix=/build/source"]
    )
    out = _invoke("-Clink-arg=-Wl,-rpath,$ORIGIN", encoded=remaps, rustflags=None)
    assert out["ENCODED"] == remaps + UNIT + "-Clink-arg=-Wl,-rpath,$ORIGIN"
    units = out["ENCODED"].split(UNIT)
    assert len(units) == 3
    assert all(" " not in unit for unit in units)
    assert out["RUSTFLAGS"] == ""


@pytest.mark.spec("MEDULLA-CONTRACT-R060.1")
def test_the_build_id_flag_appends_as_a_single_token_too():
    out = _invoke(
        "-Clink-arg=-Wl,--build-id=sha1",
        encoded="--remap-path-prefix=/build/home",
        rustflags=None,
    )
    assert out["ENCODED"].endswith(UNIT + "-Clink-arg=-Wl,--build-id=sha1")
    assert all(" " not in unit for unit in out["ENCODED"].split(UNIT))


@pytest.mark.spec("MEDULLA-CONTRACT-R066.3")
def test_without_the_encoded_variable_the_plain_rustflags_append_still_works():
    out = _invoke(
        "-Clink-arg=-Wl,-rpath,$ORIGIN", encoded=None, rustflags="-C opt-level=s"
    )
    assert out["RUSTFLAGS"] == "-C opt-level=s -Clink-arg=-Wl,-rpath,$ORIGIN"
    assert out["ENCODED"] == ""


@pytest.mark.spec("MEDULLA-CONTRACT-R066.3")
def test_the_shipped_script_routes_every_link_arg_through_the_helper():
    text = SCRIPT.read_text(encoding="utf-8")
    assert 'medulla_append_rustc_link_arg "-Clink-arg=-Wl,--build-id=sha1"' in text
    assert 'medulla_append_rustc_link_arg "-Clink-arg=-Wl,-rpath,\\$ORIGIN"' in text
    assert 'medulla_append_rustc_link_arg "-Clink-arg=-Wl,-rpath,@loader_path"' in text
    body = text[text.index("medulla_build_release_server() {") :]
    assert "export RUSTFLAGS" not in body
