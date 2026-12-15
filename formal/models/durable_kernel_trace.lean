import models.durable_kernel_consensus
import models.durable_kernel_commit
import models.durable_kernel_writes

/-!
# Trace validation — MEDULLA-FORMAL-VERIFICATION-R001.4 (bound to
# MEDULLA-DURABLE-KERNEL-R881.1–R881.7)

**What this file is.** The bridge between the kernel's recorded traces and the
three protocol models. A recorded trace is a list of protocol events; the
kernel's trace ring (the raft rows R013/R014 own the election, replication,
commit, apply and configuration-change order) records exactly the events the
step rules mirror. This file:

* encodes each model's rules as trace events (`TraceEvent` for the consensus
  model, `CrossShardEvent` for the cross-shard commit model, `WriteEvent` for
  the version-checked writers model);
* defines the replay functions `replayTrace`, `replayXTrace`, `replayWTrace`
  — a replay folds the rules over the events; an event whose guards fail is
  not a step, so the replay answers `none` and the trace is REFUSED;
* proves every replayable trace lands in a state the inductive invariant
  covers: `replayTrace_stepStar` ties a replay to `StepStar initialCluster`,
  so `replayTrace_inv` gives `Inv` at the end of the trace, and the
  `trace_validates_*` projections apply each row's theorem to the replayed
  state. That is R001.4: the recorded traces validate against the model;
* carries the planted refusals the bound tests of R881.1–.7 check against:
  a two-leader trace, a divergent-log trace, a lost-commit trace, a
  divergent-apply trace, an unsafe membership-change trace, a half-commit
  trace, and a non-serializable commit order are each refused or refuted by
  the model, with the refusal proved here (`rfl` over the finite rules).

A trace the kernel could actually record replays through the step relation
without getting stuck; a trace the model refuses is a trace the kernel cannot
record — that is the validation.

**Recorded deviations.**

* The event alphabet is the nine consensus rules, the four cross-shard rules
  and the two writer rules — one event per rule, guards folded into the rule
  as in the models. A real kernel trace carries more fields (timestamps,
  node ids beyond the certified three, command payloads); the projection to
  the model's event alphabet drops exactly those, which no safety theorem
  reads.
* Replay is total on the event alphabet: `replayTrace` answers `none` at the
  first event whose guards fail. A kernel trace ring never contains such an
  event (the kernel does not record a transition it refused); the refusal is
  the model's side of the validation.
* Core-only Lean 4 (pinned `leanprover/lean4:v4.37.0-rc2`, no Mathlib):
  only `rfl`, `omega`, case analysis, or `decide` over finite data. No
  `sorry`, no `admit`, no `native_decide`, no `axiom`.
-/

namespace Medulla.DurableKernel.Trace

open Medulla.DurableKernel.Consensus
open Medulla.DurableKernel.Commit
open Medulla.DurableKernel.Writes

/-! ## The consensus trace alphabet: one event per kernel rule -/

/-- A recorded consensus event: one per rule of the consensus model's step
relation. The kernel's trace ring records the election order (R013), the
replication order, the commit order, the apply order and the
configuration-change order — exactly these events. -/
inductive TraceEvent where
  | startElection (n : Node)
  | grantVote (v n : Node) (t : Nat)
  | becomeLeader (n : Node) (t : Nat)
  | appendLeader (n : Node) (cmd : Cmd) (idx : Nat)
  | replicate (s t : Node)
  | ackCommit (n : Node) (idx : Nat)
  | applyCommitted (n : Node)
  | shrinkBegin (v : Node)
  | shrinkAdvance (ev : ShrinkEvent)

