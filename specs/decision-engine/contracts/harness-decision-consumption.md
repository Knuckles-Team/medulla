# Seam: harness consumption of decisions

Provider: medulla MEDULLA-DECISION-ENGINE-R134.111
Provider: medulla MEDULLA-DECISION-ENGINE-R134.111.9
Provider: medulla MEDULLA-DECISION-ENGINE-R134.111.12
Provider: medulla MEDULLA-DECISION-ENGINE-R134.111.23
Provider: medulla MEDULLA-DECISION-ENGINE-R134.111.25
Consumer: meristem MERISTEM-HARNESS-CYCLE-R001
Consumer: meristem MERISTEM-RUN-R001.6.1
Consumer: meristem MERISTEM-RUN-R001.6.2

## Wire shape

The harness sends a task-plan request through arbora. Medulla returns a bounded task graph with cited facts. The harness applies the plan and never reranks it. A task may carry a typed tool call whose arguments are literals or references to the output of a direct dependency. Medulla checks the form of each reference; the harness resolves it at run time and refuses a path that does not exist.

`start_order.ranks` names one rank for each step, zero first. Whenever a place is free, the harness starts the ready step with the lowest rank. It computes no order of its own. `start_order.basis` says whether the ranks rest on the durations of the steps or count each step as one.

`reasoning` names the setting of each step that states a wish: the value to send, or no value, and the reason. The harness sends this value and chooses none. The plan digest covers the ranks and the settings, so a run that goes on from a checkpoint keeps both.

## Refusal codes

Medulla refuses a stale or malformed plan input with a typed code before it exposes a plan.

## Authoritative types

`task_plan` types in `crates/medulla-decision-task-plan-types/src/decision/task_plan.rs`.

## Test vectors

The served tests named by the provider row are the vectors; the consumer proves its side against the same request and response types.
