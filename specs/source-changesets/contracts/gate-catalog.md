# Seam: gate catalog

Provider: medulla MEDULLA-SCM-R015.1
Consumer: pipelines PIPE-GATES-R004

## Wire shape

Each repository's hook configuration and CI gate jobs declare, per gate: `gate_id`, `gate_version`, `kind` (`Shape`, `Query` or `Tool`), `input_globs` and `cost_class`. MEDULLA-SCM-R015.1 projects each declaration into one `GateDefinition` record on ingest. Resource needs (`cpu_millis`, `memory_mb`, `wall_budget_ms`) are not declared; the engine derives them from measured runs. Pipelines reads the recorded verdicts of a tagged head before a publish.

## Refusal codes

The gate catalog and release rows that extend `PIPE-GATES-R004` are listed in research.md.

`GATE_UNKNOWN` for a verdict whose `gate_id` has no definition. `GATE_BUDGET_UNSATISFIABLE` (MEDULLA-SCM-R015.5) when a gate's need exceeds every registered worker.

## Authoritative types

`GateDefinition` and `GateRun` (planned) beside the verdict type in `crates/medulla-source-types/src/gate_verdict.rs`.

## Test vectors

`crates/medulla-handler-ingest/src/source_ingestion/gate_projection.rs::tests::hook_config_projects_one_definition_per_gate` (planned) is the vector; pipelines proves its catalog against the same fields and refusal codes.
