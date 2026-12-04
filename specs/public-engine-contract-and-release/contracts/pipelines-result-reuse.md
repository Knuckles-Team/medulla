# Seam: medulla declares check inputs and pipelines reuses green results

Provider: pipelines PIPE-GATES-R110
Provider: pipelines PIPE-GATES-R110.1
Provider: pipelines PIPE-GATES-R110.4
Provider: pipelines PIPE-GATES-R110.6
Provider: pipelines PIPE-GATES-R110.7
Consumer: medulla MEDULLA-CONTRACT-R075
Consumer: medulla MEDULLA-CONTRACT-R075.1
Consumer: medulla MEDULLA-CONTRACT-R075.3
Consumer: medulla MEDULLA-CONTRACT-R075.7
Consumer: medulla MEDULLA-CONTRACT-R075.8

A repository declares, per check, the inputs that decide its result. The hook runner of the
pipelines package computes a key from them, looks the key up in a result store, and runs the check
only when no trusted green result exists for the key.

## Wire shape

The declaration is the TOML file `.config/check-inputs.toml`: one table `[checks."<id>"]` per check,
with `files` (globs over tracked files), `config` (files), `tools` (commands whose output is hashed),
`commands` (commands whose output is hashed, for example `cargo xtask crate-digest --package
{package}`), `env` (variable names), `volatile` (true: never reused) and `max_age_days`. An id with
`*` is a template; `--param name=value` fills its placeholders. The runner is `pipelines-hook
run-check <id> -- <command>`; the lookup and record commands are `pipelines-hook result-lookup` and
`pipelines-hook result-record`. The stage commands are `pipelines-hook stage-time` and
`pipelines-hook stage-budget`, which read `.config/stage-budgets.toml`.

## Authoritative types

`CheckDeclaration`, `CheckKey` and `CheckResult` of `pipelines_hooks/results/model.py` (PIPE-GATES-R110.1) are the
types; `.config/check-inputs.toml` and `.config/stage-budgets.toml` are their serialized forms in this repository.

## Test vectors

`tests/hooks/test_result_key.py` of the pipelines repository holds fixed declarations and their expected keys; this
repository's `tests/test_check_inputs_declared.py` proves its own file parses against the same schema.

## Refusal codes

`RESULT_KEY_UNDECLARED` (a check with no declaration is always run and reported), `RESULT_UNTRUSTED`
(a result from a tier the caller does not trust is ignored and the check runs), `STAGE_OVER_BUDGET`,
`STAGE_BUDGET_RAISED`.

## Owner rows

- pipelines: PIPE-GATES-R110 (rollup), PIPE-GATES-R110.1 (declaration and key), PIPE-GATES-R110.4 (lookup and
  record), PIPE-GATES-R110.6 (stage time and budget gate), PIPE-GATES-R110.7 (hot-path proof).
- medulla: MEDULLA-CONTRACT-R075 (the declarations, the per-package digest, the scoped test runs, the
  budgets), MEDULLA-CONTRACT-R075.1, MEDULLA-CONTRACT-R075.3, MEDULLA-CONTRACT-R075.7, MEDULLA-CONTRACT-R075.8.
