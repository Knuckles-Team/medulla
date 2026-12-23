#!/usr/bin/env python3
"""Check the finished server of a release on Linux (MEDULLA-CONTRACT-R060.6).

    check_shipped_server.py <server> <symbols-dir>

The server must hold no symbol table, must start, and must carry the build-id of its
symbol file. Then the server crashes on purpose (``--crash-trace``), and the crash line
it prints must resolve, with the symbol file alone, to the function and the source file
that crashed. The size of the server is printed for the record. Any other result exits 1
with ``SHIPPED_SERVER_REFUSED``.

It runs in the release container, with the standard library and the binutils that split
the symbols.
"""

import os
import re
import struct
import subprocess
import sys
from typing import NoReturn

SHT_SYMTAB = 2
PROBE = r"crash_trace_probe\n.*crash_trace\.rs:\d+"


def has_symbol_table(data):
    """Whether the bytes of a 64-bit little-endian ELF file hold a symbol table."""
    (table,) = struct.unpack_from("<Q", data, 0x28)
    size, count = struct.unpack_from("<HH", data, 0x3A)
    kinds = [
        struct.unpack_from("<I", data, table + n * size + 4)[0] for n in range(count)
    ]
    return SHT_SYMTAB in kinds


def refuse(reason) -> NoReturn:
    raise SystemExit("SHIPPED_SERVER_REFUSED: " + reason)


def run(*command):
    done = subprocess.run(list(command), capture_output=True, text=True, check=False)
    return done.returncode, done.stdout, done.stderr


def check(server, symbols):
    """Refuse a server that cannot be shipped; return the line for the record."""
    server = os.path.abspath(server)
    debug = os.path.join(symbols, os.path.basename(server) + ".debug")
    if not os.path.isfile(debug):
        refuse("no symbol file " + debug)
    with open(server, "rb") as handle:
        if has_symbol_table(handle.read()):
            refuse("it holds a symbol table")
    code, printed, error = run(server, "--build-id")
    if code != 0:
        refuse("it does not start: " + error.strip()[-300:])
    build_id = printed.strip()
    if "Build ID: " + build_id not in run("readelf", "-n", debug)[1]:
        refuse("the symbol file is not of build-id " + build_id)
    code, _, error = run(server, "--crash-trace")
    line = re.search(r"^crash trace of build-id (\w+): (0x[0-9a-f x]+)$", error, re.M)
    if code == 0 or line is None or line.group(1) != build_id:
        refuse("a crash prints no trace of this build")
    frames = run("addr2line", "-f", "-C", "-e", debug, *line.group(2).split())[1]
    # Two lines for each offset: the function, then the file and the line.
    if not re.search(PROBE, frames, re.M):
        refuse("the crash trace does not resolve with the symbol file")
    size = os.path.getsize(server)
    return f"shipped server: {size} bytes, build-id {build_id}, crash trace resolved"


if __name__ == "__main__":
    if len(sys.argv) != 3:
        print("usage: check_shipped_server.py <server> <symbols-dir>", file=sys.stderr)
        raise SystemExit(2)
    print(check(sys.argv[1], sys.argv[2]))