/-- The replay of one event: the rule's guarded transition. An event whose
guards fail yields `none` — the kernel cannot have recorded it. -/
def replayConsensusEvent (c : Cluster) (ev : TraceEvent) : Option Cluster :=
  match ev with
  | TraceEvent.startElection n => some (startElection c n)
  | TraceEvent.grantVote v n t => grantVote c v n t
  | TraceEvent.becomeLeader n t => becomeLeader c n t
  | TraceEvent.appendLeader n cmd idx => appendLeader c n cmd idx
  | TraceEvent.replicate s t => replicate c s t
  | TraceEvent.ackCommit n idx => ackCommit c n idx
  | TraceEvent.applyCommitted n => applyCommitted c n
  | TraceEvent.shrinkBegin v => shrinkBegin c v
  | TraceEvent.shrinkAdvance ev => shrinkAdvance c ev

/-- Replay a whole trace: fold the rules over the events from the start
state. The first refused event stops the replay with `none`. -/
def replayConsensusFrom (c0 : Cluster) : List TraceEvent → Option Cluster
  | [] => some c0
  | ev :: rest =>
    (replayConsensusEvent c0 ev).bind (fun c1 => replayConsensusFrom c1 rest)

/-- The replay of a recorded trace from the initial cluster. -/
def replayTrace : List TraceEvent → Option Cluster :=
  replayConsensusFrom initialCluster

/-! ## Replay validates against the step relation -/

