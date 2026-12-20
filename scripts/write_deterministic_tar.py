#!/usr/bin/env python3
"""Write one deterministic tar of a directory to stdout (MEDULLA-CONTRACT-R060.2).

The release symbol packaging needs its archive contract -- sorted member
names, mtime ``SOURCE_DATE_EPOCH``, owner 0 -- on every release runner. GNU
tar's ``--sort=name``, ``--owner``, ``--group``, ``--numeric-owner`` and
``--mtime`` flags do not exist in the BSD tar of the macOS runners (dispatch
run 48022692762, server-binary macos-aarch64, died here after a two-hour
build), so the archive is written here with the Python standard library
instead: the root ``.`` member comes first, then every entry of the directory
sorted by name, every member carries the epoch mtime and uid/gid 0 with
empty names, and the format is fixed, so one input yields one archive on
every platform.

The archive is staged in a temporary file and then streamed to stdout:
``tarfile`` records the starting offset with ``fileobj.tell()``, which a
pipe refuses (Python 3.14 raises ``OSError: [Errno 29] Illegal seek`` on a
piped ``sys.stdout.buffer``). A file target is seekable on every Python the
runners carry, so the streaming format stays version-independent.
"""

from __future__ import annotations

import os
import shutil
import sys
import tarfile
import tempfile
from pathlib import Path


def _entries(root: Path) -> list[tuple[str, Path]]:
    """Return the root plus every entry of ``root``, sorted by archive name."""
    entries: list[tuple[str, Path]] = [(".", root)]
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames.sort()
        for name in sorted(dirnames) + sorted(filenames):
            path = Path(dirpath) / name
            entries.append((path.relative_to(root).as_posix(), path))
    entries.sort(key=lambda item: item[0])
    return entries


def _member(root: Path, name: str, path: Path, epoch: int) -> tarfile.TarInfo:
    stat = path.stat()
    info = tarfile.TarInfo(name)
    info.mtime = epoch
    info.mode = stat.st_mode
    info.uid = 0
    info.gid = 0
    info.uname = ""
    info.gname = ""
    if path.is_dir():
        info.type = tarfile.DIRTYPE
        info.size = 0
    elif path.is_file():
        info.type = tarfile.REGTYPE
        info.size = stat.st_size
    else:
        raise OSError(f"unsupported member type: {name}")
    return info


def main(argv: list[str]) -> int:
    if len(argv) != 3:
        print("usage: write_deterministic_tar.py <directory> <epoch>", file=sys.stderr)
        return 2
    root = Path(argv[1])
    try:
        epoch = int(argv[2])
    except ValueError:
        print(f"epoch is not an integer: {argv[2]}", file=sys.stderr)
        return 2
    if not root.is_dir():
        print(f"not a directory: {root}", file=sys.stderr)
        return 1
    try:
        with tempfile.TemporaryFile() as staged:
            with tarfile.open(
                fileobj=staged, mode="w", format=tarfile.GNU_FORMAT
            ) as tar:
                for name, path in _entries(root):
                    info = _member(root, name, path, epoch)
                    if info.isfile():
                        with path.open("rb") as handle:
                            tar.addfile(info, handle)
                    else:
                        tar.addfile(info)
            staged.seek(0)
            shutil.copyfileobj(staged, sys.stdout.buffer)
        sys.stdout.buffer.flush()
    except OSError as error:
        print(f"{error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
