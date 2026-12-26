"""MEDULLA-CONTRACT-R018: the crates gate follows the declared pyo3 feature surface.

Collected by the existing python-suite job. These checks parse configuration;
they do not replace the native crates gate's compilation and test evidence.
"""

import shlex
from pathlib import Path

import pytest
import tomllib
import yaml

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
PACKAGES = ("medulla-numeric", "medulla-pyengine")


@pytest.fixture
def release_matrix():
    workflow = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())
    manifests = {
        package: tomllib.loads((ROOT / "crates" / package / "Cargo.toml").read_text())
        for package in PACKAGES
    }
    return workflow, manifests


def _crates_step(workflow):
    # Select executable cargo-test arguments, not a step label or a comment
    # elsewhere in the workflow. Fail if the job loses or duplicates this gate.
    matches = []
    for step in workflow["jobs"]["gates-pyo3"]["steps"]:
        tokens = shlex.split(step.get("run", ""), comments=True)
        if "cargo" in tokens and tokens[tokens.index("cargo") + 1 :][:1] == ["test"]:
            packages = {
                tokens[i + 1] for i, token in enumerate(tokens) if token == "-p"
            }
            if packages == set(PACKAGES):
                matches.append(step)
    assert len(matches) == 1, "expected one pyo3 crates test command"
    return matches[0]


def _enabled_features(selected, manifests):
    enabled = set()
    pending = list(selected)
    while pending:
        qualified = pending.pop()
        if qualified in enabled:
            continue
        enabled.add(qualified)
        package, feature = qualified.split("/", 1)
        features = manifests[package]["features"]
        pending.extend(
            f"{package}/{child}"
            for child in features.get(feature, [])
            if child in features
        )
    return enabled


def _assert_matrix(workflow, manifests):
    tokens = shlex.split(_crates_step(workflow)["run"], comments=True)
    assert tokens.count("--features") == 1, "expected explicit crates feature matrix"
    selected = set(tokens[tokens.index("--features") + 1].split(","))
    # The crates job promises every feature except python: extension-module
    # cannot link test binaries. `default` is Cargo's aggregate, not a domain.
    expected = {
        f"{package}/{feature}"
        for package, manifest in manifests.items()
        for feature in manifest["features"]
        if feature not in {"default", "python"}
    }
    assert "medulla-numeric/motif" in expected, "motif must remain a declared feature"
    assert selected <= expected, (
        f"release feature drift: unexpected={sorted(selected - expected)}"
    )
    actual = _enabled_features(selected, manifests)
    assert actual == expected, (
        f"release feature drift: missing={sorted(expected - actual)}, "
        f"unexpected={sorted(actual - expected)}"
    )


@pytest.mark.spec("MEDULLA-CONTRACT-R018")
def test_release_crates_match_manifest_features(release_matrix):
    _assert_matrix(*release_matrix)


def test_existing_python_suite_collects_root_tests(release_matrix):
    workflow, _ = release_matrix
    commands = [
        shlex.split(step.get("run", "").replace("\\\n", ""), comments=True)
        for step in workflow["jobs"]["python-suite"]["steps"]
    ]
    assert any(
        tokens[i : i + 4] == ["python3", "-m", "pytest", "tests/"]
        for tokens in commands
        for i in range(len(tokens))
    ), "existing Python suite must collect the root tests, including this check"


@pytest.mark.parametrize("package", PACKAGES)
def test_each_declared_feature_is_required(release_matrix, package):
    workflow, manifests = release_matrix
    step = _crates_step(workflow)
    original = step["run"]
    tokens = shlex.split(original)
    features = {
        feature
        for feature in tokens[tokens.index("--features") + 1].split(",")
        if feature.startswith(f"{package}/")
    }
    assert features
    for qualified in sorted(features):
        # Mutate the real command, including motif; a comment cannot restore it.
        step["run"] = (
            original.replace(qualified + ",", "").replace("," + qualified + " ", " ")
            + f" # {qualified}"
        )
        with pytest.raises(AssertionError, match="release feature drift"):
            _assert_matrix(workflow, manifests)


