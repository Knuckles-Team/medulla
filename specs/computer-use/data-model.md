# MEDULLA-COMPUTER-USE — Data model

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

The family adds four record classes to the ontology module `crates/medulla-core/ontology/computer-use-v1.ttl` (new), with their shapes in `crates/medulla-core/ontology/computer-use-v1.shapes.ttl` (new). The classes join the sealed class registry `SEALED_RECORD_CLASSES` (`crates/medulla-mutation-types/src/sealed_record.rs:68`), so every recorded entry is create-only under the guard of `MEDULLA-DURABLE-KERNEL-R057`.

- `:Observation` — one observation of a computer-use session: the state id the observation returned, the session id, the sequence number, the target class and the provenance of the caller (`MEDULLA-COMPUTER-USE-R001.5`).
- `:Action` — one action of a session: the state id it was based on, the approval marker as the surface declared it, the outcome, the session id, the sequence number and the provenance (`MEDULLA-COMPUTER-USE-R001.6`).
- `:Approval` — one approval decision as the owning approval state machine emitted it: the approval id, the decision, the gated action, the session id, the sequence number and the provenance (`MEDULLA-COMPUTER-USE-R001.7`).
- `:ComputerUseSessionEvent` — one event of a session: the event (`opened`, `consent`, `take_over`, `hand_back`, `ended`, `refused`), the session id, the sequence number, the `host_id`, the requester, the purpose, the scope, the target class, the consent answer, the provider and the end reason (`MEDULLA-COMPUTER-USE-R001.10`).

Bounded fields replace content: an observation carries `payload_bytes` and `payload_sha256`; an action carries `operation` and `arguments_sha256`. No class has a field for screen text, typed text, an image or a window title. The session machine itself is owned by `SCION-COMPUTER-USE-R001.2`; these entries are its history and no second machine.

The entry envelope is bounded at 64 KiB per entry, the Fixed preimage bound of `MEDULLA-DURABLE-KERNEL-R039.3`; the sequence number is fresh per session and an identical repeat is a dedup. No table and no second store exists: the classes are graph records of the one fact store (constitution R-I), and the query path answers over them without a second read path (`MEDULLA-COMPUTER-USE-R001.8`).
