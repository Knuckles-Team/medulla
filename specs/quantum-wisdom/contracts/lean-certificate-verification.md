# Contract — Lean certificate verification

Provider: lean-mcp CONN-LEAN-MCP-R001
Consumer: medulla MEDULLA-QUANTUM-WISDOM-R003

A quantum result that claims more than sampling can carry — an exact
expectation, a certified ground-state bound — carries its proof as a
Lean certificate. Medulla owns no toolchain and adds no checker: the
certificate goes to the proof-checking surface the ecosystem already
runs, and the surface's receipt is the verdict's evidence. This contract
fixes what crosses the seam and what medulla records.

## Wire shape

The consumer sends one certificate: a Lean project, file or single
declaration, plus the declaration name to check. The provider answers
with its receipt: `checker_id`, `toolchain_version`, `declaration`,
`artifact_digest`, `axioms`, `has_sorry` and `verdict` (the fields of
CONN-LEAN-MCP-R001, unchanged). The consumer records the receipt with
the proposal's verdict record (MEDULLA-QUANTUM-WISDOM-R003) and admits
only a receipt whose `verdict` is clean, whose `has_sorry` is false and
whose `axioms` are all known to the consumer's axiom set. The consumer
never re-checks, never pins a toolchain of its own, and never reads the
provider's project tree.

## Refusal codes

Consumer side (medulla): `CERTIFICATE_CHECK_FAILED` (the provider's
verdict is not clean), `CERTIFICATE_SORRY_PRESENT` (the receipt carries
`has_sorry`), `CERTIFICATE_AXIOM_UNKNOWN` (the receipt names an axiom
outside the consumer's set). Provider side (lean-mcp): the check fails
on `sorry` by its own rule and answers through its typed surface; an
unreachable provider surfaces as a failed check, and the proposal stays
a proposal (the consumer's VERIFY_UNDECIDED path).

## Authoritative types

The receipt fields are authoritative from the provider: the consumer
stores them verbatim on the verdict record. The certificate is content
addressed by the provider's `artifact_digest`; the consumer compares
digests for equality only. The axiom set is the consumer's named
constant, versioned with the consumer — a provider update that adds an
axiom fails the check until the consumer's set lands.

## Test vectors

Planned (the implementation lane lands them with the rows):
`tests/test_quantum_lean.py::test_a_clean_certificate_is_admitted_with_its_receipt`,
`tests/test_quantum_lean.py::test_a_certificate_with_sorry_is_refused`,
`tests/test_quantum_lean.py::test_an_unknown_axiom_is_refused`,
`tests/test_quantum_lean.py::test_a_failed_check_leaves_the_proposal_a_proposal`
(consumer side, bound to MEDULLA-QUANTUM-WISDOM-R003). The shared
fixture is one small Lean file with one clean theorem, one `sorry` and
one unknown axiom; the consumer test runs all three through a stub of
the provider surface and asserts the receipt recorded with each verdict.
The provider keeps its own bound tests; this contract adds no test to
it.
