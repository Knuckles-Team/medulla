"""A server whose crash does not resolve is refused (MEDULLA-CONTRACT-R060.6)."""

from __future__ import annotations

import shutil
import subprocess
import sys
from pathlib import Path

import pytest

pytestmark = [
    pytest.mark.no_engine,
    pytest.mark.spec("MEDULLA-CONTRACT-R060.6"),
    pytest.mark.skipif(
        not sys.platform.startswith("linux"),
        reason="only the Linux server prints a crash line",
    ),
]

SCRIPTS = Path(__file__).resolve().parents[2] / "scripts"
# A stand-in for the server: `--build-id`, and `--crash-trace` with the engine's line.
SERVER = """\
#define _GNU_SOURCE
#include <dlfcn.h>
#include <execinfo.h>
#include <stdio.h>
#include <string.h>
int main(int, char **);
#line 1 "crash_trace.rs"
__attribute__((noinline)) void crash_trace_probe(void) {
    void *frames[8]; Dl_info own, at; int count = backtrace(frames, 8);
    dladdr((void *)main, &own); fprintf(stderr, "crash trace of build-id " ID ":");
    for (int n = 0; n < count; n++)
        if (dladdr(frames[n], &at) && at.dli_fbase == own.dli_fbase)
            fprintf(stderr, " %#lx", (char *)frames[n] - (char *)own.dli_fbase - 1);
    fputc(10, stderr);
}
int main(int count, char **arguments) {
    if (count > 1 && !strcmp(arguments[1], "--build-id")) { puts(ID); return 0; }
    crash_trace_probe(); return 101;
}
"""


def _server(folder: Path, build_id: str) -> Path:
    folder.mkdir()
    (folder / "server.c").write_text(SERVER)
    command = ["cc", "-g", "-O0", f"-Wl,--build-id=0x{build_id}", f'-DID="{build_id}"']
    subprocess.run(
        [*command, "-o", "medulla-server", "server.c"], check=True, cwd=folder
    )
    return folder / "medulla-server"


def _split(server: Path) -> Path:
    symbols = server.parent / "symbols"
    script = SCRIPTS / "split_release_symbols.sh"
    subprocess.run(["bash", str(script), str(server), str(symbols)], check=True)
    return symbols


def _check(server: Path, symbols: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [
            sys.executable,
            str(SCRIPTS / "check_shipped_server.py"),
            str(server),
            str(symbols),
        ],
        capture_output=True,
        text=True,
        check=False,
    )


def test_the_crash_of_a_stripped_server_resolves_with_its_symbol_file(
    tmp_path: Path,
) -> None:
    server = _server(tmp_path / "one", "ab" * 20)
    unstripped = shutil.copy(server, tmp_path / "unstripped")
    symbols = _split(server)
    done = _check(server, symbols)
    assert done.returncode == 0, done.stderr
    size = server.stat().st_size
    assert f"shipped server: {size} bytes, build-id {'ab' * 20}" in done.stdout

    # The symbol file of another build, and none at all.
    other = _split(_server(tmp_path / "two", "cd" * 20))
    assert "not of build-id" in _check(server, other).stderr
    assert "no symbol file" in _check(server, tmp_path).stderr

    # A server that still holds its symbol table.
    shutil.copy(unstripped, server)
    done = _check(server, symbols)
    assert done.returncode == 1
    assert "SHIPPED_SERVER_REFUSED: it holds a symbol table" in done.stderr


def test_a_trace_without_source_lines_refuses_the_server(tmp_path: Path) -> None:
    server = _server(tmp_path / "one", "ab" * 20)
    symbols = _split(server)
    debug = symbols / "medulla-server.debug"
    subprocess.run(["objcopy", "--strip-debug", str(debug)], check=True)
    assert "does not resolve" in _check(server, symbols).stderr


def test_the_macos_server_loses_its_symbol_table_too(tmp_path: Path) -> None:
    calls = tmp_path / "calls"
    for name in ("uname", "dsymutil", "strip"):
        answer = "echo Darwin" if name == "uname" else f'echo {name} "$@" >> {calls}'
        (tmp_path / name).write_text(f"#!/bin/sh\n{answer}\n")
        (tmp_path / name).chmod(0o755)
    server = tmp_path / "medulla-server"
    server.write_bytes(b"server")
    script = SCRIPTS / "split_release_symbols.sh"
    subprocess.run(
        ["bash", str(script), str(server), str(tmp_path / "symbols")],
        env={"PATH": f"{tmp_path}:/usr/bin:/bin"},
        check=True,
    )
    # No option: `-S` would keep the symbol table.
    assert f"strip {server}" in calls.read_text().splitlines()