@pytest.mark.parametrize("package", PACKAGES)
def test_new_manifest_feature_requires_release_coverage(release_matrix, package):
    workflow, manifests = release_matrix
    manifests[package]["features"]["new-test-feature"] = []
    with pytest.raises(AssertionError, match=f"{package}/new-test-feature"):
        _assert_matrix(workflow, manifests)
    step = _crates_step(workflow)
    step["run"] = step["run"].replace(
        "--features ", f"--features {package}/new-test-feature,"
    )
    _assert_matrix(workflow, manifests)


@pytest.mark.parametrize("feature", ["python", "unknown-feature"])
def test_unexpected_release_features_fail(release_matrix, feature):
    workflow, manifests = release_matrix
    step = _crates_step(workflow)
    step["run"] = step["run"].replace(
        "--features ", f"--features medulla-numeric/{feature},"
    )
    with pytest.raises(AssertionError, match="release feature drift"):
        _assert_matrix(workflow, manifests)


def test_removing_motif_from_both_surfaces_still_fails(release_matrix):
    workflow, manifests = release_matrix
    del manifests["medulla-numeric"]["features"]["motif"]
    step = _crates_step(workflow)
    step["run"] = step["run"].replace("medulla-numeric/motif,", "")
    with pytest.raises(AssertionError, match="motif must remain"):
        _assert_matrix(workflow, manifests)


def test_transitive_feature_drift_fails(release_matrix):
    workflow, manifests = release_matrix
    manifests["medulla-pyengine"]["features"]["ml-pipeline"].remove("graphlearn")
    with pytest.raises(AssertionError, match="medulla-pyengine/graphlearn"):
        _assert_matrix(workflow, manifests)


@pytest.mark.parametrize("mutation", ["remove", "duplicate", "comment", "build"])
def test_crates_gate_cannot_disappear(release_matrix, mutation):
    workflow, manifests = release_matrix
    step = _crates_step(workflow)
    steps = workflow["jobs"]["gates-pyo3"]["steps"]
    if mutation == "remove":
        steps.remove(step)
    elif mutation == "duplicate":
        steps.append(step.copy())
    elif mutation == "comment":
        step["run"] = "# " + step["run"]
    else:
        step["run"] = step["run"].replace("cargo test", "cargo build")
    with pytest.raises(AssertionError, match="expected one pyo3 crates test command"):
        _assert_matrix(workflow, manifests)


# Pull requests lint the workspace profile (`quality-advisory`); the release
# profiles run in `clippy-release-profiles` on main pushes, nightly and dispatch.
CLIPPY_JOBS = ("quality-advisory", "clippy-release-profiles")


CLIPPY_COMMAND = """\
set -euo pipefail
if [[ "${{ matrix.profile.flags }}" == --workspace* ]]; then
  cargo clippy --locked --keep-going ${{ matrix.profile.flags }} --exclude medulla-numeric --all-targets -- -D warnings
  env -u CLIPPY_CONF_DIR cargo clippy --locked --keep-going -p medulla-numeric --all-features --all-targets -- -D warnings
else
  cargo clippy --locked --keep-going ${{ matrix.profile.flags }} --all-targets -- -D warnings
fi
"""  # noqa: E501


def _is_clippy_step(step):
    return step.get("name", "").startswith("Clippy (") and "cargo clippy " in step.get(
        "run", ""
    )


def _clippy_profiles(workflow):
    return [
        profile
        for name in CLIPPY_JOBS
        for profile in workflow["jobs"][name]["strategy"]["matrix"]["profile"]
    ]


def _assert_required_clippy_declarations(workflow):
    job = workflow["jobs"]["quality-advisory"]
    assert workflow["jobs"]["clippy-release-profiles"]["steps"] == job["steps"], (
        "release Clippy profiles must share the blocking Clippy steps"
    )
    profiles = _clippy_profiles(workflow)
    required = {
        "published-full": "--no-default-features --features full,ast-extended",
        "workspace-all-features": "--workspace --all-features",
    }
    for name, flags in required.items():
        matches = [profile for profile in profiles if profile["name"] == name]
        assert len(matches) == 1, f"required Clippy profile must occur once: {name}"
        assert shlex.split(matches[0]["flags"]) == shlex.split(flags)
    commands = [step for step in job["steps"] if _is_clippy_step(step)]
    assert len(commands) == 1, "expected one executable Clippy command"
    command = commands[0]
    assert "if" not in command and not command.get("continue-on-error", False)
    assert not job.get("continue-on-error", False)
    assert command["run"] == CLIPPY_COMMAND
    headers = [
        step
        for step in job["steps"]
        if step.get("name") == "Install librdkafka/Cyrus-SASL build headers"
    ]
    assert len(headers) == 1 and "if" not in headers[0]
    assert "libsasl2-dev" in shlex.split(headers[0]["run"], comments=True)
    assert "libcurl4-openssl-dev" in shlex.split(headers[0]["run"], comments=True)


