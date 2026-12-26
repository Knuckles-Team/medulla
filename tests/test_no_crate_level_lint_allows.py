"""No crate root carries a crate-level lint allow; each allow is scoped to one item."""

from __future__ import annotations

import re
from pathlib import Path

import pytest

# Reads sources only, so it never needs the shared engine.
pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
CRATE_LEVEL_ALLOW = re.compile(r"^\s*#!\[allow\(", re.MULTILINE)


def _crate_roots() -> list[Path]:
    roots = [ROOT / "src" / "lib.rs", ROOT / "src" / "main.rs"]
    for crate in sorted((ROOT / "crates").iterdir()):
        for name in ("lib.rs", "main.rs"):
            roots.append(crate / "src" / name)
    return [path for path in roots if path.is_file()]


# spec: MEDULLA-CONTRACT-R056.17
def test_no_crate_root_carries_a_crate_level_lint_allow() -> None:
    offenders = [
        str(path.relative_to(ROOT))
        for path in _crate_roots()
        if CRATE_LEVEL_ALLOW.search(path.read_text(encoding="utf-8"))
    ]
    assert not offenders, f"crate-level lint allows remain: {offenders}"


# The only functions allowed to hold unsafe code: genuine FFI boundaries that safe
# Rust cannot express. Each allow sits on one function in its owning crate, beside a
# SAFETY note. A new `#[allow(unsafe_code)]` anywhere, or one on a module or impl,
# fails the test below.
PROJECTION = "crates/medulla-handler-retrieve/src/reasoning_projection.rs"
PROFILE = "crates/medulla-observe/src/profile.rs"
CUDA = "crates/medulla-reasoner-datalog/src/reasoning_closure/cuda.rs"
CRASH = "crates/medulla-observe/src/crash_trace.rs"
MEMORY = "crates/medulla-observe/src/memory.rs"
DDS = "crates/medulla-wire-msg/src/dds.rs"
ACL = "crates/medulla-direct-state/src/direct_state/windows_acl.rs"
UNSAFE_BOUNDARIES = {
    (PROJECTION, "replace_snapshot"): (
        "Windows ReplaceFileW and MoveFileExW with write-through; std::fs::rename "
        "has no write-through flag, so it cannot give the durable snapshot swap"
    ),
    (PROFILE, "on_sigprof"): "the SIGPROF handler reads errno and captures the stack",
    (PROFILE, "new"): "installs the SIGPROF handler with sigaction",
    (PROFILE, "drop"): "restores the previous SIGPROF handler",
    (PROFILE, "run"): "signals each sampled thread with tgkill",
    (PROFILE, "resolve"): "resolves a sampled address to its symbol with dladdr",
    (CRASH, "base"): (
        "dladdr names the module of a stack address; std gives no offset inside the "
        "executable, which a stripped build needs to resolve a crash"
    ),
    (CRASH, "offsets"): "backtrace fills an owned array with the return addresses",
    (MEMORY, "release_free_pages"): (
        "malloc_trim gives free pages back to the system; it takes no pointer and std "
        "has no such call"
    ),
    (MEMORY, "in_use"): (
        "asks glibc for mallinfo2 with dlsym, because the release is built for a glibc "
        "without it; std has no count of the bytes the allocator handed out"
    ),
    (CUDA, "try_join"): "cudarc kernel launches are unsafe fn calls",
    (DDS, "clone_out"): "implements the cyclonedds DdsType::clone_out unsafe fn",
    (ACL, "drop"): "frees a block the system allocated with LocalAlloc",
    (ACL, "current_user_sid"): "reads the process token user with GetTokenInformation",
    (ACL, "sid_to_string"): "writes a SID as text with ConvertSidToStringSidW",
    (ACL, "sid_from_string"): "reads a well-known SID with ConvertStringSidToSidW",
    (ACL, "owner_descriptor"): "builds the owner-only descriptor from SDDL",
    (ACL, "create_private_directory"): (
        "CreateDirectoryW with SECURITY_ATTRIBUTES: std cannot create a directory "
        "with its descriptor already set, which keeps a private one never open"
    ),
    (ACL, "set_dacl"): "SetSecurityInfo on the open handle; std cannot set a DACL",
    (ACL, "dacl_trustees"): "GetSecurityInfo and the ACL walk; std cannot read a DACL",
    (ACL, "same_sid"): "EqualSid on two SIDs",
}
UNSAFE_ALLOW = re.compile(r"^\s*#\[allow\(unsafe_code\)\]\s*$")
ITEM_NAME = re.compile(r"\bfn\s+(\w+)")


def _item_after(lines: list[str]) -> str:
    for text in lines:
        if text.strip() and not text.lstrip().startswith(("#[", "//")):
            return text
    return ""


def _unsafe_allow_sites() -> list[tuple[str, str]]:
    sources = sorted(ROOT.glob("crates/**/*.rs")) + sorted((ROOT / "src").rglob("*.rs"))
    sites = []
    for path in sources:
        lines = path.read_text(encoding="utf-8").splitlines()
        for index, line in enumerate(lines):
            if not UNSAFE_ALLOW.match(line):
                continue
            item = _item_after(lines[index + 1 :])
            found = ITEM_NAME.search(item)
            name = found.group(1) if found else item.strip()
            sites.append((str(path.relative_to(ROOT)), name))
    return sites


# spec: MEDULLA-CONTRACT-R056.17.1
def test_unsafe_code_is_allowed_only_on_the_listed_ffi_boundaries() -> None:
    sites = _unsafe_allow_sites()
    unlisted = sorted(set(sites) - set(UNSAFE_BOUNDARIES))
    stale = sorted(set(UNSAFE_BOUNDARIES) - set(sites))
    assert not unlisted, f"unsafe_code allowed outside a listed boundary: {unlisted}"
    assert not stale, f"listed boundaries no longer hold an allow: {stale}"
    assert len(sites) == len(set(sites)), "a boundary carries more than one allow"
