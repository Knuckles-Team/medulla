#!/usr/bin/env python3
"""The release train's promotion proofs, pure over the archives.

MEDULLA-CONTRACT-R084.3. A stable release promotes the validated SHA, and the
version is baked into the compiled bits (``medulla-version`` expands
``env!("CARGO_PKG_VERSION")`` at compile time), so promotion rebuilds every
distribution from that SHA at the stable version instead of re-stamping
metadata alone. This script decides the two proofs the rebuild owes, over the
wheel archives only -- no git, no network, no bump tool:

    identical <validated.whl> <rebuilt.whl>
        The linux-x86_64 wheel rebuilt at the run's dev version must be
        byte-identical to the validated run's dev artifact: the whole-file
        sha256 agrees. On disagreement the report classifies every differing
        member CONTENT (decompressed bytes differ) versus CONTAINER-ONLY
        (bytes agree, stored metadata differs), so the fix is obvious from the
        log alone -- the shape that made the former bare-inline
        reproducibility gate undiagnosable.

    version-delta <dev.whl> <stable.whl>
        The stable wheel's delta against the validated run's dev artifact must
        be limited to the version-bearing members: the dist-info METADATA
        version line, RECORD, the SBOM member, the compiled extensions and the
        packaged server. Every other member must be byte-equal, the member
        sets must agree once each wheel's versioned dist-info directory is
        normalised to one sentinel, and the METADATA delta must be confined to
        its ``Version:`` line.

Both verdicts print one machine-readable line and exit non-zero on refusal.
Member names are wheel-relative; no build path is ever printed (the same
privacy discipline as ``compare_wheel_reproducibility.py``).

CLI:

    release_train_equivalence.py identical VALIDATED REBUILT
    release_train_equivalence.py version-delta DEV STABLE
"""

from __future__ import annotations

import argparse
import re
import sys
import zipfile
from hashlib import sha256
from pathlib import Path

#: The versioned dist-info directory normalises to this sentinel, so a dev
#: wheel (``medulla-3.4.0.dev17.dist-info``) and its stable sibling
#: (``medulla-3.4.0.dist-info``) compare member-for-member.
DIST_INFO = "DIST-INFO"

#: The compiled extensions and the packaged server carry the version in their
#: compiled bits: they differ between the dev and the stable build by design.
_COMPILED = re.compile(r"\.(?:so|pyd|dll|dylib)(?:\.[0-9.]+)?$")
_SERVER = re.compile(r"^medulla/_bin/medulla-server")
_SBOM_PREFIX = f"{DIST_INFO}/sboms/"
_VERSION_LINE = re.compile(r"^Version: [0-9]")


def _file_digest(path: Path) -> str:
    return sha256(path.read_bytes()).hexdigest()


def _member_digests(path: Path) -> dict[str, str]:
    """The wheel's member name -> sha256 of its decompressed bytes."""
    with zipfile.ZipFile(path) as archive:
        return {
            name: sha256(archive.read(name)).hexdigest()
            for name in sorted(archive.namelist())
        }


def _metadata_version(path: Path) -> str:
    """The wheel's own version, read from its single dist-info METADATA member."""
    with zipfile.ZipFile(path) as archive:
        names = archive.namelist()
        metadata = [name for name in names if name.endswith(".dist-info/METADATA")]
        if len(metadata) != 1:
            raise ValueError(
                f"{path.name}: expected exactly one dist-info METADATA member, "
                f"got {len(metadata)}"
            )
        text = archive.read(metadata[0]).decode("utf-8")
    versions = [
        line.split(":", 1)[1].strip()
        for line in text.splitlines()
        if line.startswith("Version:")
    ]
    if len(versions) != 1:
        raise ValueError(
            f"{path.name}: expected exactly one Version: line, got {len(versions)}"
        )
    return versions[0]


def _normalize_names(names: list[str], version: str) -> dict[str, str]:
    """Map each member name to its sentinel form (versioned dist-info dir -> DIST-INFO).

    The dist-info directory of a wheel is ``<stem><version>.dist-info`` and it
    sits at any depth of a member path (the SBOM lives one level below it);
    both wheels must agree on the stem, and every member keeps its tail under
    the sentinel so the two wheels compare member-for-member.
    """
    prefix: str | None = None
    suffix = f"{version}.dist-info"
    out: dict[str, str] = {}
    for name in names:
        normalized_parts = []
        for part in name.split("/"):
            if part.endswith(".dist-info"):
                if not part.endswith(suffix):
                    raise ValueError(
                        f"{name}: the dist-info directory {part} "
                        f"does not carry version {version}"
                    )
                stem = part[: -len(suffix)]
                if prefix is None:
                    prefix = stem
                elif stem != prefix:
                    raise ValueError(
                        f"{name}: a second dist-info directory {part} "
                        f"disagrees with {prefix}"
                    )
                normalized_parts.append(DIST_INFO)
            else:
                normalized_parts.append(part)
        out[name] = "/".join(normalized_parts)
    return out


def _metadata_delta_is_version_only(
    dev: Path, stable: Path, dev_name: str, stable_name: str
) -> bool:
    """Every METADATA line that differs must be the Version: line."""
    with zipfile.ZipFile(dev) as archive:
        dev_lines = archive.read(dev_name).decode("utf-8").splitlines()
    with zipfile.ZipFile(stable) as archive:
        stable_lines = archive.read(stable_name).decode("utf-8").splitlines()
    dev_set, stable_set = set(dev_lines), set(stable_lines)
    differing = {
        line
        for line in dev_set | stable_set
        if line not in dev_set or line not in stable_set
    }
    return all(_VERSION_LINE.match(line) for line in differing)


