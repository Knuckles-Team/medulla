# Contract — Tensor inference endpoint

Provider: arbora ARBORA-CAPACITY-R757
Provider: scion-sdk SCION-CENTRALIZED-CAPABILITIES-R062
Consumer: medulla MEDULLA-MODEL-SERVING-R007

A model too large for the engine host runs on a remote tensor service. The
served door holds the endpoint in its model registry with its capacity
bounds (ARBORA-CAPACITY-R757); the connector SDK provides the client that
sends tensors and returns tensors under a deadline and a pinned artifact
digest (SCION-CENTRALIZED-CAPABILITIES-R062). The engine treats the
endpoint as a provider of the inference method, checks the input signature
before the call and the output signature and digest after it, and records
the run.

## Wire shape

Request: artifact digest, input tensors (name, element type, shape, bytes
or blob reference), a latency class, a deadline in milliseconds and an
idempotency key. Response: the artifact digest the endpoint actually ran,
output tensors in the same encoding, and the endpoint's own latency. A
tensor is the blob encoding of the tensor modality; the transport adds no
second tensor format.

## Refusal codes

Engine side (consumer): `INFER_ENDPOINT_DIGEST_MISMATCH`,
`INFER_ENDPOINT_UNREACHABLE`, `INFER_ENDPOINT_DEADLINE_EXCEEDED`,
`INFER_OUTPUT_SIGNATURE_MISMATCH`. Registry side (provider):
`MODEL_ENDPOINT_UNREGISTERED`, `MODEL_ENDPOINT_CAPACITY_EXCEEDED`.
Transport side (provider): `TENSOR_TRANSPORT_TLS_REFUSED`,
`TENSOR_PAYLOAD_TOO_LARGE`.

## Authoritative types

The tensor blob encoding is `Tensor::to_blob`
(`crates/medulla-tensor/src/blob.rs:21`). The registry entry is the entry
of the served door's model registry; the client is the tensor client of the
connector SDK. Credentials stay in the registry and the client and never
enter the artifact record or a log.

## Test vectors

Planned: `tests/test_model_endpoint_provider.py::test_an_endpoint_run_is_recorded_with_its_digest`
and `::test_a_digest_mismatch_is_refused` (consumer side, bound to
MEDULLA-MODEL-SERVING-R007); the provider sides keep their own bound tests. A shared
fixture records one tensor request, one response and one digest mismatch,
and all three repositories' tests read it.