# This is partial parent declaration coverage, not native execution evidence.
@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R011")
@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R011.5")
@pytest.mark.spec("MEDULLA-CONTRACT-R037")
def test_required_clippy_profiles_and_command_are_declared(release_matrix):
    workflow, _ = release_matrix
    _assert_required_clippy_declarations(workflow)


def _drop_published_full_profile(job):
    profiles = job["strategy"]["matrix"]["profile"]
    profiles[:] = [p for p in profiles if p["name"] != "published-full"]


def _drop_published_full_release_profile(workflow):
    _drop_published_full_profile(workflow["jobs"]["clippy-release-profiles"])


def _break_profile_flags(job):
    job["strategy"]["matrix"]["profile"][0]["flags"] = "--workspace"


def _comment_out_clippy_command(job):
    command = next(s for s in job["steps"] if _is_clippy_step(s))
    command["run"] = "# " + command["run"]


def _drop_header_install_step(job):
    job["steps"] = [
        s
        for s in job["steps"]
        if s.get("name") != "Install librdkafka/Cyrus-SASL build headers"
    ]


def _on_workspace_job(mutate):
    return lambda workflow: mutate(workflow["jobs"]["quality-advisory"])


def _diverge_release_profile_steps(workflow):
    job = workflow["jobs"]["clippy-release-profiles"]
    job["steps"] = [dict(step) for step in job["steps"]]
    _comment_out_clippy_command(job)


CLIPPY_DECLARATION_MUTATIONS = {
    "profile": _drop_published_full_release_profile,
    "flags": _on_workspace_job(_break_profile_flags),
    "command": _on_workspace_job(_comment_out_clippy_command),
    "headers": _on_workspace_job(_drop_header_install_step),
    "release-steps": _diverge_release_profile_steps,
}


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R011.5")
@pytest.mark.parametrize("mutation", list(CLIPPY_DECLARATION_MUTATIONS))
def test_required_clippy_declaration_drift_is_refused(release_matrix, mutation):
    workflow, _ = release_matrix
    CLIPPY_DECLARATION_MUTATIONS[mutation](workflow)
    with pytest.raises(AssertionError):
        _assert_required_clippy_declarations(workflow)


# spec: MEDULLA-CONTRACT-R018
def test_pyo3_gate_is_independent_required_and_keeps_trusted_cache_policy(
    release_matrix,
):
    workflow, _ = release_matrix
    jobs = workflow["jobs"]
    job = jobs["gates-pyo3"]
    assert job["needs"] == "changes"
    assert job["if"] == (
        "needs.changes.outputs.code == 'true' && "
        "((github.event_name == 'schedule' || github.event_name == 'workflow_dispatch' "
        "|| startsWith(github.ref, 'refs/tags/v')) || "
        "needs.changes.outputs.packaging == 'true')"
    )
    assert (
        job["timeout-minutes"]
        == "${{ github.event_name == 'pull_request' && 90 || 90 }}"
    )
    assert job["runs-on"] == "ubuntu-24.04"
    assert job.get("env") == jobs["gates-crates"].get("env")
    assert "sccache" not in str(job).lower()
    caches = [
        step
        for step in job["steps"]
        if step.get("uses", "").startswith("Swatinem/rust-cache@")
    ]
    assert len(caches) == 1
    assert caches[0]["with"]["shared-key"] == "medulla-ci-gates-ubuntu-24.04-v1"
    assert caches[0]["with"]["save-if"] == "${{ github.ref == 'refs/heads/main' }}"
    steps = {step.get("name"): step for step in job["steps"]}
    assert steps["Test (pyo3 crates, every feature except python)"]["if"] == (
        "github.job == 'gates-pyo3'"
    )
    assert steps["Test (storage crate, isolated crash-process lifecycle)"]["if"] == (
        "github.job == 'gates-storage'"
    )
    assert job["steps"] == jobs["gates-crates"]["steps"]
    for consumer in ("engine-main-wheel",):
        assert "gates-pyo3" in jobs[consumer]["needs"]


