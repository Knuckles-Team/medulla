# MEDULLA-QUANTUM-WISDOM — Data model

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).
This family adds no store and no vocabulary module: every record below is
graph data written through the existing epistemic spine.

## Run record (R001)

One graph record per quantum run, committed at job completion beside the
existing `:QuantumJob`, `:Claim` and `:Evidence` writes of the workload
path. Fields: program hash (content address of the program bytes),
backend id (the registered backend, or the simulator route), shots and
counts (the sampling outcome, empty for an exact run), planner audit (the
routing decision and its rule), and exactness (the result's exactness
field, false unless certified by R009). The record is at most 4 KiB and
commits once; an incomplete record commits nothing.

## Verdict record (R002, R003)

One record per verification pass, linked to the proposal's run record:
verifier id (one of the three named verifiers), verdict (passed,
rejected, undecided, timed out), the proposal's provenance pointer, and
— for the certificate verifier — the provider's receipt stored verbatim
(checker id, toolchain version, declaration, artifact digest, axioms,
has_sorry, verdict). At most 16 KiB. The verdict record is immutable: a
re-verification appends, never rewrites.

## Comparison record (R008)

One record per combinatorial run, holding both sides: the quantum
proposal (candidate cut or assignment, its cost, its quality) and the
classical baseline (its solution, its cost, its solve time), plus the
admission outcome. The record is the honesty mechanism: reading it alone
answers "what did the quantum run buy". At most 4 KiB.

## Estimate record (R007)

One record per chemistry workload run: the molecule descriptor pointer
(with its source provenance), the estimated ground-state energy, the
reference energy and method when the source carries one, the comparison
delta, and the exactness field (false unless R009 certifies). At most
8 KiB.

## Exactness certificate (R009)

Anchored on the run record's exactness field: the analytic evaluation
path, its proof obligations, and the certificate digest. A Lean
certificate verifies through the verdict record's receipt (R003). Only a
record with a complete certificate may create a hard constraint.
