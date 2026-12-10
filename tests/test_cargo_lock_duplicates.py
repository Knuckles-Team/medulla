"""MEDULLA-CONTRACT-R065: one dependency family, one TLS backend per surface,
reasoned duplicates.

`Cargo.lock` holds one version of each columnar-array crate, selects `aws-lc-rs` as
the TLS and crypto backend of every surface (MEDULLA-DURABLE-KERNEL-R860.7, R860.8
and R881) and keeps `ring` only where a dependency offers no other backend, keeps the
vendored security patches as path packages, and holds every other multi-version
package only when `scripts/cargo_lock_duplicates.toml` names it with the pinning
dependents and a reason. The allow-list only shrinks: a stale entry fails, and an entry
the merge base did not hold fails.
"""

from __future__ import annotations

import re
import shutil
import subprocess
from collections import defaultdict
from pathlib import Path

import pytest
import tomllib

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
LOCK = ROOT / "Cargo.lock"
ALLOW = ROOT / "scripts" / "cargo_lock_duplicates.toml"

ARRAY_CRATES = (
    "arrow",
    "arrow-arith",
    "arrow-array",
    "arrow-buffer",
    "arrow-cast",
    "arrow-data",
    "arrow-ord",
    "arrow-row",
    "arrow-schema",
    "arrow-select",
    "arrow-string",
    "arrow-ipc",
    "parquet",
)
DUCKDB_VERSION = "1.10506.1"
PATCHED = (
    "apache-avro",
    "arrow-ipc",
    "iceberg",
    "parquet",
    "polars-parquet",
    "tantivy-sstable",
    "opendal-core",
    "opendal-service-s3",
    "iceberg-storage-opendal",
    "pgwire",
)
# The Kafka client's C library has no other TLS library. The second route is the
# build-time download of `ort` (pulled by `piper-rs`, whose own manifest keeps the
# default `tls-native`), which only the default-off `medulla-tts-piper` crate reaches.
OPENSSL_DEPENDENTS = {"rdkafka-sys", "native-tls", "openssl"}
NATIVE_TLS_DEPENDENTS = {"ureq"}
# The surfaces whose backend is aws-lc-rs: the rustls stack of every listener and
# outbound client, the PostgreSQL wire listener's SCRAM/TLS machinery, the object-store
# request signing, and the generated test identities.
AWS_LC_SURFACES = {
    "rustls",
    "rustls-webpki",
    "tokio-rustls",
    "pgwire",
    "rcgen",
    "object_store",
}
# The only packages that still reach ring, each with no aws-lc-rs option or an owner
# that has not moved yet: parquet's `encryption` feature (iceberg's file reader) links
# ring alone, and rustls/rustls-webpki keep their `ring` provider for the clients that
# still select it (ureq's default `rustls` feature).
RING_DEPENDENTS = {"parquet", "rustls", "rustls-webpki"}


def _cargo_usable() -> bool:
    """Cargo runs here (a host without cargo, or a refusing shim, skips the closure)."""
    if shutil.which("cargo") is None:
        return False
    probe = subprocess.run(["cargo", "--version"], capture_output=True, text=True)
    return probe.returncode == 0


def _packages(text: str) -> list[dict]:
    return tomllib.loads(text)["package"]


def _versions(packages: list[dict]) -> dict[str, set[str]]:
    found: dict[str, set[str]] = defaultdict(set)
    for package in packages:
        found[package["name"]].add(package["version"])
    return found


def _lock_packages() -> list[dict]:
    return _packages(LOCK.read_text(encoding="utf-8"))


def _duplicates(packages: list[dict]) -> dict[str, set[str]]:
    return {n: v for n, v in _versions(packages).items() if len(v) > 1}


def _dependents(packages: list[dict], name: str) -> set[str]:
    out: set[str] = set()
    for package in packages:
        for dep in package.get("dependencies", []):
            if dep.split(" ")[0] == name:
                out.add(package["name"])
    return out


def _allow_list() -> dict[str, dict]:
    return tomllib.loads(ALLOW.read_text(encoding="utf-8"))


