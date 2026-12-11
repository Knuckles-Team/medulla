# Contract — Molecule sources for the chemistry workload

Provider: scion-sdk SCION-SOURCE-INGEST-R001
Consumer: medulla MEDULLA-QUANTUM-WISDOM-R007

The chemistry workload estimates ground-state energies for small
molecules, and the molecules come from data, not from hand-typed
inputs: a molecule descriptor (atoms, bonds, charge, multiplicity and
the reference energy where one exists) is sourced through the certified
source-ingest path the connector SDK governs — the runner discovers,
extracts a bounded page and submits it through the generated
`SourceIngest` client, with the checkpoint and the idempotent-resend rule
of SCION-SOURCE-INGEST-R001. The direction names a periodic-table
connector as the intended source; that repo does not exist yet
(research.md, Gap sweep), so this contract binds the lifecycle the
descriptor rides until an owner repo exists.

## Wire shape

A molecule descriptor is one record in a source batch: a stable source
id, the descriptor payload (atoms with elements and coordinates, bonds,
charge, multiplicity, and a reference-energy block when the source
carries one), and the source revision it was read at. The runner submits
the batch through the `SourceIngest` client; medulla admits it through
the Records surface, stores the descriptor as a chemistry fact beside
its source provenance, and the workload reads admitted descriptors only.
A resend of the same batch is idempotent by the existing digest rule; a
descriptor whose payload is not chemistry data is refused at admission
(CHEM_DESCRIPTOR_INVALID on the workload side when it reaches it).

## Refusal codes

Consumer side (medulla): `CHEM_DESCRIPTOR_INVALID` (the payload is not
a molecule descriptor), `CHEM_REFERENCE_MISSING` (the workload targets a
molecule whose reference energy the source does not carry),
`CHEM_MOLECULE_OVER_CEILING` (the molecule exceeds the simulator
ceiling). Provider side (the runner): the source-adapter lifecycle
quarantines an incompatible schema change without advancing the
checkpoint, and a failed provider page never implies deletion — the
existing rules of SCION-SOURCE-INGEST-R001.

## Authoritative types

The descriptor payload is frozen chemistry data: element symbols,
coordinates in angstrom, bond orders, integer charge, integer
multiplicity, and an optional reference-energy block (value in hartree,
method, source). The consumer stores the payload verbatim with its
source provenance and never edits it; the workload treats the reference
block as authoritative for the comparison it records. Source revisions
are opaque strings compared for equality only.

## Test vectors

Planned (the implementation lane lands them with the rows):
`tests/test_quantum_chemistry.py::test_a_small_molecule_estimate_is_recorded_with_its_comparison`,
`tests/test_quantum_chemistry.py::test_a_missing_reference_refuses`,
`tests/test_quantum_chemistry.py::test_an_over_ceiling_molecule_refuses`,
`tests/test_quantum_chemistry.py::test_a_malformed_descriptor_refuses`
(consumer side, bound to MEDULLA-QUANTUM-WISDOM-R007). The shared
fixture is two small molecules — one with a reference energy, one
without — served as source batches; the consumer test asserts the
estimate-with-comparison for the first and the refusal for the second.
The provider keeps its own bound tests; this contract adds no test to
it.
