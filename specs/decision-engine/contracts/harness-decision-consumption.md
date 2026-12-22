# Seam: harness consumption of decisions

Provider: medulla MEDULLA-DECISION-ENGINE-R134.111
Provider: medulla MEDULLA-DECISION-ENGINE-R134.111.9
Provider: medulla MEDULLA-DECISION-ENGINE-R134.111.12
Consumer: meristem MERISTEM-HARNESS-CYCLE-R001
Consumer: meristem MERISTEM-RUN-R001.6.1
Consumer: meristem MERISTEM-RUN-R001.6.2

## Wire shape

The harness sends a task-plan request through arbora. Medulla returns a bounded task graph with cited facts. The harness applies the plan and never reranks it. A task may carry a typed tool call whose arguments are literals or references to the output of a direct dependency. Medulla checks the form of each reference; the harness resolves it at run time and refuses a path that does not exist.

## Refusal codes

Medulla refuses a stale or malformed plan input with a typed code before it exposes a plan.

## Authoritative types

`task_plan` types in `crates/medulla-decision-program-types/src/decision/task_plan.rs`.

## Test vectors

The served tests named by the provider row are the vectors; the consumer proves its side against the same request and response types.
