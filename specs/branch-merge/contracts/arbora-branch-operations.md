# Seam: served branch operations

Provider: medulla MEDULLA-BRANCH-MERGE-R001
Consumer: arbora ARBORA-OPS-R006

## Wire shape

Arbora forwards `CreateBranch`, `BranchWrite`, `BranchMerge`, `BranchDiff` and `BranchReadAt` to the engine with the verified principal and tenant. Each method carries `tenant` and `graph`. Medulla checks `tenant` against the verified tenant and never reads a principal from the request body. The caller needs the read right to `graph` for `BranchDiff` and `BranchReadAt`, and the write right for the other three. Without it the answer is `ACCESS_DENIED`, also for a graph that does not exist (MEDULLA-IDENTITY-R779.3). A branch-scoped mutation is sent as `BranchWrite { tenant, graph, branch, mutation }`; a mutation that names no branch is a plain write to `main`.

## Refusal codes

`BRANCH_NAME_INVALID`, `BRANCH_EXISTS`, `BRANCH_NAME_RESERVED`, `BRANCH_TENANT_DENIED`, `BRANCH_BASE_UNKNOWN`, `BRANCH_UNKNOWN`, `BRANCH_DELETED`, `BRANCH_NO_COMMON_ANCESTOR`, `BRANCH_VERSION_NOT_ON_CHAIN`, `BRANCH_WRITE_INVALID`, `BRANCH_PAYLOAD_UNREPLAYABLE`, `MERGE_ADOPTION_INVALID`, `MERGE_TARGET_STALE`, `MERGE_ACTOR_UNKNOWN`, `LANDING_GATE_BLOCKED`, `SOURCE_CONFLICT`, `MERGE_BLOB_UNREADABLE`. The conflict codes are in `MEDULLA-DECISION-ENGINE-R828`.

## Authoritative types

The request and result types in `crates/medulla-protocol-types/src/protocol/method/method_11.rs` and `crates/medulla-mutation-types/src/branch.rs`.

## Test vectors

`tests/test_branch_create.py` and `tests/test_branch_merge_publish.py` hold the served vectors that both sides test against.
