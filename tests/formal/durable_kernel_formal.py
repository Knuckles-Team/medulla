# spec: MEDULLA-FORMAL-VERIFICATION-R001.3
"""Shared binding helpers for the durable-kernel formal bound tests
(MEDULLA-DURABLE-KERNEL-R881.1–R881.7, MEDULLA-FORMAL-VERIFICATION-R001.3,
MEDULLA-FORMAL-VERIFICATION-R001.4).

The three bindings every bound test in this family carries:

* **R001.3 content-hash binding.** The proof registry
  (``formal/proofs/registry.json``) records one row per model check: the
  model path, the content hash of the model file, the toolchain digest (the
  content hash of ``formal/lean-toolchain``) and the verdict. A record whose
  hash differs from the current content is stale and reports
  ``FORMAL_PROOF_STALE``; it is never reported verified. Staleness is one
  pure function of the recorded hash and the current hash.
* **The theorem check.** The row's theorem checks against the current model
  content: the models build under the pinned toolchain (``lake build``,
  ``autoImplicit false`` — the package configuration), and a driver that
  applies the row's theorem to every replayable trace compiles under the
  pin. A driver that does not compile refuses with ``FORMAL_CHECK_FAILED``.
* **R001.4 trace validation.** The planted trace of the row is refused by
  the model's replay: the driver that claims the planted trace (or its
  violation) is admitted fails to compile, which is the refusal the row
  states (``FORMAL_CHECK_FAILED`` for the R881 rows,
  ``FORMAL_TRACE_REJECTED`` for the trace-validation row).

The Lean toolchain is located through, in order: ``$MEDULLA_LAKE``, ``lake``
on ``PATH``, ``$ELAN_HOME/bin/lake``, the elan home documented for this
deployment (``/var/tmp/r14-disk/lean/elan``). One model check stays at or
below ``formal.check_timeout_s`` (900 s wall clock); a timeout refuses with
``FORMAL_CHECK_FAILED``.
"""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import subprocess
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
FORMAL = ROOT / "formal"
REGISTRY_PATH = FORMAL / "proofs" / "registry.json"

TOOLCHAIN_PIN = "leanprover/lean4:v4.37.0-rc2"

#: The row's check budget (knob `formal.check_timeout_s`, default 900).
CHECK_TIMEOUT_S = 900

FORMAL_CHECK_FAILED = "FORMAL_CHECK_FAILED"
FORMAL_PROOF_STALE = "FORMAL_PROOF_STALE"
FORMAL_TRACE_REJECTED = "FORMAL_TRACE_REJECTED"

_TRACE_MODULE = "models.durable_kernel_trace"

# The elan home documented for this deployment (used only when no lake is
# on PATH and no ELAN_HOME is set).
_FALLBACK_ELAN = "/var/tmp/r14-disk/lean/elan"


def load_registry() -> dict[str, Any]:
    """The one proof registry (R001.3: no second registry exists)."""
    return json.loads(REGISTRY_PATH.read_text())


def registry_record(row: str) -> dict[str, Any]:
    for record in load_registry()["records"]:
        if record["row"] == row:
            return record
    raise AssertionError(f"{row}: no registry record (R001.3)")


def toolchain_digest() -> str:
    """The toolchain digest: the content hash of the pin file."""
    return hashlib.sha256((FORMAL / "lean-toolchain").read_bytes()).hexdigest()