def cmd_identical(validated: Path, rebuilt: Path) -> int:
    """The whole-file byte-identity verdict of the rebuild proof."""
    validated_digest = _file_digest(validated)
    rebuilt_digest = _file_digest(rebuilt)
    if validated_digest == rebuilt_digest:
        print(f"release_train_equivalence=identical sha256={validated_digest}")
        print(
            f"{validated.name} == {rebuilt.name}, byte for byte ({validated_digest})."
        )
        return 0
    print(
        "::error::REFUSING the promotion: the rebuilt wheel is not "
        f"byte-identical to the validated run's artifact "
        f"({validated.name} {validated_digest} != "
        f"{rebuilt.name} {rebuilt_digest}).",
        file=sys.stderr,
    )
    content = container = 0
    with zipfile.ZipFile(validated) as va, zipfile.ZipFile(rebuilt) as rb:
        validated_names = sorted(va.namelist())
        rebuilt_names = sorted(rb.namelist())
        only_validated = [
            name for name in validated_names if name not in set(rebuilt_names)
        ]
        only_rebuilt = [
            name for name in rebuilt_names if name not in set(validated_names)
        ]
        if only_validated:
            print(
                f"members only in the validated wheel: {only_validated}",
                file=sys.stderr,
            )
        if only_rebuilt:
            print(f"members only in the rebuilt wheel: {only_rebuilt}", file=sys.stderr)
        for name in sorted(set(validated_names) & set(rebuilt_names)):
            ia, ib = va.getinfo(name), rb.getinfo(name)
            same_bytes = va.read(name) == rb.read(name)
            same_container = (
                ia.compress_type,
                ia.date_time,
                ia.extra,
                ia.comment,
                ia.create_system,
                ia.external_attr,
            ) == (
                ib.compress_type,
                ib.date_time,
                ib.extra,
                ib.comment,
                ib.create_system,
                ib.external_attr,
            )
            if same_bytes and same_container:
                continue
            if same_bytes:
                container += 1
                print(f"{name}: CONTAINER-ONLY", file=sys.stderr)
            else:
                content += 1
                print(f"{name}: CONTENT", file=sys.stderr)
    print(
        f"::error::member delta: {content} CONTENT, {container} CONTAINER-ONLY.",
        file=sys.stderr,
    )
    return 1


def cmd_version_delta(dev: Path, stable: Path) -> int:
    """The stable wheel's delta must be limited to the version-bearing members."""
    dev_version = _metadata_version(dev)
    stable_version = _metadata_version(stable)
    if ".dev" not in dev_version and "-dev" not in dev_version:
        raise ValueError(
            f"{dev.name}: the validated artifact carries no dev version ({dev_version})"
        )
    if ".dev" in stable_version or "-dev" in stable_version:
        raise ValueError(
            f"{stable.name}: the stable wheel carries a dev version ({stable_version})"
        )
    dev_digests = _member_digests(dev)
    stable_digests = _member_digests(stable)
    dev_by = {
        normalized: original
        for original, normalized in _normalize_names(
            sorted(dev_digests), dev_version
        ).items()
    }
    stable_by = {
        normalized: original
        for original, normalized in _normalize_names(
            sorted(stable_digests), stable_version
        ).items()
    }
    only_dev = sorted(set(dev_by) - set(stable_by))
    only_stable = sorted(set(stable_by) - set(dev_by))
    if only_dev or only_stable:
        print(
            "::error::REFUSING the promotion: the member sets disagree "
            f"(only in the dev wheel: {only_dev}; "
            f"only in the stable wheel: {only_stable}).",
            file=sys.stderr,
        )
        return 1
    violations: list[str] = []
    changed = 0
    for normalized in sorted(dev_by):
        dev_name = dev_by[normalized]
        stable_name = stable_by[normalized]
        if dev_digests[dev_name] == stable_digests[stable_name]:
            continue
        changed += 1
        if normalized == f"{DIST_INFO}/METADATA":
            if not _metadata_delta_is_version_only(dev, stable, dev_name, stable_name):
                violations.append(
                    f"{dev_name}: the METADATA delta is not confined "
                    "to the Version: line"
                )
        elif (
            normalized == f"{DIST_INFO}/RECORD"
            or normalized.startswith(_SBOM_PREFIX)
            or _COMPILED.search(dev_name)
            or _SERVER.search(dev_name)
        ):
            continue  # version-bearing by design
        else:
            violations.append(f"{dev_name}: differs but is not version-bearing")
    if violations:
        print(
            "::error::REFUSING the promotion: the stable wheel's delta "
            f"is not limited to the version-bearing members: {violations}",
            file=sys.stderr,
        )
        return 1
    print(
        "release_train_equivalence=version-delta-ok "
        f"dev={dev_version} stable={stable_version} "
        f"members={len(dev_by)} changed={changed}"
    )
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    subcommands = parser.add_subparsers(dest="command", required=True)
    identical = subcommands.add_parser(
        "identical", help="the rebuild proof: byte-identity of two wheels"
    )
    identical.add_argument("validated", type=Path)
    identical.add_argument("rebuilt", type=Path)
    delta = subcommands.add_parser(
        "version-delta",
        help="the stable wheel's delta is limited to the version-bearing members",
    )
    delta.add_argument("dev", type=Path)
    delta.add_argument("stable", type=Path)
    args = parser.parse_args(argv)
    try:
        if args.command == "identical":
            return cmd_identical(args.validated, args.rebuilt)
        return cmd_version_delta(args.dev, args.stable)
    except (ValueError, zipfile.BadZipFile, OSError) as error:
        print(f"::error::{error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
