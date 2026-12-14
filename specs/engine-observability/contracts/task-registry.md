# Seam contract: task registry

Governing spec: [spec.md](../spec.md).

Provider: medulla MEDULLA-OBSERVE-R003
Consumer: medulla MEDULLA-SCM-R015.6

## Provider

Repository: medulla. Rows: `MEDULLA-OBSERVE-R003`, `MEDULLA-OBSERVE-R003.1`, `MEDULLA-OBSERVE-R003.2`, `MEDULLA-OBSERVE-R004.1` for the state machine, `MEDULLA-OBSERVE-R005.2` for the stall watchdog and `MEDULLA-OBSERVE-R006.1` for the served `tasks` section.

## Consumer

Source-change gate runs (`MEDULLA-SCM-R015.6`) register as tasks through `MEDULLA-OBSERVE-R003`; any later long-running job binds the same way. The clustering kernel's training progress binds through its own seam, `specs/clustering-kernel/contracts/progress-sink.md`.

A consumer owns a long-running job and wants it visible, supervised and explained. It adds a row in its own spec that names `MEDULLA-OBSERVE-R003` in `Depends-on`. It binds the job to the registry through the API below and adds no state machine of its own for the same facts.

## API

| Item | Shape | Rule |
|---|---|---|
| Register and run | `medulla_observe::spawn::spawn(TaskSpec { name, owner, kind }, future)` | Registers, runs the future inside the span current at the call, finishes the handle with the future's outcome (`IntoOutcome`, with `FailureCode` for an error), and records the spawning request as `origin_request` (`SpawnContext::capture`, `TaskHandle::set_origin_request`) |
| Wait without stalling | `spawn::idle(duration)`, `spawn::heartbeat()`, `TaskHandle::heartbeat()`, `TaskHandle::heartbeat_at(now_unix_ms)` | A waiting loop reports a heartbeat before each half-threshold slice. Heartbeats move the measured age only; they do not move the cursor or units. |
| Register only | `TaskRegistry::register(TaskSpec) -> TaskHandle` | `TaskSpec` names the job and its `TaskKind` (`Materialization`, `Index`, `Migration`, `Maintenance`, `Projection`, `Replication`, `Listener` or `External`). For a job the consumer spawns itself; the process-wide registry is `medulla_observe::global()` |
| Report progress | `TaskHandle::progress(cursor, units_done)` | Call at least once per pass or per unit of work; records the caller location. `TaskHandle::reporter` returns a cloneable `TaskProgress` for the same call from another thread |
| Report from inside a job | `spawn::progress(cursor, units_done)` | Reaches the current job without its handle; `spawn::current_reporter()` returns a `TaskProgress` a blocking thread can use, and `spawn::current_task_name()` names the job |
| Finish | `TaskHandle::finish(Outcome)` | `Outcome` is `Completed`, `Failed(code)` or `Cancelled` |
| Cursor | `ProgressCursor::{Keyset, Counter(u64), Opaque(String)}` | `Opaque` holds at most 256 bytes and never a payload or a secret; `ProgressCursor::opaque` cuts at a character boundary |
| Read | `TaskRegistry::get`, `all`, `live`, `sequence` and `TaskHandle::row` return `TaskRow`; `file_line` renders a recorded location | A row holds name, owner, kind, state, cursor, units, last-progress time and location, and the origin request |
| Guard a loop | `ProgressGuard::new(name)` or `with_limit`, then `check(&cursor)` | After `observe.progress_idle_limit` equal cursors in a row `check` returns `NoProgress` naming the loop and its `file:line`; `set_progress_idle_limit` and `progress_idle_limit` read and set the limit |
| Capacity | `TaskRegistry::set_capacity`, `dropped_total` | A job that does not fit still runs unlisted and is counted |
| Supervise | `TaskRegistry::detect_stalls(now, stall_after_ms)` | The stall watchdog's scan; the clock is an argument |

A training run reports `Counter(step)` as the cursor and its step count as units. The task name is `train:<run id>`. The owner is `clustering`.

## Behavior the consumer receives

- State: Registered, Running, Progressing, Stalled, then Completed, Failed or Cancelled (`TaskMachine`, edges T01 to T17).
- A task with no progress for `observe.task_stall_after_ms` becomes Stalled and logs its registration and last-progress location at ERROR.
- A dropped handle records `Failed(TASK_DROPPED)`. A panic records `Failed(TASK_PANICKED)`.
- `Introspect tasks` lists the task. The `TaskDump` profile includes it.

## Wire shape

The registry has no wire shape of its own. A registered task is read through the served `Introspect` section `tasks` (`MEDULLA-OBSERVE-R006.1`). Each row holds name, owner, kind, state, cursor, units done, last-progress time and location, and the origin request.

## Refusal codes

`NO_PROGRESS` (a guarded loop of the task made no progress), `TRANSITION_REFUSED` (an event the `TaskMachine` does not accept). A failed task records its typed code in `Failed(code)`.

## Authoritative types

- `TaskSpec`, `TaskKind`, `ProgressCursor`, `Outcome`, `TaskRow`, `TaskRegistry`, `TaskHandle` and `TaskProgress` in `crates/medulla-observe/src/registry/tasks.rs`.
- `TaskState` and `TaskFailure` of the `TaskMachine` in `crates/medulla-observe/src/machine/task.rs`.
- `spawn`, `idle`, `heartbeat` and `SpawnContext` in `crates/medulla-observe/src/spawn.rs`; `ProgressGuard` in `crates/medulla-observe/src/progress.rs`.

## Test vectors

| Input | Result |
|---|---|
| A job registers, reports progress, then finishes or drops its handle | The row records Registered, Running, Progressing, then Completed or `Failed(TASK_DROPPED)` (`crates/medulla-observe/tests/task_registry.rs::register_progress_finish_and_drop_record_states`) |
| A full registry or a held name | The job still runs, unlisted, and the drop is counted (`crates/medulla-observe/tests/task_registry.rs::a_full_registry_and_a_held_name_still_run_the_job_and_count_the_drop`) |
| A name or an opaque cursor over its bound | Cut at the bound (`crates/medulla-observe/tests/task_registry.rs::names_and_opaque_cursors_are_bounded`) |
| A spawned job that panics | The panic is recorded with its location as `Failed(TASK_PANICKED)` (`crates/medulla-observe/tests/spawn.rs::spawn_registers_and_panic_is_recorded_with_location`) |
| A job idle past `observe.task_stall_after_ms` | The row is Stalled and recovers on progress (`crates/medulla-observe/tests/watchdog.rs::idle_task_goes_stalled_and_recovers_on_progress`) |
| Equal cursors up to the idle limit | `check` fails with the loop name and its location (`crates/medulla-observe/tests/progress.rs::equal_cursors_fail_with_name_and_location`) |

## Version and compatibility

The API is internal to the workspace. A change to a signature updates every consumer in the same change (hard cutover).