def check_duplicates(
    packages: list[dict], allow: dict[str, dict], base_names: set[str] | None
) -> list[str]:
    """Return the failures of the three duplicate rules (R065.4)."""
    problems: list[str] = []
    dups = _duplicates(packages)
    for name in sorted(set(dups) - set(allow)):
        problems.append(
            f"duplicate package outside the allow-list: {name} {sorted(dups[name])}"
        )
    for name in sorted(set(allow) - set(dups)):
        problems.append(f"stale allow-list entry (no longer a duplicate): {name}")
    if base_names is not None:
        for name in sorted(set(allow) - base_names):
            problems.append(f"allow-list entry added since the merge base: {name}")
    return problems


def _base_allow_names() -> set[str] | None:
    """Entry names at the merge base, or None when the base has no list yet."""
    try:
        base = subprocess.run(
            ["bash", str(ROOT / "scripts" / "gate_base_ref.sh")],
            cwd=ROOT,
            check=True,
            capture_output=True,
            text=True,
        ).stdout.strip()
        shown = subprocess.run(
            ["git", "show", f"{base}:scripts/cargo_lock_duplicates.toml"],
            cwd=ROOT,
            check=True,
            capture_output=True,
            text=True,
        ).stdout
    except (subprocess.CalledProcessError, FileNotFoundError):
        return None
    return set(tomllib.loads(shown))


# spec: MEDULLA-CONTRACT-R065.1
def test_one_columnar_array_family() -> None:
    packages = _lock_packages()
    versions = _versions(packages)
    for name in ARRAY_CRATES:
        assert len(versions.get(name, set())) == 1, (
            f"{name} must have exactly one version: {versions.get(name)}"
        )
    (arrow,) = versions["arrow"]
    for name in ("parquet", "arrow-ipc"):
        assert versions[name] == {arrow}, (
            f"{name} {versions[name]} must equal arrow {arrow}"
        )
    assert versions["duckdb"] == {DUCKDB_VERSION}, versions["duckdb"]


