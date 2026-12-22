"""The normal release preserves its full platform DAG and exact artifact identity."""

import importlib.util
import tempfile
import unittest
from pathlib import Path
from typing import Any
from unittest.mock import patch

import pytest
import yaml

# Reads workflow and script sources only, so it never needs the shared engine.
pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
METADATA_SPEC = importlib.util.spec_from_file_location(
    "release_build_metadata", ROOT / "scripts/release_build_metadata.py"
)
assert METADATA_SPEC is not None and METADATA_SPEC.loader is not None
METADATA = importlib.util.module_from_spec(METADATA_SPEC)
METADATA_SPEC.loader.exec_module(METADATA)


class ReleasePublication(unittest.TestCase):
    workflow: dict[str, Any]

    @classmethod
    def setUpClass(cls):
        cls.workflow = yaml.safe_load(
            (ROOT / ".github/workflows/release.yml").read_text()
        )

    def test_platforms_and_required_gates_preserved(self):
        jobs = self.workflow["jobs"]
        legs = jobs["build"]["strategy"]["matrix"]["include"]
        self.assertEqual(
            {leg["name"] for leg in legs},
            {"windows-x86_64"},
        )
        self.assertTrue(all(leg["runner"] != "self-hosted" for leg in legs))
        # The tag pipeline builds only: ci.yml already ran every gate, and
        # `guard` proves it concluded success for the tagged commit.
        self.assertEqual(jobs["build"]["needs"], ["guard", "server-binary"])
        self.assertEqual(jobs["build-x86"]["needs"], "guard")
        self.assertEqual(jobs["build-sdist"]["needs"], "guard")
        self.assertFalse(
            [name for name in jobs if name.startswith("gates") or name == "security"]
        )
        self.assertEqual(
            jobs["build-x86"]["uses"],
            "Knuckles-Team/medulla/.github/workflows/medulla-release-x86.yml@378a606f589058a8a6f62573e08eda4c65777f14",
        )
        self.assertNotIn("docker-image", jobs)
        self.assertNotIn("publish-image", jobs)
        self.assertNotIn("publish-pypi", jobs)
        self.assertNotIn("publish-x86", jobs)
        self.assertNotIn("publish-sdist", jobs)
        self.assertNotIn("verify-pypi", jobs)
        self.assertEqual(
            jobs["candidate-set"]["needs"],
            [
                "build",
                "build-linux",
                "build-x86",
                "build-sdist",
                "verify-release-set",
                "release-fixed-point",
                "server-manifest",
            ],
        )

    def test_source_archive_is_validated_before_upload(self):
        jobs = self.workflow["jobs"]
        source = jobs["build-sdist"]
        self.assertEqual(source["permissions"], {"contents": "read"})
        self.assertNotIn("continue-on-error", source)
        source_steps = source["steps"]
        build = next(
            index
            for index, step in enumerate(source_steps)
            if "maturin sdist" in step.get("run", "")
        )
        command = source_steps[build]["run"]
        self.assertIn("xtask sdist-completeness", command)
        self.assertLess(
            command.index("maturin sdist"),
            command.index("xtask sdist-completeness"),
        )
        upload = next(
            index
            for index, step in enumerate(source_steps)
            if step.get("uses", "").startswith("actions/upload-artifact@")
        )
        self.assertLess(build, upload)
        self.assertEqual(source_steps[upload]["with"]["if-no-files-found"], "error")
        self.assertFalse(any(step.get("continue-on-error") for step in source_steps))

    def test_source_archive_is_validated_before_publication(self):
        steps = self.workflow["jobs"]["build-sdist"]["steps"]
        validate = next(
            index
            for index, step in enumerate(steps)
            if "xtask sdist-completeness" in step.get("run", "")
        )
        # The archive is validated in build-sdist and frozen into the candidate
        # set with the wheels; no job of this workflow uploads it (R070.13).
        self.assertFalse(
            any(
                step.get("uses") == "./.github/actions/publish-distribution"
                for step in steps
            )
        )
        self.assertLess(validate, len(steps))
        frozen = self.workflow["jobs"]["candidate-set"]
        self.assertIn("build-sdist", frozen["needs"])
        self.assertNotIn("publish-sdist", self.workflow["jobs"])
        self.assertFalse(
            any(
                step.get("uses") == "./.github/actions/publish-distribution"
                for step in frozen["steps"]
            )
        )

    def test_storage_crash_processes_do_not_overlap_sibling_file_tests(self):
        jobs = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())["jobs"]
        commands = [step.get("run", "") for step in jobs["gates-storage"]["steps"]]
        storage = (
            "python3 scripts/cargo_test_rescue.py cargo test --locked "
            "-p medulla-storage -p medulla-storage-tests --all-features "
            "--no-fail-fast -- --test-threads=1"
        )
        self.assertEqual(commands.count(storage), 1)
        workspace = next(
            step["run"]
            for step in jobs["gates-crates"]["steps"]
            if "--locked --workspace" in step.get("run", "")
        )
        self.assertIn("--exclude medulla-storage ", workspace)
        self.assertIn("--exclude medulla-storage-tests ", workspace)
        self.assertNotIn("--test-threads=1", workspace)
        steps = jobs["gates-storage"]["steps"]
        self.assertEqual(steps, jobs["gates-crates"]["steps"])
        storage_step = next(step for step in steps if step.get("run") == storage)
        self.assertEqual(storage_step["if"], "github.job == 'gates-storage'")
        for step in steps:
            name = step.get("name", "")
            if name in (
                "Resolve the published base",
                "Resolve pull-request test scope (workspace crates)",
                "Test (every other workspace crate -- pull request fast subset)",
            ):
                self.assertEqual(
                    step["if"],
                    "github.job == 'gates-crates' && "
                    "github.event_name == 'pull_request'",
                )
            elif step.get("run") == workspace:
                self.assertEqual(
                    step["if"],
                    "github.job == 'gates-crates' && "
                    "github.event_name != 'pull_request'",
                )
        self.assertIn("gates-storage", jobs["engine-main-wheel"]["needs"])

    def _assert_candidate_job_uses_same_run_artifacts(self):
        job = self.workflow["jobs"]["candidate-set"]
        self.assertIn("github.event_name == 'push'", job["if"])
        for step in job["steps"]:
            if step.get("uses", "").startswith("actions/download-artifact@"):
                self.assertNotIn("run-id", step.get("with", {}))
                self.assertNotIn("github-token", step.get("with", {}))

    def _assert_candidate_set_checks_every_platform(self):
        steps = self.workflow["jobs"]["candidate-set"]["steps"]
        verify = "\n".join(step.get("run", "") for step in steps)
        for required in (
            "manylinux_2_28_x86_64",
            "manylinux_2_28_aarch64",
            "win_amd64",
            "publication.py preflight",
            "scripts/release_candidate_set.py dist",
            "--require-engine-kernel",
            "xtask verify-release-tag",
        ):
            self.assertIn(required, verify)
        self.assertNotIn("postverify", verify)

    def _assert_nothing_uploads_to_pypi(self):
        text = (ROOT / ".github/workflows/release.yml").read_text()
        self.assertNotIn("PYPI_API_TOKEN", text)
        self.assertNotIn("twine", text)
        self.assertNotIn("publish-distribution", text)
        jobs = self.workflow["jobs"]
        names = [step.get("name", "") for step in jobs["build"]["steps"]]
        smoke = next(i for i, n in enumerate(names) if n.startswith("Smoke test"))
        upload = next(
            i for i, n in enumerate(names) if n.startswith("Upload wheel artifact")
        )
        self.assertLess(smoke, upload)

    def test_same_run_artifacts_and_no_blind_skip(self):
        self._assert_candidate_job_uses_same_run_artifacts()
        self._assert_candidate_set_checks_every_platform()
        # The workflow builds and freezes; the release host publishes.
        self._assert_nothing_uploads_to_pypi()

    def test_release_metadata_and_staging(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            pin = root / "rust.toml"
            pin.write_text('[toolchain]\nchannel = "1.96.0"\n')
            self.assertEqual(METADATA.rust_pin(pin), "1.96.0")
            pin.write_text('[toolchain]\nchannel = "stable"\n')
            with self.assertRaises(ValueError):
                METADATA.rust_pin(pin)
            source = root / "primary"
            source.mkdir()
            with self.assertRaises(ValueError):
                METADATA.stage(source, root / "dist")
            wheel = source / "medulla-2.27.0-py3-none-any.whl"
            wheel.write_bytes(b"exact primary wheel")
            METADATA.stage(source, root / "dist")
            self.assertEqual(
                (root / "dist" / wheel.name).read_bytes(), wheel.read_bytes()
            )
            with self.assertRaises(FileExistsError):
                METADATA.stage(source, root / "dist")
        with patch.object(METADATA.subprocess, "check_output", return_value="1234\n"):
            self.assertEqual(METADATA.source_time(), "1234")
        with patch.object(METADATA.subprocess, "check_output", return_value="bad\n"):
            with self.assertRaises(ValueError):
                METADATA.source_time()

    def test_reproduction_comparison_precedes_staging(self):
        with (
            patch.object(METADATA.subprocess, "run") as compare,
            patch.object(METADATA, "stage") as stage,
        ):
            METADATA.verify_and_stage(False)
            compare.assert_not_called()
            stage.assert_called_once()
        with (
            patch.object(
                METADATA.subprocess, "run", side_effect=RuntimeError("different bytes")
            ),
            patch.object(METADATA, "stage") as stage,
        ):
            with self.assertRaises(RuntimeError):
                METADATA.verify_and_stage(True)
            stage.assert_not_called()
        with (
            patch.object(METADATA.subprocess, "run") as compare,
            patch.object(METADATA, "stage"),
        ):
            METADATA.verify_and_stage(True)
            self.assertIn(
                "scripts/compare_wheel_reproducibility.py", compare.call_args.args[0]
            )
            self.assertTrue(compare.call_args.kwargs["check"])

    def test_shared_smoke_retains_runtime_checks(self):
        script = (ROOT / "scripts/release_wheel_smoke.sh").read_text()
        for proof in (
            "set -euo pipefail",
            "--force-reinstall",
            "unexpected medulla-server console script",
            "resolve_server_binary",
            "metadata.requires",
            "numpy",
            "n.sum(values)==10.0",
            "import medulla.engine",
        ):
            self.assertIn(proof, script)
        hosted_steps = self.workflow["jobs"]["build"]["steps"]
        self.assertTrue(
            any(
                step.get("run", "").strip() == "bash scripts/release_wheel_smoke.sh"
                for step in hosted_steps
            )
        )


if __name__ == "__main__":
    unittest.main()