# Partial declaration coverage, not native execution evidence: the slim
# profile's compile-and-lint evidence remains owned by the CI legs.
@pytest.mark.spec("MEDULLA-CONTRACT-R046")
def test_release_workflow_checks_the_slim_server_profile(release_matrix):
    workflow, _ = release_matrix
    profiles = _clippy_profiles(workflow)
    matches = [profile for profile in profiles if profile["name"] == "slim-server"]
    assert len(matches) == 1, "slim-server Clippy profile must occur once"
    assert shlex.split(matches[0]["flags"]) == shlex.split(
        "--no-default-features --features server"
    )
    runs = [
        str(step.get("run", "")) for step in workflow["jobs"]["gates-variants"]["steps"]
    ]
    assert any("--no-default-features --features server" in run for run in runs), (
        "no gate compiles the slim server profile"
    )


# Declaration coverage only: the slim-server Clippy matrix leg lints
# `--no-default-features --features server` with warnings denied (not merely
# reported) by the single blocking Clippy command. The native execution
# evidence remains owned by the CI leg.
@pytest.mark.spec("MEDULLA-CONTRACT-R032")
def test_slim_server_clippy_profile_lints_with_warnings_denied(release_matrix):
    workflow, _ = release_matrix
    job = workflow["jobs"]["clippy-release-profiles"]
    profiles = job["strategy"]["matrix"]["profile"]
    matches = [profile for profile in profiles if profile["name"] == "slim-server"]
    assert len(matches) == 1, "slim-server Clippy profile must occur once"
    assert shlex.split(matches[0]["flags"]) == shlex.split(
        "--no-default-features --features server"
    )
    commands = [step for step in job["steps"] if _is_clippy_step(step)]
    assert len(commands) == 1, "expected one executable Clippy command"
    command = commands[0]
    # Every matrix profile's flags (the slim server's included) reach the
    # single lint command, where warnings are denied; a non-workspace profile
    # takes the plain branch that lints exactly its own flags.
    assert "${{ matrix.profile.flags }}" in command["run"]
    assert command["run"] == CLIPPY_COMMAND
    assert "if" not in command and not command.get("continue-on-error", False)
    assert not job.get("continue-on-error", False)


@pytest.mark.spec("MEDULLA-CONTRACT-R047")
def test_engine_main_wheel_publishes_a_prerelease_on_main_push_only(release_matrix):
    workflow, _ = release_matrix
    job = workflow["jobs"]["engine-main-wheel"]
    # The full matrix, and so the prerelease, runs on the nightly schedule.
    assert "schedule" in job["if"] and "needs.gates.result == 'success'" in job["if"]
    assert "gates-variants" in job["needs"]
    assert job["env"]["MEDULLA_WHEEL_TARGET"] == "x86_64-unknown-linux-gnu"
    names = [str(step.get("name", "")) for step in job["steps"]]
    assert any("Smoke test" in name for name in names)
    assert any("SHA256SUMS" in str(step.get("run", "")) for step in job["steps"])
    publish = next(
        step for step in job["steps"] if str(step.get("name", "")).startswith("Publish")
    )
    assert "gh release create engine-main" in publish["run"]
    assert "--prerelease" in publish["run"]
    # The prerelease is replaced (not appended to) and targets the source commit.
    assert "gh release delete engine-main" in publish["run"]
    assert '--target "$SOURCE_SHA"' in publish["run"]
    assert publish["env"]["SOURCE_SHA"] == "${{ github.sha }}"
    assert "dist/SHA256SUMS" in publish["run"]
    assert "dist/medulla-*.whl" in publish["run"]


