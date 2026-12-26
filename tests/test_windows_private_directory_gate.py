"""Windows has real private-directory primitives, not a silent pass (R070.11).

`filesystem.rs` answered `Ok(())` from `validate_same_file_identity` off Unix and
refused every private directory as unsupported. Each primitive now has a Windows
branch and no non-Unix arm may succeed without checking anything.
"""

from __future__ import annotations

import re
from pathlib import Path

import pytest

pytestmark = [pytest.mark.no_engine, pytest.mark.spec("MEDULLA-CONTRACT-R070.11")]

ROOT = Path(__file__).resolve().parents[1]
DIRECT_STATE = ROOT / "crates/medulla-direct-state/src/direct_state"
FILESYSTEM = (DIRECT_STATE / "filesystem.rs").read_text(encoding="utf-8")
WINDOWS = (DIRECT_STATE / "windows_fs.rs").read_text(encoding="utf-8")
SILENT_ARM = re.compile(
    r"#\[cfg\(not\((unix|any\(unix, windows\))\)\)\]\s*"
    r"\{\s*(let _ = [^;]*;\s*)?Ok\(\(\)\)\s*\}"
)


@pytest.mark.parametrize(
    "needle",
    [
        "windows_fs::open_directory_nofollow",
        "windows_fs::same_file",
        "windows_fs::validate_private_directory",
        "windows_fs::create_private_directory",
        "windows_fs::open_regular_optional",
        "windows_fs::create_new_file",
        "windows_fs::EXCHANGE_UNAVAILABLE",
    ],
)
def test_each_private_directory_primitive_has_a_windows_branch(needle: str) -> None:
    assert needle in FILESYSTEM, needle


def test_no_non_unix_arm_succeeds_without_checking() -> None:
    assert not SILENT_ARM.search(FILESYSTEM), "a non-Unix arm answers Ok(()) unchecked"


def test_the_windows_module_refuses_reparse_points_and_reads_real_identity() -> None:
    for needle in (
        "FILE_FLAG_OPEN_REPARSE_POINT",
        "FILE_ATTRIBUTE_REPARSE_POINT",
        "volume_serial_number",
        "file_index",
        "DIRECT_STATE_EXCHANGE_UNAVAILABLE",
        "DIRECT_STATE_DESCRIPTOR_PATH_UNAVAILABLE",
    ):
        assert needle in WINDOWS, needle


ACL = (DIRECT_STATE / "windows_acl.rs").read_text(encoding="utf-8")
OBS = (ROOT / "crates/medulla-server-obs/src/obs/snapshot.rs").read_text(
    encoding="utf-8"
)
BACKUP = (ROOT / "crates/medulla-handler-admin-content/src/admin/backup.rs").read_text(
    encoding="utf-8"
)


def test_the_security_path_uses_the_native_api_and_no_subprocess() -> None:
    for needle in (
        "CreateDirectoryW",
        "SECURITY_ATTRIBUTES",
        "GetSecurityInfo",
        "SetSecurityInfo",
    ):
        assert needle in ACL, needle
    for module in (ACL, WINDOWS):
        production = module.split("#[cfg(test)]")[0]
        assert "Command::new" not in production, "a subprocess on a security path"


def test_snapshot_and_backup_no_longer_weaken_off_unix() -> None:
    assert "create_dir_all" not in OBS.split("windows_tests")[0]
    assert "durable_directory::require_not_writable_by_others" in OBS
    assert "durable_directory::is_same_object" in OBS
    assert not re.search(r"cfg\(not\(unix\)\)\]\s*fn require_trusted", OBS)
    assert "create_dir(" not in BACKUP.split("windows_tests")[0]
    assert "durable_directory::create_private_directory" in BACKUP


def test_the_gate_catches_a_silent_arm() -> None:
    sample = "#[cfg(not(unix))]\n    {\n        let _ = (a, b);\n        Ok(())\n    }"
    assert SILENT_ARM.search(sample)
