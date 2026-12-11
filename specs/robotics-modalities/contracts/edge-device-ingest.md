# Contract — Edge device ingest at the store boundary

Provider: scion-sdk SCION-SOURCE-INGEST-R001
Provider: adb-manager CONN-ADB-MANAGER-R002
Consumer: medulla MEDULLA-ROBOTICS-MODALITIES-R009

The device side of a robot ingestion run is not medulla's: a device too
small to run the engine (an ESP32-class board, a phone acting as the
gateway) captures and batches its streams, and the gateway process runs
the source-adapter lifecycle the connector SDK governs (SCION-SOURCE-INGEST-R001:
stages, checkpoints, bounded pages, idempotent submission through the
generated `SourceIngest` client). When the gateway is a phone under the
device connector, the device identity and the transport ride the adb
surface (CONN-ADB-MANAGER-R002: the adb CLI is the only transport, every
call validated and bounded). The medulla side owns the store boundary:
admit each batch once, bind the device identity, dispatch the records
through the typed paths.

## Wire shape

A batch is a `Records` submission on the served `SourceIngest` surface
(the MEDULLA-UNIFIED-DATA-PLANE-R711 batch shape): a list of records,
each record carrying its topic, source time and payload reference, under
one batch digest — the SHA-256 of the canonical batch bytes. The batch
header carries the device identity (the device serial the gateway read
from its device surface) and the gateway's sequence number. A resend of
a batch whose digest the store has already admitted commits nothing new
and answers the same receipt; a resend whose digest matches but whose
content differs is a conflict, never an overwrite. The store's answer
carries the admission outcome and, when the device queue is full, the
backpressure signal the gateway reads to slow its capture.

## Refusal codes

Store side (consumer): `INGEST_BATCH_OVERSIZE` (a batch over 4 MiB or
500 records), `INGEST_DEVICE_UNKNOWN` (a batch whose device identity the
store does not know), `INGEST_RESEND_CONFLICT` (same digest, different
content), `INGEST_QUEUE_FULL` (the device queue holds 1000 batches; the
answer carries backpressure, not an unbounded accept). Device side
(providers): the adb transport refuses `ADB_NOT_FOUND`,
`DEVICE_NOT_FOUND` and `ADB_TIMEOUT` before any batch exists; the
source-adapter lifecycle refuses an over-ceiling page before submission.

## Authoritative types

The batch digest is SHA-256 of the canonical batch bytes (the Records
surface's existing rule — the contract adds no second digest). The device
identity is the device serial string from the device surface, bound once
per device in the store's device registry. The sequence number is the
gateway's monotonic counter per device; a gap marks a lost batch, and the
gateway resends from its checkpoint, never from memory.

## Test vectors

Planned (the implementation lane lands them with the rows):
`tests/test_robotics_edge_ingest.py::test_a_batch_is_admitted_once`,
`tests/test_robotics_edge_ingest.py::test_a_resend_with_the_same_digest_is_idempotent`,
`tests/test_robotics_edge_ingest.py::test_an_unknown_device_is_refused`,
`tests/test_robotics_edge_ingest.py::test_backpressure_signal_reaches_the_gateway`
(consumer side, bound to MEDULLA-ROBOTICS-MODALITIES-R009); the provider
sides keep their own bound tests (`tests/test_adb_cli.py::test_require_serial_refuses_an_unknown_serial`
on the adb-manager side). A shared fixture records one batch, one resend
and one conflict, and both repositories' tests read it.