def content_hash(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def stale(recorded_hash: str, current_hash: str) -> bool:
    """Staleness is one pure function of the recorded and current hashes."""
    return recorded_hash != current_hash


def row_verdict(record: dict[str, Any], current_hash: str) -> str:
    """The row's state: VERIFIED only when the recorded hash is the current
    hash and the verdict is VERIFIED; a stale record is never reported
    verified — it reports FORMAL_PROOF_STALE."""
    if stale(record["content_hash"], current_hash) or record["verdict"] != "VERIFIED":
        return FORMAL_PROOF_STALE
    return "VERIFIED"


def binding(record: dict[str, Any], theorem: str) -> dict[str, Any]:
    """The R001.3 binding check for one record.

    The record must name the pinned toolchain, carry the content hash of the
    current model content, and read VERIFIED. A mismatch reports
    ``FORMAL_PROOF_STALE`` and is never reported verified. The theorem check
    additionally binds the row's formal theorem name to the model content.
    """
    if record["toolchain"] != TOOLCHAIN_PIN:
        raise AssertionError(
            f"{record['row']}: toolchain {record['toolchain']!r} != "
            f"{TOOLCHAIN_PIN!r} ({FORMAL_PROOF_STALE})"
        )
    if record["toolchain_digest"] != toolchain_digest():
        raise AssertionError(
            f"{record['row']}: toolchain digest drift ({FORMAL_PROOF_STALE})"
        )
    model = ROOT / record["model"]
    if not model.is_file():
        raise AssertionError(
            f"{record['row']}: missing model {record['model']} ({FORMAL_PROOF_STALE})"
        )
    if stale(record["content_hash"], content_hash(model)):
        raise AssertionError(
            f"{record['row']}: recorded hash {record['content_hash'][:12]} != "
            f"current {content_hash(model)[:12]} ({FORMAL_PROOF_STALE})"
        )
    if record["verdict"] != "VERIFIED":
        raise AssertionError(
            f"{record['row']}: verdict {record['verdict']!r} is not VERIFIED"
        )
    if f"theorem {theorem}" not in model.read_text():
        raise AssertionError(
            f"{record['row']}: theorem {theorem} not in {record['model']}"
        )
    return record


def _elan_home() -> str:
    if os.environ.get("ELAN_HOME"):
        return os.environ["ELAN_HOME"]
    if Path(_FALLBACK_ELAN, "bin", "lake").is_file():
        return _FALLBACK_ELAN
    elan = shutil.which("elan")
    if elan:
        return str(Path(elan).resolve().parent)
    raise AssertionError("no elan home found (MEDULLA_LAKE/ELAN_HOME/PATH)")


def lake_bin() -> str:
    """The lake binary: MEDULLA_LAKE, PATH, or the elan home's shim."""
    override = os.environ.get("MEDULLA_LAKE")
    if override:
        return override
    found = shutil.which("lake")
    if found:
        return found
    return str(Path(_elan_home(), "bin", "lake"))


def _lake_env() -> dict[str, str]:
    env = dict(os.environ)
    home = _elan_home()
    env["ELAN_HOME"] = home
    env["PATH"] = f"{Path(home, 'bin')}{os.pathsep}{env.get('PATH', '')}"
    return env


def run(
    command: list[str], timeout: int = CHECK_TIMEOUT_S
) -> subprocess.CompletedProcess[str]:
    """Run one check command under the pinned toolchain. A timeout refuses
    with FORMAL_CHECK_FAILED (the bound budget of the row)."""
    try:
        return subprocess.run(
            command,
            cwd=FORMAL,
            env=_lake_env(),
            capture_output=True,
            text=True,
            timeout=timeout,
        )
    except subprocess.TimeoutExpired as exc:
        raise AssertionError(
            f"{FORMAL_CHECK_FAILED}: check exceeded {timeout}s (formal.check_timeout_s)"
        ) from exc


def build_models() -> None:
    """The model check: the models build under the pinned toolchain (the
    package configuration, autoImplicit false)."""
    result = run([lake_bin(), "build", _TRACE_MODULE])
    if result.returncode != 0:
        raise AssertionError(
            f"{FORMAL_CHECK_FAILED}: lake build failed:\n"
            f"{result.stdout}\n{result.stderr}"
        )


def compile_driver(
    name: str, source: str, tmp_path: Path
) -> subprocess.CompletedProcess[str]:
    """Compile one Lean driver under the pinned toolchain."""
    driver = tmp_path / f"{name}.lean"
    driver.write_text(source)
    return run([lake_bin(), "env", "lean", "-DautoImplicit=false", str(driver)])


def require_verified(
    record: dict[str, Any], theorem: str, driver: str, tmp_path: Path
) -> None:
    """The theorem check against the current model content: the binding
    holds, the models build, and the row's theorem driver compiles."""
    binding(record, theorem)
    build_models()
    result = compile_driver("driver", driver, tmp_path)
    if result.returncode != 0:
        raise AssertionError(
            f"{FORMAL_CHECK_FAILED}: theorem driver failed:\n"
            f"{result.stdout}\n{result.stderr}"
        )


def require_refused(
    record: dict[str, Any],
    theorem: str,
    planted: str,
    tmp_path: Path,
    code: str = FORMAL_CHECK_FAILED,
) -> None:
    """The planted refusal: the planted trace (or violation claim) is
    refused by the model, so the driver claiming it is admitted does not
    compile."""
    binding(record, theorem)
    build_models()
    result = compile_driver("planted", planted, tmp_path)
    if result.returncode == 0:
        raise AssertionError(
            f"{code}: the planted input was NOT refused — the driver compiled"
        )