# spec: MEDULLA-CONTRACT-R065.2
def test_one_tls_and_crypto_backend() -> None:
    packages = _lock_packages()
    versions = _versions(packages)
    # MEDULLA-DURABLE-KERNEL-R860.7, R860.8, R881: aws-lc-rs is the backend of
    # every TLS and crypto surface, and ring is reached only from the reasoned set.
    assert "aws-lc-rs" in versions, "aws-lc-rs is the TLS and crypto backend"
    backend = _dependents(packages, "aws-lc-rs")
    assert AWS_LC_SURFACES <= backend, (
        f"surfaces off aws-lc-rs: {sorted(AWS_LC_SURFACES - backend)}"
    )
    ring = _dependents(packages, "ring")
    assert ring <= RING_DEPENDENTS, (
        f"ring dependents outside the reasoned set: {sorted(ring - RING_DEPENDENTS)}"
    )
    sys_side = _dependents(packages, "aws-lc-sys")
    assert sys_side <= {"aws-lc-rs"}, f"aws-lc-sys dependents: {sorted(sys_side)}"
    if "openssl-sys" in versions:
        dependents = _dependents(packages, "openssl-sys")
        assert dependents <= OPENSSL_DEPENDENTS, (
            f"openssl-sys dependents: {sorted(dependents)}"
        )
        native = _dependents(packages, "native-tls")
        assert native <= NATIVE_TLS_DEPENDENTS, sorted(native)
    if not _cargo_usable():
        return
    for features in ("full", "default"):
        args = ["cargo", "tree", "--locked", "-e", "normal", "-i", "openssl-sys"]
        if features == "full":
            args += ["--features", "full"]
        proc = subprocess.run(args, cwd=ROOT, capture_output=True, text=True)
        assert proc.returncode != 0 and "did not match" in proc.stderr, (
            f"openssl-sys is in the {features} closure:\n{proc.stdout[:800]}"
        )
    # The backend reaches the full closure through the listeners and clients.
    proc = subprocess.run(
        [
            "cargo",
            "tree",
            "--locked",
            "-e",
            "normal",
            "-i",
            "aws-lc-sys",
            "--features",
            "full",
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    assert proc.returncode == 0, (
        "aws-lc-sys must reach the full closure as the TLS and crypto backend:"
        f"\n{proc.stderr[:800]}"
    )


# spec: MEDULLA-CONTRACT-R065.5
def test_vendored_security_patches_stay_patched() -> None:
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    patched = set(manifest["patch"]["crates-io"])
    assert set(PATCHED) <= patched, sorted(set(PATCHED) - patched)
    packages = _lock_packages()
    for name in PATCHED:
        entries = [p for p in packages if p["name"] == name]
        assert entries, f"{name} is not in the lock"
        path_entries = [p for p in entries if "source" not in p]
        assert path_entries, f"{name} no longer resolves to the path source"
    versions = _versions(packages)
    (arrow,) = versions["arrow"]
    for name in ("arrow-ipc", "parquet"):
        assert versions[name] == {arrow}, (
            f"{name} {versions[name]} must stay equal to arrow {arrow}"
        )


# spec: MEDULLA-CONTRACT-R065.8
def test_one_untrusted_version() -> None:
    """The lock holds one `untrusted`: pgwire no longer enables aws-lc-rs defaults."""
    packages = _lock_packages()
    versions = _versions(packages)
    assert len(versions.get("untrusted", set())) == 1, (
        f"untrusted must have exactly one version: {versions.get('untrusted')}"
    )
    pgwire = [p for p in packages if p["name"] == "pgwire"]
    assert pgwire, "pgwire is not in the lock"
    assert all("source" not in p for p in pgwire), (
        "pgwire must resolve to the vendored path source"
    )


# spec: MEDULLA-CONTRACT-R065.3
def test_every_allow_list_entry_has_pinned_by_and_reason() -> None:
    packages = _lock_packages()
    names = set(_versions(packages))
    allow = _allow_list()
    assert allow, "the allow-list must not be empty while the lock holds duplicates"
    for name, entry in allow.items():
        assert set(entry) == {"versions", "pinned_by", "reason"}, (
            f"{name}: {sorted(entry)}"
        )
        assert entry["versions"] and all(
            isinstance(v, str) for v in entry["versions"]
        ), name
        assert entry["pinned_by"], f"{name}: pinned_by is empty"
        assert entry["reason"].strip(), f"{name}: reason is empty"
        missing = [p for p in entry["pinned_by"] if p not in names]
        assert not missing, f"{name}: pinned_by names absent from the lock: {missing}"
    # The recorded versions equal the lock's, so a version bump refreshes its entry.
    versions = _versions(packages)
    for name, entry in allow.items():
        assert set(entry["versions"]) == versions.get(name, set()), (
            f"{name}: versions differ from the lock"
        )


# spec: MEDULLA-CONTRACT-R065.4
def test_a_duplicate_outside_the_allow_list_fails() -> None:
    def pkg(name: str, version: str) -> dict:
        return {"name": name, "version": version}

    synthetic = [pkg("alpha", "1.0.0"), pkg("alpha", "2.0.0"), pkg("beta", "1.0.0")]
    entry = {"versions": ["1.0.0", "2.0.0"], "pinned_by": ["x"], "reason": "r"}
    failing = check_duplicates(synthetic, {}, None)
    assert any("alpha" in line for line in failing), failing
    assert check_duplicates(synthetic, {"alpha": entry}, None) == []
    stale = check_duplicates(synthetic, {"alpha": entry, "beta": entry}, None)
    assert any("stale" in line and "beta" in line for line in stale), stale
    added = check_duplicates(synthetic, {"alpha": entry}, set())
    assert any(
        "added since the merge base" in line and "alpha" in line for line in added
    ), added
    assert check_duplicates(synthetic, {"alpha": entry}, {"alpha"}) == []
    # The real lock and list pass.
    real = check_duplicates(_lock_packages(), _allow_list(), _base_allow_names())
    assert real == [], "\n".join(real)


# spec: MEDULLA-CONTRACT-R065
def test_lock_has_one_array_family_one_backend_and_only_reasoned_duplicates() -> None:
    test_one_columnar_array_family()
    test_one_tls_and_crypto_backend()
    test_every_allow_list_entry_has_pinned_by_and_reason()
    problems = check_duplicates(_lock_packages(), _allow_list(), _base_allow_names())
    assert problems == [], "\n".join(problems)


def test_allow_list_names_are_plain_package_names() -> None:
    for name in _allow_list():
        assert re.fullmatch(r"[A-Za-z0-9_.+-]+", name), name