def test_only_workspace_clippy_runs_on_pull_requests(release_matrix):
    workflow, _ = release_matrix
    job = workflow["jobs"]["quality-advisory"]
    assert job["timeout-minutes"] == (
        "${{ github.event_name == 'pull_request' && 30 || 60 }}"
    )
    assert job["if"] == "needs.changes.outputs.code == 'true'"
    assert job["strategy"]["fail-fast"] is False
    assert [p["name"] for p in job["strategy"]["matrix"]["profile"]] == [
        "workspace-all-features"
    ]
    release = workflow["jobs"]["clippy-release-profiles"]
    assert release["if"] == (
        "needs.changes.outputs.code == 'true' && "
        "(github.event_name == 'schedule' || "
        "github.event_name == 'workflow_dispatch' || "
        "startsWith(github.ref, 'refs/tags/v'))"
    )
    assert release["strategy"]["fail-fast"] is False
    assert {p["name"] for p in release["strategy"]["matrix"]["profile"]} == {
        "published-full",
        "slim-server",
    }
    _assert_required_clippy_declarations(workflow)


# Declaration coverage only: the jobs-only build of the jobs handler crate is
# compiled by the feature-matrix leg, not by this test. Its `jobs` feature
# compiles `JobKind::ProgramOptimize` in, so every `JobKind` match names the
# variant (refusing it fail-closed without `program-optimization`) under any
# feature unification.
@pytest.mark.spec("MEDULLA-CONTRACT-R033")
def test_feature_matrix_builds_the_jobs_only_handler_crate(release_matrix):
    workflow, _ = release_matrix
    job = workflow["jobs"]["feature-matrix"]
    targets = job["strategy"]["matrix"]["target"]
    matches = [t for t in targets if t["name"] == "crate-medulla-handler-jobs-jobs"]
    assert len(matches) == 1, "the jobs-only medulla-handler-jobs leg must occur once"
    assert shlex.split(matches[0]["flags"]) == shlex.split(
        "-p medulla-handler-jobs --no-default-features --features jobs"
    )
    assert any(
        "cargo build ${{ matrix.target.flags }}" in str(step.get("run", ""))
        for step in job["steps"]
    )
    jobs_crate = tomllib.loads((ROOT / "crates/medulla-handler-jobs/Cargo.toml").read_text())
    assert (
        "medulla-work-types/program-optimization" in jobs_crate["features"]["jobs"]
    ), "the jobs feature must compile JobKind::ProgramOptimize in"


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R083.4")
def test_full_contains_kvcache_server():
    root = tomllib.loads((ROOT / "Cargo.toml").read_text())
    assert "kvcache-server" in root["features"]["full"]


@pytest.mark.spec("MEDULLA-CONTRACT-R046.1")
def test_root_dev_dependencies_do_not_force_features():
    root = tomllib.loads((ROOT / "Cargo.toml").read_text())
    edge = root["dev-dependencies"]["medulla-store-apply-tests"]
    assert edge.get("default-features") is False, (
        "the dev-dependency edge must not force the crate's default features: "
        "they enable medulla-store-apply/security, which the slim-server "
        "profile leaves off for medulla-persistence"
    )
    assert "medulla-store-apply-tests/security" in root["features"]["security"], (
        "the security profile must enable the test crate's security feature"
    )


# MEDULLA-CONTRACT-R067.15: the crate-isolation check compiles every workspace
# member under its own default features. The eight members that failed the
# scheduled main run carry the wiring that makes their default build compile:
# feature edges, required-features and cfg gates that match the gated symbol.
def _manifest(crate):
    return tomllib.loads((ROOT / "crates" / crate / "Cargo.toml").read_text())


@pytest.mark.spec("MEDULLA-CONTRACT-R067.15")
def test_the_crate_isolation_shards_cover_every_crate_once():
    jobs = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())["jobs"]
    shards = {
        (step["if"].split("'")[1], step["run"].split()[-1])
        for step in jobs["gates-crates"]["steps"]
        if "xtask crate-isolation" in step.get("run", "")
    }
    assert shards == {("gates-pyo3", "1/2"), ("gates-crates", "2/2")}
    for job, _shard in shards:
        assert jobs[job]["steps"] == jobs["gates-crates"]["steps"]


def _bench(manifest, name):
    return next(bench for bench in manifest["bench"] if bench["name"] == name)


def _source(crate, *path):
    return (ROOT / "crates" / crate / Path(*path)).read_text()


