#!/usr/bin/env python3
"""Turn the serial log of the Windows smoke VM into a test receipt.

MEDULLA-CONTRACT-R070.8.

    smoke_receipt.py <serial.log> <receipt.json> <wheel> <golden-sha256> <vm-exit>
    [check,check,...]

The receipt says ``passed`` only when the guest reported ``SMOKE_RESULT:PASS``,
every expected check reported ``PASS`` and the VM exited normally. A missing check
is a failure: a guest that crashed half way never reads as a pass. Exits 0 on pass,
1 otherwise.
"""

from __future__ import annotations

import hashlib
import json
import sys
from datetime import datetime, timezone
from pathlib import Path

EXPECTED_CHECKS = (
    "wheel-present",
    "install",
    "no-console-script",
    "numeric-kernel",
    "engine-kernel",
    "server-version",
    "medulla-version",
    "wheel-has-server",
    "wheel-has-database-library",
)


def parse_serial(text: str) -> tuple[dict[str, str], str | None]:
    checks: dict[str, str] = {}
    final: str | None = None
    for raw in text.splitlines():
        line = raw.strip()
        if line.startswith("SMOKE_RESULT:"):
            final = line.split(":", 1)[1]
        elif line.startswith("SMOKE:"):
            parts = line.split(":", 3)
            if len(parts) == 4:
                checks[parts[1]] = parts[2]
    return checks, final


def build_receipt(
    serial: str,
    wheel: Path,
    golden: str,
    status: int,
    time: str | None = None,
    expected: tuple[str, ...] = EXPECTED_CHECKS,
) -> dict[str, object]:
    checks, final = parse_serial(serial)
    missing = [name for name in expected if name not in checks]
    failed = [name for name, state in checks.items() if state != "PASS"]
    if final is None:  # the ssh flow has no closing line: the checks decide
        final = "PASS" if checks and not failed else "FAIL"
    passed = final == "PASS" and not missing and not failed and status == 0
    digest = hashlib.sha256()
    with wheel.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return {
        "kind": "test",
        "target": "x86_64-pc-windows-msvc",
        "wheel_sha256": digest.hexdigest(),
        "golden_image_sha256": golden,
        "result": "passed" if passed else "failed",
        "checks": checks,
        "missing_checks": missing,
        "failed_checks": failed,
        "vm_exit": status,
        "time": time or datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    }


def main(argv: list[str]) -> int:
    if len(argv) not in (5, 6):
        print(__doc__, file=sys.stderr)
        return 2
    serial_path, receipt_path, wheel, golden, status = argv[:5]
    expected = tuple(argv[5].split(",")) if len(argv) == 6 else EXPECTED_CHECKS
    serial = Path(serial_path).read_text(encoding="utf-8", errors="replace")
    record = build_receipt(serial, Path(wheel), golden, int(status), expected=expected)
    Path(receipt_path).write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    print(
        json.dumps(
            {
                "result": record["result"],
                "missing": record["missing_checks"],
                "failed": record["failed_checks"],
            }
        )
    )
    return 0 if record["result"] == "passed" else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
