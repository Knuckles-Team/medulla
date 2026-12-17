"""No code opens a directory itself to sync or lock it (R070.10).

On Windows `File::open(directory)` fails with ERROR_ACCESS_DENIED; 3.3.3's packaged
server could not start because of it. Every directory flush and the startup directory
lock go through `medulla_direct_state::durable_directory`; this gate refuses a
second way.
"""

from __future__ import annotations

import re
from pathlib import Path

import pytest

pytestmark = [pytest.mark.no_engine, pytest.mark.spec("MEDULLA-CONTRACT-R070.10")]

ROOT = Path(__file__).resolve().parents[1]
HELPER = Path("crates/medulla-direct-state/src/durable_directory.rs")
OPEN = re.compile(r"File::open\(\s*&?\s*([A-Za-z_][A-Za-z0-9_.()]*)\s*\)")
DIRECTORY_NAME = re.compile(
    r"(^|[._])(dir|dirs|directory|parent|root|folder|persist_dir|data_dir)([._()]|$)",
    re.IGNORECASE,
)
FLUSH_OR_LOCK = re.compile(r"\.(sync_all|sync_data|try_lock|lock)\s*\(")
WINDOW = 320


def production_text(text: str) -> str:
    """The file without its `#[cfg(test)]` module (tests may open directories)."""
    marker = re.search(r"#\[cfg\(test\)\]\s*(pub\(crate\)\s+)?mod\s+\w+", text)
    return text[: marker.start()] if marker else text


def findings(text: str) -> list[str]:
    code = production_text(text)
    out: list[str] = []
    for match in OPEN.finditer(code):
        if not DIRECTORY_NAME.search(match.group(1)):
            continue
        if FLUSH_OR_LOCK.search(code[match.end() : match.end() + WINDOW]):
            line = code.count("\n", 0, match.start()) + 1
            out.append(
                f"line {line}: File::open({match.group(1)}) then a flush or lock"
            )
    return out


def rust_sources() -> list[Path]:
    roots = [ROOT / "crates", ROOT / "src"]
    files: list[Path] = []
    for base in roots:
        files += [
            path
            for path in base.rglob("*.rs")
            if "tests" not in path.relative_to(ROOT).parts
            and not path.name.endswith(("_tests.rs", "tests.rs"))
        ]
    return files


def test_no_production_code_opens_a_directory_to_sync_or_lock_it() -> None:
    """Universe: every non-test Rust source under crates/ and src/ but the helper."""
    universe = [p for p in rust_sources() if p.relative_to(ROOT) != HELPER]
    assert len(universe) > 500, (
        "the scan universe collapsed: the gate would pass vacuously"
    )
    offenders = {
        str(path.relative_to(ROOT)): found
        for path in universe
        if (found := findings(path.read_text(encoding="utf-8", errors="replace")))
    }
    assert not offenders, (
        "open a directory to sync or lock it only through "
        "medulla_direct_state::durable_directory: " + repr(offenders)
    )


def test_the_helper_is_the_one_place_that_opens_a_directory() -> None:
    text = (ROOT / HELPER).read_text(encoding="utf-8")
    assert "pub fn sync_directory" in text and "pub fn lock_directory_exclusive" in text
    assert "FILE_FLAG_BACKUP_SEMANTICS" in text, (
        "the Windows branch lost backup semantics"
    )


@pytest.mark.parametrize(
    "snippet",
    [
        "std::fs::File::open(parent).and_then(|d| d.sync_all())?;",
        "let h = std::fs::File::open(&persist_dir)?;\nh.try_lock()?;",
        "fs::File::open(root)?.sync_all()?;",
    ],
)
def test_the_gate_flags_the_forbidden_shapes(snippet: str) -> None:
    assert findings(snippet), snippet


def test_the_gate_passes_the_helper_call_and_a_file_open() -> None:
    assert not findings(
        "medulla_direct_state::durable_directory::sync_directory(parent)?;"
    )
    assert not findings("let f = File::open(manifest_path)?; f.sync_all()?;")
    assert not findings(
        "#[cfg(test)]\nmod tests {\n fn t(){ File::open(dir).unwrap().sync_all(); }\n}"
    )