@pytest.mark.spec("MEDULLA-CONTRACT-R067.15")
def test_the_published_answer_schema_covers_the_decision_jobs():
    # These crates put decision-run types into the published answer schema; the
    # types derive it only behind their own crate's feature, which a build of a
    # few crates alone turns on through these edges and nowhere else.
    for crate in (
        "medulla-protocol-types",
        "medulla-protocol-contracts",
        "medulla-decision-outcome-types",
    ):
        manifest = _manifest(crate)
        assert "medulla-decision-run-types" in manifest["dependencies"]
        assert (
            "medulla-decision-run-types/contract-schema"
            in manifest["features"]["contract-schema"]
        ), f"{crate} must hand contract-schema on to the decision-run types"


def test_crate_isolation_feature_wiring():
    # The decision fixtures module reads the dependency's fixtures module,
    # which exists only with test-support; the dev-dep edge must carry it.
    edge = _manifest("medulla-decision-types")["dev-dependencies"][
        "medulla-decision-policy-types"
    ]
    assert "test-support" in edge["features"], (
        "the dev-dependency edge must enable the fixtures feature its "
        "crate's own decision_fixtures module reads"
    )

    # Benches that read feature-gated modules declare required-features.
    assert _bench(_manifest("medulla-handler-decide"), "task_context")[
        "required-features"
    ] == ["decide"], "the task_context bench reads a decide-gated export"
    assert _bench(_manifest("medulla-plan"), "code_context")["required-features"] == [
        "query"
    ], "the code_context bench drives the query-gated module"

    # The SQL modality contract implies the storage feature that holds its
    # value type, the pairing every sibling modality crate uses.
    assert "sql" in _manifest("medulla-table-store")["features"]["contract"], (
        "contract must see TableSnapshotRow, which lives behind sql"
    )

    # A module that names a feature-gated symbol is gated by that feature,
    # and its callers and proofs follow the same gate.
    assert '#[cfg(feature = "query")]\npub mod memory_ingest;' in _source(
        "medulla-handler-graph", "src", "graph_ops.rs"
    ), "memory_ingest embeds through the query-gated server-ops embedder"
    assert (
        '#[cfg(feature = "query")]\n'
        "    medulla_handler_graph::graph_ops::memory_ingest::remember_thread"
        in _source(
            "medulla-server-graph",
            "src",
            "dispatch",
            "graph_pipeline",
            "native_routes.rs",
        )
    ), "the sealing call must follow the module's query gate"
    assert (
        '#[cfg(feature = "query")]\n#[test]\n'
        "fn source_ingest_transcript_becomes_episodic_memory"
        in _source("medulla-handler-graph", "src", "graph_ops", "memory_surface_tests.rs")
    ), "the sealing proof must follow the module's query gate"

    # Every write of the RLS owner key carries the security feature that
    # gates the key in medulla-graph-core.
    lines = _source("medulla-handler-ingest-changeset", "src", "ingest_readback.rs").splitlines()
    sites = [i for i, line in enumerate(lines) if "RLS_OWNER_ID_KEY" in line]
    assert sites, "the readback module must still name the owner key"
    for index in sites:
        preceding = "\n".join(lines[max(0, index - 4) : index])
        assert '#[cfg(feature = "security")]' in preceding, (
            f"line {index + 1} names the owner key without the security gate"
        )

    # The shared replay fixture self-gates on the features of its two
    # consumers, so the default test build never compiles the redb backend.
    assert (
        '#![cfg(all(feature = "redb", feature = "object-store", '
        'feature = "test-support"))]'
        in _source("medulla-persistence", "tests", "common", "replay_fixture.rs")
    ), "the fixture writes through RedbBackend, which exists only with redb"

    # The evidence-forest proof follows the lib module it drives.
    assert '#[cfg(feature = "query")]\n#[path = "evidence_forest.rs"]' in _source(
        "medulla-plan", "tests", "integration.rs"
    ), "the proof reads the query-gated evidence_forest module"

    # The machine inventory names the drain machine, which exists only with
    # raft; the inventory module follows that feature.
    assert '#[cfg(feature = "raft")]\nmod machine_inventory;' in _source(
        "medulla-raft-xshard", "src", "tests", "mod.rs"
    ), "the inventory reads crate::drain, which exists only with raft"
