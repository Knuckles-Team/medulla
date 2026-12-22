# MEDULLA-COMPUTER-USE — Quickstart

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

The proof of every row is a bound test under `tests/`. Run the family's tests:

`uv run pytest tests/test_computer_use_observation_evidence.py tests/test_computer_use_action_evidence.py tests/test_computer_use_approval_evidence.py tests/test_computer_use_session_evidence_query.py tests/test_computer_use_evidence_append_only.py tests/test_computer_use_session_events.py tests/test_computer_use_evidence_budgets.py -q`

The budget tests (`tests/test_computer_use_evidence_budgets.py`) are the measurement gates of `MEDULLA-COMPUTER-USE-R001.1` to `MEDULLA-COMPUTER-USE-R001.4`: each times one phase of the evidence path and fails above the caps of its row. On a host where the engine cannot build, the Python subset runs under `-m no_engine` and the comparison against a clean-main baseline worktree is the established precedent; the measurement tests run under the validation wave.
