# Exit-code table (MEDULLA-CONTRACT-R057)

## Provider and consumer

Provider: medulla MEDULLA-CONTRACT-R057
Consumer: medulla MEDULLA-DURABLE-KERNEL-R882.1
Consumer: medulla MEDULLA-DURABLE-KERNEL-R884.1

## Wire shape

None. An exit code is the status of a process and is not a served method, request field or serde name. The table covers the server process; the offline store-upgrade command keeps its own codes, which are listed after it. Code 75 is withdrawn: the saga runner never exits on a saga budget or count (`MEDULLA-DURABLE-KERNEL-R068.2`), so no code is reserved for it.

| Code | Name | Declared by | Meaning |
|---|---|---|---|
| 0 | none | the process | the server stopped after a graceful shutdown |
| 1 | none | the process | the server failed to start or stopped on an error other than the rows below |
| 2 | `CERTIFICATION_POSTURE_REQUIRED` | `MEDULLA-DURABLE-KERNEL-R882.1` | the server refused to start because the certification posture the deployment demands is not met |
| 74 | `EXIT_STORAGE_FAULT` | `MEDULLA-DURABLE-KERNEL-R884.1` | the server stopped on an injected or real storage input or output fault |

The offline store-upgrade command (`crates/medulla-persistence-ops/src/store_upgrade/report.rs`) has two sets of codes. `inspect` exits 0 for ready (`EXIT_NOTHING_TO_DO`), 3 for ready without a way back to the earlier release (`EXIT_NO_WAY_BACK`) and 1 for refused (`EXIT_FAILED`). `apply` exits 0 for done or nothing to do (`EXIT_NOTHING_TO_DO`), 1 for a refusal or failed upgrade (`EXIT_FAILED`), 20 for a blocked store (`EXIT_BLOCKED`) and 30 for an undetermined store (`EXIT_UNDETERMINED`).

## Refusal codes

| Code | Row | Declared in |
|---|---|---|
| `CERTIFICATION_POSTURE_REQUIRED` | MEDULLA-DURABLE-KERNEL-R882.1 | the row of that spec |
| `EXIT_STORAGE_FAULT` | MEDULLA-DURABLE-KERNEL-R884.1 | the row of that spec |

## Authoritative types

The constants `EXIT_NOTHING_TO_DO`, `EXIT_FAILED`, `EXIT_NO_WAY_BACK`, `EXIT_BLOCKED` and `EXIT_UNDETERMINED` in `store_upgrade/report.rs` are authoritative for the store-upgrade command; the server table above is authoritative for the server process, and each new code is declared by the row in its Declared by column.

## Test vectors

| Case | Input | Result |
|---|---|---|
| posture unmet | start with the posture demand and no certification | exit 2 |
| storage fault | start with an injected storage fault action `IoError` | exit 74 |
| withdrawn code | search the table for 75 | not present |
