#!/usr/bin/env python3
"""MEDULLA-CONTRACT-R070.4: a release fails when its artifact set is incomplete.

``release.yml``'s ``verify-release-set`` job stages the run's wheel artifacts
and source archive into one directory and runs this gate on it — on tags and on
manual dispatches alike, whatever the wheel legs concluded. It states the
universe it checked (every file present), refuses an empty universe, and names
each absent required platform wheel (linux-x86_64, linux-aarch64,
macos-aarch64, windows-x86_64) or the source archive. Releases 3.3.4 and 3.3.5
shipped without the Windows wheel and without the sdist because every check
downstream of a failed leg was skipped; this gate is the one check that cannot
be skipped by a leg.

The wheel platform patterns are the tested ones of
``release_publication_recovery.check_wheel_set`` (the Python twin of
``cargo xtask verify-release-wheels``), reused rather than copied. The macOS
wheel is REQUIRED here: a release that proceeds must hold all four platform
wheels plus the source archive (MEDULLA-CONTRACT-R070 rollup). A file that
``.github/release-follows.json`` names counts as announced for this one version
(MEDULLA-CONTRACT-R070.15); every other absent file is still refused.
"""

from __future__ import annotations

import sys
from pathlib import Path


def artifact_names(directory: Path) -> list[str]:
    """Every regular file name in ``directory``, sorted; empty when absent."""
    if not directory.is_dir():
        return []
    return sorted(path.name for path in directory.iterdir() if path.is_file())


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    directory = Path(args[0] if args else "dist")
    names = artifact_names(directory)
    print(f"checked {len(names)} artifact(s) in {directory}:")
    for name in names:
        print(f"  {name}")
    if not names:
        print(
            f"RELEASE_ARTIFACT_SET_EMPTY: {directory} holds no artifacts; the "
            "wheel matrix produced nothing, and a gate never passes an empty "
            "universe",
            file=sys.stderr,
        )
        return 1
    # Python puts this script's own directory on sys.path[0], so the sibling
    # module imports by its bare name exactly like a hook's `python3
    # scripts/foo.py` invocation.
    from release_candidate_set import follows
    from release_publication_recovery import check_wheel_set

    later = [item["name"] for item in follows()]
    for name in later:
        print(f"  follows later: {name}")
    try:
        check_wheel_set(names + later, require_macos=True)
    except ValueError as exc:
        print(exc, file=sys.stderr)
        return 1
    sdists = [
        name
        for name in names + later
        if name.startswith("medulla-") and name.endswith(".tar.gz")
    ]
    if not sdists:
        print(
            "RELEASE_ARTIFACT_SET_INCOMPLETE: no source archive "
            "(medulla-*.tar.gz); every release ships an sdist fallback",
            file=sys.stderr,
        )
        return 1
    wheels = sum(1 for name in names if name.endswith(".whl"))
    print(
        f"release artifact set complete: {wheels} platform wheel(s) "
        f"+ source archive {sdists[0]}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