/-- **Every replayed event is a step.** The replay only fires rules, and
every rule of the models is a constructor of the step relation. -/
theorem replayConsensusEvent_step (c : Cluster) (ev : TraceEvent) (c' : Cluster)
    (h : replayConsensusEvent c ev = some c') : Step c c' := by
  cases ev with
  | startElection n =>
    have hc : startElection c n = c' := Option.some.inj h
    rw [← hc]
    exact Step.startElection c n
  | grantVote v n t => exact Step.grantVote c v n t c' h
  | becomeLeader n t => exact Step.becomeLeader c n t c' h
  | appendLeader n cmd idx => exact Step.appendLeader c n cmd idx c' h
  | replicate s t => exact Step.replicate c s t c' h
  | ackCommit n idx => exact Step.ackCommit c n idx c' h
  | applyCommitted n => exact Step.applyCommitted c n c' h
  | shrinkBegin v => exact Step.shrinkBegin c v c' h
  | shrinkAdvance ev => exact Step.shrinkAdvance c ev c' h

/-- **A replay is a step chain from its start state.** Every admitted event
of the trace is a step, and the replay chains them. -/
theorem replayConsensusFrom_stepStar :
    ∀ (c0 : Cluster) (tr : List TraceEvent) {c : Cluster},
      replayConsensusFrom c0 tr = some c → StepStar c0 c := by
  intro c0 tr
  induction tr generalizing c0 with
  | nil =>
    intro c h
    have hc : c0 = c := Option.some.inj h
    rw [hc]
    exact StepStar.refl c
  | cons ev rest ih =>
    intro c h
    have hstep : replayConsensusFrom c0 (ev :: rest) =
        (replayConsensusEvent c0 ev).bind (fun c1 => replayConsensusFrom c1 rest) := by
      rfl
    rw [hstep] at h
    generalize hE : replayConsensusEvent c0 ev = ejo at h
    cases ejo with
    | none =>
      have h0 : (none : Option Cluster).bind
          (fun c1 => replayConsensusFrom c1 rest) = none := by rfl
      rw [h0] at h
      cases h
    | some c1 =>
      exact StepStar.tail (replayConsensusEvent_step c0 ev c1 hE) (ih c1 h)

/-- **A replayed trace is a reachable history.** -/
theorem replayTrace_stepStar (tr : List TraceEvent) {c : Cluster}
    (h : replayTrace tr = some c) : StepStar initialCluster c :=
  replayConsensusFrom_stepStar initialCluster tr h

/-- **R001.4 — the recorded trace validates.** The end state of every
replayable trace satisfies the inductive invariant: the trace is validated
against the model by the same invariant that proves the five theorems. -/
theorem replayTrace_inv (tr : List TraceEvent) {c : Cluster}
    (h : replayTrace tr = some c) : Inv c :=
  stepStar_induction (P := Inv) inv_preserved (replayTrace_stepStar tr h)
    inv_initial

/-! ## The per-row validations on a replayed trace -/

/-- **R881.1 on a trace.** Two leaders in one term are impossible along any
replayable history. -/
theorem trace_validates_election_safety (tr : List TraceEvent) {c : Cluster}
    (h : replayTrace tr = some c) :
    ∀ n m t, (c.nodes n).leader = some t → (c.nodes m).leader = some t →
      n = m :=
  dk_election_safety c (replayTrace_stepStar tr h)

/-- **R881.2 on a trace.** Two nodes believing themselves leader of the same
term are the same node, and their logs agree up to the commit index. -/
theorem trace_validates_log_matching (tr : List TraceEvent) {c : Cluster}
    (h : replayTrace tr = some c) (n m : Node) (t : Nat)
    (hn : (c.nodes n).leader = some t) (hm : (c.nodes m).leader = some t) :
    n = m ∧
      (c.nodes n).log.take
        (min (c.nodes n).commitIndex (c.nodes m).commitIndex) =
        (c.nodes m).log.take
          (min (c.nodes n).commitIndex (c.nodes m).commitIndex) :=
  dk_log_matching c (replayTrace_stepStar tr h) n m t hn hm

/-- **R881.3 (first half) on a trace.** Every committed entry is in the
leader's log: the committed prefix is the acknowledged prefix. -/
theorem trace_validates_committed_in_log (tr : List TraceEvent) {c : Cluster}
    (h : replayTrace tr = some c) (n : Node) :
    (c.nodes n).log.take (c.nodes n).commitIndex =
      c.acked.take (c.nodes n).commitIndex :=
  dk_committed_in_log c (replayTrace_stepStar tr h) n

/-- **R881.3 (second half) on a trace.** No acknowledged commit is ever lost
along any step chain — elections included. -/
theorem trace_validates_leader_completeness (tr : List TraceEvent)
    {c d : Cluster} (_h : replayTrace tr = some c) (hcd : StepStar c d) :
    c.acked = d.acked.take c.acked.length :=
  dk_leader_completeness c d hcd

/-- **R881.4 on a trace.** The applied state machine is a deterministic
function of the committed log along any replayable history. -/
theorem trace_validates_state_machine_safety (tr : List TraceEvent)
    {c : Cluster} (h : replayTrace tr = some c) :
    ∀ n m, (c.nodes n).applyIndex = (c.nodes m).applyIndex →
      (c.nodes n).applied = (c.nodes m).applied :=
  dk_state_machine_safety c (replayTrace_stepStar tr h)

/-- **R881.5 on a trace.** A membership change neither produces two leaders
nor loses a committed entry. -/
theorem trace_validates_membership_change (tr : List TraceEvent)
    {c d : Cluster} (h : replayTrace tr = some c) (hcd : StepStar c d) :
    (∀ n m t, (d.nodes n).leader = some t → (d.nodes m).leader = some t →
        n = m) ∧
      c.acked = d.acked.take c.acked.length :=
  dk_membership_change_preserves_safety c d (replayTrace_stepStar tr h) hcd

/-! ## The cross-shard trace alphabet -/

/-- A recorded cross-shard commit event: one per rule of the commit model's
step relation. -/
inductive CrossShardEvent where
  | prepare (p : Participant)
  | decide
  | apply
  | recover

/-- The replay of one cross-shard event. -/
def replayXEvent (s : XState) (ev : CrossShardEvent) : Option XState :=
  match ev with
  | CrossShardEvent.prepare p => xprepare s p
  | CrossShardEvent.decide => xdecide s
  | CrossShardEvent.apply => xapply s
  | CrossShardEvent.recover => xrecover s

/-- Replay a whole cross-shard trace. -/
def replayXFrom (s0 : XState) : List CrossShardEvent → Option XState
  | [] => some s0
  | ev :: rest =>
    (replayXEvent s0 ev).bind (fun s1 => replayXFrom s1 rest)

/-- The replay of a recorded cross-shard trace from the initial state of the
given environment oracle. -/
def replayXTrace (env : Participant → Bool) : List CrossShardEvent →
    Option XState :=
  replayXFrom (xinitial env)

/-- Every replayed cross-shard event is a step. -/
theorem replayXEvent_step (s : XState) (ev : CrossShardEvent) (s' : XState)
    (h : replayXEvent s ev = some s') : XStep s s' := by
  cases ev with
  | prepare p => exact XStep.prepare s p s' h
  | decide => exact XStep.decide s s' h
  | apply => exact XStep.apply s s' h
  | recover => exact XStep.recover s s' h

/-- A replayed cross-shard trace is a step chain. -/
theorem replayXFrom_stepStar :
    ∀ (s0 : XState) (tr : List CrossShardEvent) {s : XState},
      replayXFrom s0 tr = some s → XStepStar s0 s := by
  intro s0 tr
  induction tr generalizing s0 with
  | nil =>
    intro s h
    have hc : s0 = s := Option.some.inj h
    rw [hc]
    exact XStepStar.refl s
  | cons ev rest ih =>
    intro s h
    have hstep : replayXFrom s0 (ev :: rest) =
        (replayXEvent s0 ev).bind (fun s1 => replayXFrom s1 rest) := by
      rfl
    rw [hstep] at h
    generalize hE : replayXEvent s0 ev = ejo at h
    cases ejo with
    | none =>
      have h0 : (none : Option XState).bind
          (fun s1 => replayXFrom s1 rest) = none := by rfl
      rw [h0] at h
      cases h
    | some s1 =>
      exact XStepStar.tail (replayXEvent_step s0 ev s1 hE) (ih s1 h)

/-- A replayed cross-shard trace is reachable. -/
theorem replayXTrace_stepStar (env : Participant → Bool)
    (tr : List CrossShardEvent) {s : XState}
    (h : replayXTrace env tr = some s) : XStepStar (xinitial env) s :=
  replayXFrom_stepStar (xinitial env) tr h

/-- **R001.4 / R881.6 on a trace.** The end state of every replayable
cross-shard trace satisfies the atomicity invariant. -/
theorem replayXTrace_inv (env : Participant → Bool)
    (tr : List CrossShardEvent) {s : XState}
    (h : replayXTrace env tr = some s) : XInv s :=
  xstepStar_induction (P := XInv) xinv_preserved
    (replayXTrace_stepStar env tr h) (xinv_initial env)

/-- **R881.6 on a trace.** A cross-shard transaction commits on every
writing shard or on none, along any replayable history. -/
theorem trace_validates_atomic_commit (env : Participant → Bool)
    (tr : List CrossShardEvent) {s : XState}
    (h : replayXTrace env tr = some s) :
    (∀ p : Participant, s.applied p = true) ∨
      (∀ p : Participant, s.applied p = false) :=
  dk_cross_shard_atomic_commit env s (replayXTrace_stepStar env tr h)

/-! ## The writer trace alphabet -/

/-- A recorded version-checked-writer event: one per rule of the writers
model's step relation. -/
inductive WriteEvent where
  | commit (w : Writer) (expected : Nat) (p : Payload)
  | resolve (w : Writer) (expected : Nat) (p : Payload) (strategy : Strategy)

/-- The replay of one writer event. -/
def replayWEvent (s : WState) (ev : WriteEvent) : Option WState :=
  match ev with
  | WriteEvent.commit w expected p => wcommit s w expected p
  | WriteEvent.resolve w expected p strategy =>
    wresolve s w expected p strategy

/-- Replay a whole writer trace. -/
def replayWFrom (s0 : WState) : List WriteEvent → Option WState
  | [] => some s0
  | ev :: rest =>
    (replayWEvent s0 ev).bind (fun s1 => replayWFrom s1 rest)

/-- The replay of a recorded writer trace from the initial store. -/
def replayWTrace (v0 : Nat) (content0 : Writer → Payload) :
    List WriteEvent → Option WState :=
  replayWFrom (winitial v0 content0)

/-- Every replayed writer event is a step. -/
theorem replayWEvent_step (s : WState) (ev : WriteEvent) (s' : WState)
    (h : replayWEvent s ev = some s') : WStep s s' := by
  cases ev with
  | commit w expected p => exact WStep.commit s w expected p s' h
  | resolve w expected p strategy => exact WStep.resolve s w expected p strategy s' h

/-- A replayed writer trace is a step chain. -/
theorem replayWFrom_stepStar :
    ∀ (s0 : WState) (tr : List WriteEvent) {s : WState},
      replayWFrom s0 tr = some s → WStepStar s0 s := by
  intro s0 tr
  induction tr generalizing s0 with
  | nil =>
    intro s h
    have hc : s0 = s := Option.some.inj h
    rw [hc]
    exact WStepStar.refl s
  | cons ev rest ih =>
    intro s h
    have hstep : replayWFrom s0 (ev :: rest) =
        (replayWEvent s0 ev).bind (fun s1 => replayWFrom s1 rest) := by
      rfl
    rw [hstep] at h
    generalize hE : replayWEvent s0 ev = ejo at h
    cases ejo with
    | none =>
      have h0 : (none : Option WState).bind
          (fun s1 => replayWFrom s1 rest) = none := by rfl
      rw [h0] at h
      cases h
    | some s1 =>
      exact WStepStar.tail (replayWEvent_step s0 ev s1 hE) (ih s1 h)

/-- A replayed writer trace is reachable. -/
theorem replayWTrace_stepStar (v0 : Nat) (content0 : Writer → Payload)
    (tr : List WriteEvent) {s : WState}
    (h : replayWTrace v0 content0 tr = some s) :
    WStepStar (winitial v0 content0) s :=
  replayWFrom_stepStar (winitial v0 content0) tr h

/-- **R001.4 / R881.7 on a trace.** The end state of every replayable writer
trace satisfies the serializability invariant. -/
theorem replayWTrace_inv (v0 : Nat) (content0 : Writer → Payload)
    (tr : List WriteEvent) {s : WState}
    (h : replayWTrace v0 content0 tr = some s) : WInv s :=
  wstepStar_induction (P := WInv) winv_preserved
    (replayWTrace_stepStar v0 content0 tr h) (winv_initial v0 content0)

/-- **R881.7 on a trace.** The commits of version-checked concurrent writers
are serializable along any replayable history: the serial order is the ledger
order, consistent with every writer's stated version. -/
theorem trace_validates_serializability (v0 : Nat) (content0 : Writer → Payload)
    (tr : List WriteEvent) {s : WState}
    (h : replayWTrace v0 content0 tr = some s) :
    s.version = s.v0 + s.committed.length ∧
      ∀ i r, s.committed[i]? = some r → r.expected = s.v0 + i :=
  dk_version_checked_writers_are_serializable v0 content0 s
    (replayWTrace_stepStar v0 content0 tr h)

/-! ## The planted traces the bound tests refuse

Each refusal is the model's answer to the trace the row's bound test plants:
the guards of the step relation refuse the event, the replay answers `none`,
and the theorem below (pure computation over the finite rules) is the
`FORMAL_CHECK_FAILED` the test expects. -/

/-- A legal election trace: n1 starts an election for term 1, n2 and n3 vote
for it, n1 becomes leader. -/
def electionTrace : List TraceEvent :=
  [TraceEvent.startElection Node.n1,
    TraceEvent.grantVote Node.n2 Node.n1 1,
    TraceEvent.grantVote Node.n3 Node.n1 1,
    TraceEvent.becomeLeader Node.n1 1]

/-- The planted two-leader trace (R881.1): n2 wins term 1, then n1 claims
the same term. The second claim has no majority — the vote ledger holds
n1's self-vote only — so the replay refuses it. -/
def twoLeadersTrace : List TraceEvent :=
  [TraceEvent.startElection Node.n1,
    TraceEvent.startElection Node.n2,
    TraceEvent.grantVote Node.n3 Node.n2 1,
    TraceEvent.becomeLeader Node.n2 1,
    TraceEvent.becomeLeader Node.n1 1]

/-- The planted divergent-log trace (R881.2): n1 leads term 1, appends one
entry, replicates it to n2 — then n2 tries to append its own entry at the
next slot. A non-leader cannot append; the replay refuses it, so the two
logs cannot diverge through the step relation. -/
def divergentLogTrace : List TraceEvent :=
  [TraceEvent.startElection Node.n1,
    TraceEvent.grantVote Node.n2 Node.n1 1,
    TraceEvent.grantVote Node.n3 Node.n1 1,
    TraceEvent.becomeLeader Node.n1 1,
    TraceEvent.appendLeader Node.n1 Cmd.client 1,
    TraceEvent.replicate Node.n1 Node.n2,
    TraceEvent.appendLeader Node.n2 Cmd.client 2]

/-- The planted lost-commit trace (R881.3): n1 leads term 1, then
acknowledges index 1 — an entry that is not in its log. The commit rule
refuses indices past the log's end (commit-before-acknowledged). -/
def lostCommitTrace : List TraceEvent :=
  [TraceEvent.startElection Node.n1,
    TraceEvent.grantVote Node.n2 Node.n1 1,
    TraceEvent.grantVote Node.n3 Node.n1 1,
    TraceEvent.becomeLeader Node.n1 1,
    TraceEvent.ackCommit Node.n1 1]

/-- A legal commit trace: the election prefix, one appended entry, both
followers replicated, and index 1 acknowledged under the majority gate. -/
def committedTrace : List TraceEvent :=
  [TraceEvent.startElection Node.n1,
    TraceEvent.grantVote Node.n2 Node.n1 1,
    TraceEvent.grantVote Node.n3 Node.n1 1,
    TraceEvent.becomeLeader Node.n1 1,
    TraceEvent.appendLeader Node.n1 Cmd.client 1,
    TraceEvent.replicate Node.n1 Node.n2,
    TraceEvent.replicate Node.n1 Node.n3,
    TraceEvent.ackCommit Node.n1 1]

/-- A legal apply trace: the commit trace plus the committed entry applied. -/
def applyTrace : List TraceEvent :=
  committedTrace ++ [TraceEvent.applyCommitted Node.n1]

/-- The planted divergent-apply trace (R881.4): apply with nothing
committed. The apply rule never runs past the commit index. -/
def divergentApplyTrace : List TraceEvent :=
  [TraceEvent.applyCommitted Node.n1]

/-- A legal membership trace: the shrink machine walks n3's removal from
`proposed` to `safetyChecked` — every phase edge the kernel's edge table
admits. -/
def shrinkTrace : List TraceEvent :=
  [TraceEvent.shrinkBegin Node.n3,
    TraceEvent.shrinkAdvance ShrinkEvent.drain,
    TraceEvent.shrinkAdvance ShrinkEvent.drained,
    TraceEvent.shrinkAdvance ShrinkEvent.caughtUp,
    TraceEvent.shrinkAdvance ShrinkEvent.transfer,
    TraceEvent.shrinkAdvance ShrinkEvent.safety]

/-- The planted unsafe-change trace (R881.5): the shrink machine jumps
straight to `completed` — `complete` is admitted only from
`removalCommitted`. The replay refuses it. -/
def unsafeShrinkTrace : List TraceEvent :=
  [TraceEvent.shrinkBegin Node.n3,
    TraceEvent.shrinkAdvance ShrinkEvent.complete]

/-- The legal cross-shard trace: three prepares, the decision, the apply —
under a YES environment the decision is COMMIT and every shard applies. -/
def xCommitTrace : List CrossShardEvent :=
  [CrossShardEvent.prepare Participant.p0,
    CrossShardEvent.prepare Participant.p1,
    CrossShardEvent.prepare Participant.p2,
    CrossShardEvent.decide,
    CrossShardEvent.apply]

/-- The environment oracle used by the planted half-commit trace: every
verdict NO, so the decision is ABORT and nothing applies. -/
def xAllYesEnv : Participant → Bool := fun _ => true

/-- The NO environment. -/
def xAllNoEnv : Participant → Bool := fun _ => false

/-- The planted half-commit trace (R881.6): the full prepare–decide–apply
sequence under a NO environment. The replayed end state is the ABORT state:
no shard holds the commit. The half-commit claim is refuted on it. -/
def xHalfCommitTrace : List CrossShardEvent := xCommitTrace

/-- The half-commit claim: one writing shard holds the commit, another does
not. -/
def xHalfCommitClaim (s : XState) : Bool :=
  (s.applied Participant.p0 = true) && (s.applied Participant.p1 = false)

/-- The claim of a replayed trace: `false` when the replay is refused, the
claim itself when the trace replays. -/
def replayXClaim (env : Participant → Bool) (tr : List CrossShardEvent)
    (claim : XState → Bool) : Bool :=
  match replayXTrace env tr with
  | none => false
  | some s => claim s

/-- A legal writer trace: two version-checked commits, each stating the
version the previous commit advanced to. (The payloads are annotated with
the unfolded `Payload` type: `Payload` is a def, and a lambda checked
against it does not unfold.) -/
def wPayloadA : Key → Option Nat := fun _ => none
def wPayloadB : Key → Option Nat := fun _ => some 1
def wContent0 : Writer → Key → Option Nat := fun _ _ => none

def wSerialTrace : List WriteEvent :=
  [WriteEvent.commit Writer.w0 0 wPayloadA,
    WriteEvent.commit Writer.w1 1 wPayloadB]

/-- The planted non-serializable commit order (R881.7): two writers commit
against the same observed version 0. The second commit is stale — the
version moved with the first commit — and the commit rule refuses it; a
silent last-write-wins never happens. -/
def wNonSerialTrace : List WriteEvent :=
  [WriteEvent.commit Writer.w0 0 wPayloadA,
    WriteEvent.commit Writer.w1 0 wPayloadB]

/-- The non-serializable claim: the version did not move with the ledger, or
a ledger record's stated version disagrees with its ledger position. -/
def wNonSerialClaim (v0 : Nat) (s : WState) : Bool :=
  (s.version != v0 + s.committed.length) ||
    match s.committed[1]? with
    | none => false
    | some r => r.expected != v0 + 1

/-- The claim of a replayed writer trace (same convention as
`replayXClaim`). -/
def replayWClaim (v0 : Nat) (content0 : Writer → Payload)
    (tr : List WriteEvent) (claim : WState → Bool) : Bool :=
  match replayWTrace v0 content0 tr with
  | none => false
  | some s => claim s

/-! ## The refusals and admissions, proved by computation over the rules -/

theorem election_trace_admitted : (replayTrace electionTrace).isSome = true := by
  rfl

theorem two_leaders_trace_refused : replayTrace twoLeadersTrace = none := by
  rfl

theorem divergent_log_trace_refused : replayTrace divergentLogTrace = none := by
  rfl

theorem lost_commit_trace_refused : replayTrace lostCommitTrace = none := by
  rfl

theorem committed_trace_admitted : (replayTrace committedTrace).isSome = true := by
  rfl

theorem apply_trace_admitted : (replayTrace applyTrace).isSome = true := by
  rfl

theorem divergent_apply_trace_refused :
    replayTrace divergentApplyTrace = none := by
  rfl

theorem shrink_trace_admitted : (replayTrace shrinkTrace).isSome = true := by
  rfl

theorem unsafe_shrink_trace_refused : replayTrace unsafeShrinkTrace = none := by
  rfl

theorem x_commit_trace_admitted :
    (replayXTrace xAllYesEnv xCommitTrace).isSome = true := by
  rfl

theorem x_half_commit_refuted :
    replayXClaim xAllNoEnv xHalfCommitTrace xHalfCommitClaim = false := by
  rfl

theorem w_serial_trace_admitted :
    (replayWTrace 0 wContent0 wSerialTrace).isSome = true := by
  rfl

theorem w_non_serial_order_refuted :
    replayWClaim 0 wContent0 wNonSerialTrace (wNonSerialClaim 0) = false := by
  rfl

end Medulla.DurableKernel.Trace
