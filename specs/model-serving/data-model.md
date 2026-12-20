# MEDULLA-MODEL-SERVING — Data model

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).
This family adds no store; the model below is the shape of the facts the
existing stores hold.

## Vocabulary (data-platform extension)

- `ModelArtifact` (the existing class of `dataplatform-v1.ttl`, reached from a model version by `hasModelArtifact`, extended with these properties) —
  version, format, weight files (blob address and SHA-256 each), input and
  output signatures, preprocessing declaration, output semantics,
  allowed precisions, execution class, terms flag, training manifest
  reference, lifecycle state.
- `TensorSignature` — name, element type, shape with a symbolic batch
  axis, and for an output its semantic (token grid, pooled vector,
  prediction head).
- `InferenceRun` — artifact digest, input digests, output digests,
  device, precision, kernel path, latency, cached flag, endpoint when
  remote, refusal code when refused.

## Artifact lifecycle

States: `Registered`, `Verified`, `Active`, `Deprecated`, `Revoked`.
Events and legal edges: `verify` (Registered to Verified, only when every
weight digest matches), `activate` (Verified to Active), `deprecate`
(Active to Deprecated), `revoke` (Registered, Verified, Active or
Deprecated to Revoked). `Revoked` is terminal. One function decides every
edge; any other pair is refused `TRANSITION_REFUSED` (MEDULLA-MODEL-SERVING-R001 holds the seven edges M01 to M07).

## Weights and outputs

Weights are content-addressed blobs in the served blob store. Outputs are
tensors of the tensor modality; a large output returns by blob reference.
