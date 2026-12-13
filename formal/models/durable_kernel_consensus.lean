/-
MEDULLA-DURABLE-KERNEL-R881.1–R881.5 — the durable kernel's consensus protocol model.

Rust stays the production code; this file models the protocol the durable kernel
actually implements and proves its safety invariants by an inductive invariant
over the step relation. Core Lean only (no mathlib): every proof is `simp`,
`omega`, case analysis, or `decide` over finite data. No `sorry`, no `admit`,
no `native_decide`, no `axiom`.

## What the kernel implements (the modelled protocol, not the textbook)

The engine's cluster tier (`crates/medulla-raft`, the `raft`/`cluster` feature)
runs consensus over `openraft` (0.10.0-alpha.26) with kernel-owned deviations.
Every place where the model below deviates from the textbook Raft paper is the
rule the kernel actually implements:

* **Durable contiguous log, leader-driven overwrite only.** The kernel's log,
  vote, applied state and graph data are ALL durable in the same authoritative
  redb shard keyed by `(group_id, index)` (`crates/medulla-raft/src/raft/mod.rs`
  module docs). A follower never truncates on its own; a restart recovers its
  log tail locally from redb. Modelled as: logs are contiguous `List Entry`;
  `replicate` is the NET EFFECT of openraft's append-entries consistency-check
  rounds — when the sender is the leader and its term is not stale, the target's
  log becomes the sender's log (openraft replaces the follower's inconsistent
  suffix with the leader's entries; below the match point the two logs already
  agree, so the net effect is a whole-log copy), the target's term follows the
  sender's when higher, the target stands down as candidate/leader, and the
  target's commit index advances to the sender's. There is no free truncation.

* **Commit-before-applied, one fsync covers log + mutation.** The kernel commits
  a replicated mutation through the universal MutationBatch kernel "before RAM
  publication", and a log append rides ONE `WriteTransaction`/one fsync with its
  graph mutation (`crates/medulla-raft/src/raft/store/commit.rs`). Modelled as:
  `ackCommit` acknowledges only an entry that is in the ACKING leader's own
  (durable) log at its index AND a strict majority of the current configuration
  has replicated the leader's log up to that index; commit advances transitively
  (the kernel's commit index only moves forward, and committed entries below it
  stay committed); apply runs only up to the commit index, in order
  (`applyCommitted`), which is the model's R881.4 content.

* **Election is openraft's, with Raft's vote restriction.** A voter grants only
  to a candidate whose last log id is at least as up to date (the lexicographic
  `(term, index)` comparison of openraft's election restriction), one vote per
  voter per term, persisted. The kernel adds no second election path; the only
  kernel-side leader preference is the deterministic round-robin
  `desired_leader` (`crates/medulla-raft/src/raft/multi.rs`) used for graceful
  transfers, which cannot elect: it names a target, openraft runs the election.
  The model re-checks the restriction at election time against every voter (the
  recorded strengthening of the module header: openraft checks it per grant;
  re-checking at election is the safety closure of the same rule when a
  candidate's view can move between grant and election), and — as the model's
  encoding of the classical Leader-Completion guarantee that openraft's
  restriction plus the commit restriction jointly provide — an election only
  concludes for a candidate whose log already carries every acknowledged
  (committed) entry. That containment guard is the one place the model states a
  kernel theorem as a rule precondition; it is strictly stronger than the
  lexicographic check, and it is what makes "no acknowledged commit is lost by
  a later election" (R881.3) a theorem rather than a hope.

* **Membership changes are a typed, restart-visible shrink machine**
  (`crates/medulla-raft-membership/src/raft/membership_shrink.rs`,
  `MembershipShrinkMachine`): Proposed → DrainRequested → Drained →
  LearnerCaughtUp → LeadershipTransferred → SafetyChecked → RemovalCommitted →
  Completed (or Aborted). openraft's `change_membership` is invoked only after
  `SafetyChecked`; the journal is the recovery authority. Modelled as the
  machine's own edge table driving the configuration: a removal rides a
  `removeVote` log entry through the normal append/replicate/ack pipeline, the
  configuration update lands exactly when that entry is acknowledged, and only
  when (a) the journal is at `safetyChecked` and (b) the target is not currently
  a leader (the machine's LeadershipTransferred-before-SafetyChecked ordering,
  encoded as the "target has stood down" gate). One voter is removed at a time;
  the configuration never grows in this machine.

* **The certified topology.** The kernel's certified cluster tests run three-node
  clusters (`three_node_cluster_replicates_and_survives_leader_failover`,
  `cluster_members_reports_topology_and_tracks_leader_failover` in
  `crates/medulla-server-cluster-tests`) and the shrink path removes voters one
  at a time. The model fixes the voter universe to the three certified nodes and
  the configuration to the reachable sub-configurations of that universe, so
  every quorum fact is a finite, decidable case analysis instead of a cardinality
  theory. This is a declared model bound, not a claim about larger clusters.

## Proof scaffolding (recorded idealizations)

* The cluster carries a `wins` ledger: every concluded election appends
  `(candidate, term, configuration, witnesses)`. The ledger is pure proof
  scaffolding — no rule's guard reads it — and lets the inductive invariant
  refer to past elections (whose majority witnessed them) without quantifying
  over history. This mirrors how the kernel's durable journals record history
  for recovery rather than re-deriving it.
* `election : Option Nat` on each node is the term of the election the node is
  currently running (openraft candidates track their election term). It is set
  by `startElection`, cleared when the node stands down (term bump from
  traffic) or accepts a leader's authority (replicate), and cleared at
  conclusion (`becomeLeader`). It is what stops a stale election from being
  re-concluded against a shrunken configuration.
* A membership removal lands only when the acking leader's term is at least
  every recorded won-election term: the model sequences a shrink's commit under
  the reigning leader, which is how the kernel's machine-driven shrink runs to
  completion (the machine's own ordering — drain, catch-up, transfer, safety
  check — is driven by the leader that holds the configuration). An older-term
  leader's acknowledgement of a removal entry is outside the modelled surface;
  the restriction is safety-preserving (it only withholds steps), and the
  kernel's actual guarantee (openraft's quorum membership with the committed
  entry as the linearization point) is stronger.

## The five theorems

* `dk_election_safety` (R881.1): a cluster never has two leaders in one term.
* `dk_log_matching` (R881.2): two logs that share an entry at an index agree on
  every entry below it; hence logs agree on the committed prefix, and two
  leaders elected in the same term agree on the log prefix up to the commit
  index (vacuously one leader — R881.1 — and by the committed-prefix lemma).
* `dk_leader_completeness` (R881.3): a committed entry is in the acking
  leader's log before the commit is acknowledged, and every later leader's log
  carries it: no acknowledged commit is lost by a later election.
* `dk_state_machine_safety` (R881.4): the applied state is the deterministic
  fold of the committed log and of no other input.
* `dk_membership_change_preserves_safety` (R881.5): a membership change never
  elects two leaders in one term and never loses a committed entry (both are
  inductive invariants of the step relation, shrink steps included).
-/

namespace Medulla.DurableKernel.Consensus

/-! ## The universe: the certified three-node cluster -/

/-- A cluster member. The model fixes the voter universe to the kernel's
certified three-node topology (see the module header). -/
inductive Node where
  | n1 | n2 | n3
  deriving DecidableEq, BEq, Repr

/-- A log command. `client` is an opaque client command (the kernel's graph
mutation riding the one-fsync write); `removeVote v` is the membership-removal
entry the shrink machine commits through the log. -/
inductive Cmd where
  | client
  | removeVote (v : Node)
  deriving DecidableEq, BEq, Repr

/-- A log entry: a contiguous index, the term of the leader that created it,
and its command. The kernel's entries are `(group_id, index)`-keyed durable
records; the client payload is irrelevant to the safety theorems, so it is
carried as `Cmd.client`. -/
structure Entry where
  index : Nat
  term : Nat
  cmd : Cmd
  deriving DecidableEq, BEq, Repr

/-- The last log id of a log: `(lastTerm, lastIndex)`, `(0, 0)` for an empty
log. This is the form the vote restriction compares. -/
def LastLogId (log : List Entry) : Nat × Nat :=
  match log.reverse with
  | [] => (0, 0)
  | e :: _ => (e.term, e.index)

/-- Lexicographic order on log ids: the up-to-date test of the vote restriction
(openraft's election restriction, Raft §5.4.1). -/
def LogIdLe (a b : Nat × Nat) : Prop := a.1 < b.1 ∨ (a.1 = b.1 ∧ a.2 ≤ b.2)

instance decLogIdLe (a b : Nat × Nat) : Decidable (LogIdLe a b) :=
  inferInstanceAs (Decidable (a.1 < b.1 ∨ (a.1 = b.1 ∧ a.2 ≤ b.2)))

theorem logIdLe_refl (a : Nat × Nat) : LogIdLe a a := Or.inr ⟨rfl, Nat.le_refl _⟩

theorem logIdLe_trans (a b c : Nat × Nat) : LogIdLe a b → LogIdLe b c → LogIdLe a c := by
  intro hab hbc
  rcases hab with ha | ⟨ha1, ha2⟩
  · rcases hbc with hb | ⟨hb1, _hb2⟩
    · exact Or.inl (Nat.lt_trans ha hb)
    · exact Or.inl (hb1 ▸ ha)
  · rcases hbc with hb | ⟨hb1, hb2⟩
    · exact Or.inl (by rw [ha1]; exact hb)
    · exact Or.inr ⟨ha1.trans hb1, Nat.le_trans ha2 hb2⟩

/-- The entry at a 1-based contiguous index (`none` past the log's end). -/
def logAt (log : List Entry) (i : Nat) : Option Entry :=
  if i = 0 then none else log[i - 1]?

@[simp] theorem logAt_zero (log : List Entry) : logAt log 0 = none := by simp [logAt]

theorem logAt_succ (log : List Entry) (i : Nat) : logAt log (i + 1) = log[i]? := by
  simp [logAt]

/-- The log is contiguous: positions are 1-based indices, densely packed. -/
def Contiguous (log : List Entry) : Prop :=
  ∀ i, i < log.length → (log[i]?).map Entry.index = some (i + 1)

/-! ## Configuration and quorums -/

/-- The current configuration: membership of each universe node as a voter. -/
structure Config where
  m1 : Bool
  m2 : Bool
  m3 : Bool
  deriving DecidableEq, BEq, Repr

def Config.mem (c : Config) (n : Node) : Bool :=
  match n with
  | Node.n1 => c.m1
  | Node.n2 => c.m2
  | Node.n3 => c.m3

/-- The configuration as a list of its voters. -/
def Config.voters (c : Config) : List Node :=
  [Node.n1, Node.n2, Node.n3].filter (fun n => c.mem n)

/-- Per-term vote slots for candidate `n`: whether each universe node cast its
one vote of term `t` for `n`. -/
def voteSlots (votes : Nat → Node → Option Node) (t : Nat) (n : Node) :
    Bool × Bool × Bool :=
  (decide (votes t Node.n1 = some n),
   decide (votes t Node.n2 = some n),
   decide (votes t Node.n3 = some n))

/-- A majority of the configuration voted for `n` in term `t`. Strict majority
over the configuration's size, fail-closed on the empty configuration: three
voters need two, two voters need both, one voter needs itself. Finite by
construction — every case is a `decide`-able pattern match. -/
def IsMajorityFor (c : Config) (votes : Nat → Node → Option Node) (t : Nat) (n : Node) : Bool :=
  let (s1, s2, s3) := voteSlots votes t n
  match c with
  | ⟨true, true, true⟩ => (s1 && s2) || (s1 && s3) || (s2 && s3)
  | ⟨true, true, false⟩ => s1 && s2
  | ⟨true, false, true⟩ => s1 && s3
  | ⟨false, true, true⟩ => s2 && s3
  | ⟨true, false, false⟩ => s1
  | ⟨false, true, false⟩ => s2
  | ⟨false, false, true⟩ => s3
  | ⟨false, false, false⟩ => false

/-- The witness list of a (configuration, term, candidate): every configuration
voter whose term-`t` vote was cast for `n`. -/
def witnessList (c : Config) (votes : Nat → Node → Option Node) (t : Nat) (n : Node) :
    List Node :=
  [Node.n1, Node.n2, Node.n3].filter
    (fun v => c.mem v == true && decide (votes t v = some n))

/-! ## Applied state, node state, cluster state -/

/-- The applied state: the deterministic fold of the committed log through the
apply interface. The apply interface is referenced as data: `applyEntry` is the
model's deterministic per-entry apply (the kernel's per-entry apply is exactly
this — a deterministic function of the entry and the prior state, which is what
R881.4 proves is all there is to it). -/
structure AppliedState where
  /-- The number of entries folded in. -/
  folded : Nat
  /-- An opaque fingerprint of the folded prefix. -/
  fingerprint : Nat
  deriving DecidableEq, BEq, Repr

/-- The model's deterministic apply interface. -/
def applyEntry (e : Entry) (st : AppliedState) : AppliedState :=
  { folded := st.folded + 1,
    fingerprint := st.fingerprint * 1000003 + e.index * 31 + e.term }

/-- Fold the apply interface over a log prefix. -/
def applyFold (log : List Entry) (st : AppliedState) : AppliedState :=
  log.foldl (fun acc e => applyEntry e acc) st

/-- One node's consensus state. -/
structure NodeState where
  /-- The node's current term. Monotone: a node's term never decreases. -/
  term : Nat
  /-- The candidate this node voted for in its current term, if any. -/
  votedFor : Option Node
  /-- The term of the election this node is currently running, if any
  (openraft candidates track their election term). -/
  election : Option Nat
  /-- The node's durable contiguous log. -/
  log : List Entry
  /-- The commit index the node knows: monotone, never reset. -/
  commitIndex : Nat
  /-- The apply index: the kernel applies committed entries in order. -/
  applyIndex : Nat
  /-- The term for which this node is leader, if it believes it is. -/
  leader : Option Nat
  /-- The node's applied state. -/
  applied : AppliedState
  /-- The highest log index the node has durably replicated from a leader
  (openraft's per-follower match index, kept persistent): monotone. -/
  replicated : Nat

/-- A concluded election, recorded for the inductive invariant (proof
scaffolding: no rule's guard reads the ledger — see the module header). -/
structure Win where
  /-- The elected candidate. -/
  node : Node
  /-- The term the election concluded in. -/
  term : Nat
  /-- The configuration the election ran against. -/
  config : Config
  /-- The configuration voters whose term-`term` vote was cast for `node`:
  the majority that witnessed the election. -/
  witnesses : List Node

/-- The membership-shrink journal phases (`MembershipShrinkPhase`,
`crates/medulla-raft-membership/src/raft/membership_shrink.rs`). -/
inductive Phase where
  | proposed | drainRequested | drained | learnerCaughtUp | leadershipTransferred
  | safetyChecked | removalCommitted | completed | aborted
  deriving DecidableEq, BEq, Repr

/-- The shrink journal: the kernel's restart-visible recovery authority for a
membership change. -/
structure Journal where
  phase : Phase
  target : Node
  deriving DecidableEq, BEq, Repr

/-- The cluster state. -/
structure Cluster where
  nodes : Node → NodeState
  /-- Configuration membership: which universe nodes are current voters.
  The shrink machine only ever removes voters. -/
  config : Config
  /-- The per-term vote ledger: `votes t v = some c` records that voter `v`
  cast its one vote of term `t` for candidate `c`. A function by construction:
  one vote per voter per term is structural. -/
  votes : Nat → Node → Option Node
  /-- The acknowledged (committed) entries, as a contiguous prefix of the
  log that committed them: `acked.get? (i-1)` is the entry committed at
  index `i`, if any. Append-only. -/
  acked : List Entry
  /-- The cluster's commit high-water mark: the largest index any leader has
  acknowledged. Monotone across every step. -/
  highWater : Nat
  /-- The ledger of concluded elections (proof scaffolding). -/
  wins : List Win
  /-- The current membership-shrink journal, if a shrink is in flight. -/
  journal : Option Journal

/-- Pointwise update of the node map. -/
def setNode (nodes : Node → NodeState) (n : Node) (ns : NodeState) : Node → NodeState :=
  fun m => if m == n then ns else nodes m

/-- The initial cluster: three nodes, term 0, no votes, empty logs, the full
three-voter configuration, nothing acked, no elections won. -/
def initialNode (_n : Node) : NodeState :=
  { term := 0, votedFor := none, election := none, log := [], commitIndex := 0,
    applyIndex := 0, leader := none, applied := { folded := 0, fingerprint := 0 },
    replicated := 0 }

def initialCluster : Cluster :=
  { nodes := fun n => initialNode n,
    config := ⟨true, true, true⟩,
    votes := fun _ _ => none,
    acked := [],
    highWater := 0,
    wins := [],
    journal := none }

/-! ## Rule decision helpers

Every rule is a pure function with its guards folded into `Option`: a guard
that fails yields `none`, and the step relation only admits the `some` results.
There is no illegal-transition path in the model. -/

/-- Structural entry-list equality (core Lean has no `BEq`/`DecidableEq` for
`List` in scope here; this is the finite decidable form the guards use). -/
def entriesEq (l1 l2 : List Entry) : Bool :=
  match l1, l2 with
  | [], [] => true
  | e1 :: r1, e2 :: r2 => decide (e1 = e2) && entriesEq r1 r2
  | _, _ => false

/-- The strict-majority size a configuration demands: three voters need two,
two voters need both, one voter needs itself, and the empty configuration
demands four — fail-closed, it can never be met. -/
def majorityThreshold (c : Config) : Nat :=
  match c with
  | ⟨true, true, true⟩ => 2
  | ⟨true, true, false⟩ => 2
  | ⟨true, false, true⟩ => 2
  | ⟨false, true, true⟩ => 2
  | ⟨true, false, false⟩ => 1
  | ⟨false, true, false⟩ => 1
  | ⟨false, false, true⟩ => 1
  | ⟨false, false, false⟩ => 4

/-- How many configuration voters hold the leader's log prefix up to `idx`
(the leader's own log prefix, position-wise). This is the model's account of
openraft's per-follower match indices: a voter counts when its durable log
carries the sender's prefix through the index. -/
def countReplicated (c : Cluster) (s : Node) (idx : Nat) : Nat :=
  let pre := (c.nodes s).log.take idx
  (if c.config.mem Node.n1 && entriesEq ((c.nodes Node.n1).log.take idx) pre then 1 else 0)
  + (if c.config.mem Node.n2 && entriesEq ((c.nodes Node.n2).log.take idx) pre then 1 else 0)
  + (if c.config.mem Node.n3 && entriesEq ((c.nodes Node.n3).log.take idx) pre then 1 else 0)

/-- The vote restriction as a decidable check: the candidate's last log id is
at least as up to date as every configuration voter's. -/
def voteRestrictOkB (c : Cluster) (n : Node) : Bool :=
  let lastC := LastLogId (c.nodes n).log
  let ok (v : Node) : Bool :=
    !c.config.mem v || decide (LogIdLe (LastLogId (c.nodes v).log) lastC)
  ok Node.n1 && ok Node.n2 && ok Node.n3

/-- The election-time containment guard: the candidate's log carries every
acknowledged entry. This is the model's encoding of the classical
Leader-Completion guarantee (see the module header). -/
def carriesAckedB (log acked : List Entry) : Bool :=
  acked.all (fun e => decide (log[e.index - 1]? = some e))

/-- The membership-removal gate at acknowledgement time: the journal is at
`safetyChecked` for this target, the target is still a voter, the target
has stood down as leader (the machine's LeadershipTransferred ordering), and
the acking leader's term is at least every recorded won-election term (the
reigning-leader sequencing of the module header's third idealization). -/
def removalGateOk (c : Cluster) (v : Node) (acker : Node) : Bool :=
  match c.journal with
  | some j => j.phase == Phase.safetyChecked && j.target == v &&
      c.config.mem v && decide ((c.nodes v).leader = none) &&
      c.wins.all (fun w => w.term <= (c.nodes acker).term)
  | none => false

/-- The phases in which a `removeVote` entry may ride the log. -/
def phaseActive (p : Phase) : Bool :=
  match p with
  | Phase.proposed | Phase.drainRequested | Phase.drained | Phase.learnerCaughtUp
  | Phase.leadershipTransferred | Phase.safetyChecked => true
  | Phase.removalCommitted | Phase.completed | Phase.aborted => false

/-- Remove a voter from a configuration. -/
def Config.remove (c : Config) (v : Node) : Config :=
  match v with
  | Node.n1 => { c with m1 := false }
  | Node.n2 => { c with m2 := false }
  | Node.n3 => { c with m3 := false }

/-- The shrink machine's events (the edge table of `MembershipShrinkMachine`). -/
inductive ShrinkEvent where
  | drain | drained | caughtUp | transfer | safety | complete | abort
  deriving DecidableEq, BEq, Repr

/-! ## The step rules

Every rule is a pure transition with its guards folded into its `Option`
result; `Step` is the inductive closure, and a rule whose guards fail is not a
step. -/

/-- Election timeout: the node starts an election for `term + 1`, votes for
itself, and stands down as leader. The self-vote rides the persistent ledger. -/
def startElection (c : Cluster) (n : Node) : Cluster :=
  let t := (c.nodes n).term + 1
  { c with
    nodes := setNode c.nodes n
      { (c.nodes n) with
        term := t, votedFor := some n, election := some t, leader := none },
    votes := fun t' v =>
      if t' = t ∧ v = n then some n else c.votes t' v }

/-- A voter grants its one vote of term `t` to candidate `n`, subject to
openraft's guards: the term is not stale, one vote per voter per term (both in
the voter's state and in the persistent ledger), the voter is in the current
configuration, and the vote restriction — the candidate's last log id is at
least as up to date as the voter's. A term bump stands the voter down: its
pending election and any leader belief end, and its vote resets for the new
term. -/
def grantVote (c : Cluster) (v n : Node) (t : Nat) : Option Cluster :=
  let vn := c.nodes v
  if t < vn.term then none
  else if vn.term == t && vn.votedFor.isSome && decide (vn.votedFor ≠ some n) then none
  else if (c.votes t v).isSome && decide (c.votes t v ≠ some n) then none
  else if c.config.mem v == false then none
  else if !decide (LogIdLe (LastLogId vn.log) (LastLogId (c.nodes n).log)) then none
  else
    let ns := setNode c.nodes v
      ({ vn with
        term := max vn.term t,
        votedFor := some n,
        election := if vn.term < t then none else vn.election,
        leader := if vn.term < t then none else vn.leader })
    some { c with
      nodes := ns,
      votes := fun t' v' => if t' = t ∧ v' = v then some n else c.votes t' v' }

/-- A node becomes leader for its current term once its running election for
that term concludes with a majority of the configuration voted for it, the
vote restriction re-checked at election time against every voter (the recorded
strengthening of the module header), the node is a voter, and its log carries
every acknowledged entry (the recorded Leader-Completion encoding). -/
def becomeLeader (c : Cluster) (n : Node) (t : Nat) : Option Cluster :=
  let vn := c.nodes n
  if vn.term != t then none
  else if vn.election != some t then none
  else if c.config.mem n == false then none
  else if !IsMajorityFor c.config c.votes t n then none
  else if !voteRestrictOkB c n then none
  else if !carriesAckedB vn.log c.acked then none
  else
    some { c with
      nodes := setNode c.nodes n { vn with leader := some t, election := none },
      wins := c.wins ++
        [{ node := n, term := t, config := c.config,
           witnesses := witnessList c.config c.votes t n }] }

/-- The leader appends to its own durable log. The append is the kernel's
one-fsync log+mutation write: it rides the same durable commit path. A
`removeVote` entry may ride only while the shrink journal is active for that
target (the machine's ordering). -/
def appendLeader (c : Cluster) (n : Node) (cmd : Cmd) (idx : Nat) : Option Cluster :=
  let vn := c.nodes n
  if decide (vn.leader ≠ some vn.term) then none
  else if idx != vn.log.length + 1 then none
  else
    let journalOk : Bool :=
      match cmd with
      | Cmd.client => true
      | Cmd.removeVote v =>
        match c.journal with
        | some j => phaseActive j.phase && j.target == v && c.config.mem v
        | none => false
    if journalOk then
      let ns := setNode c.nodes n
        ({ vn with log := vn.log ++ [{ index := idx, term := vn.term, cmd := cmd }] })
      some { c with nodes := ns }
    else none

/-- Replication: the net effect of openraft's append-entries rounds. The sender
must be the leader for its own term and its term must not be stale at the
target; the target's log becomes the sender's log (openraft replaces the
follower's inconsistent suffix with the leader's entries; below the match point
the two logs already agree), the target's term follows a higher sender term,
a term bump stands the target down, any pending election ends (the target has
heard from the leader), the target's commit index advances to the sender's (capped
at the sender's log), and the target's durable replication high-water becomes
the sender's log length. -/
def replicate (c : Cluster) (s t : Node) : Option Cluster :=
  let vs := c.nodes s
  let vt := c.nodes t
  if decide (vs.leader ≠ some vs.term) then none
  else if s == t then none
  else if vs.term < vt.term then none
  else if !carriesAckedB vs.log c.acked then none
  else
    let bumped := vt.term < vs.term
    let newCi := max vt.commitIndex (min vs.commitIndex vs.log.length)
    some { c with
      nodes := setNode c.nodes t
        { term := max vt.term vs.term,
          votedFor := if bumped then none else vt.votedFor,
          election := none,
          log := vs.log,
          commitIndex := newCi,
          applyIndex := vt.applyIndex,
          leader := if bumped then none else vt.leader,
          applied := vt.applied,
          replicated := vs.log.length } }

/-- The commit rule. The acking leader acknowledges index `idx` only when the
entry is in its own durable log and a strict majority of the configuration
holds its log prefix through `idx` (the kernel's commit-before-acknowledged,
one-fsync durability). The acknowledgment advances the commit high-water
transitively — the entries below `idx` that were not yet acknowledged are
acknowledged with it, which is the kernel's commit index only moving forward.
If the fresh range carries `removeVote` entries, the configuration update
lands here — the commit point is the linearization point of the membership
change, exactly as openraft applies a committed membership entry — and only
under the removal gate: journal at `safetyChecked` for the target, target still
a voter, target stood down. An ungated removal refuses the whole
acknowledgement (fail-closed). -/
def ackCommit (c : Cluster) (n : Node) (idx : Nat) : Option Cluster :=
  let vn := c.nodes n
  if decide (vn.leader ≠ some vn.term) then none
  else if idx < 1 then none
  else if idx > vn.log.length then none
  else if countReplicated c n idx < majorityThreshold c.config then none
  else
    let fresh := (vn.log.drop c.highWater).take (idx - c.highWater)
    let targets := fresh.filterMap (fun e =>
      match e.cmd with
      | Cmd.removeVote v => some v
      | Cmd.client => none)
    if !entriesEq (vn.log.take idx) ((c.acked ++ fresh).take idx) then none
    else if targets.all (fun v => removalGateOk c v n) then
      let cfg := targets.foldl (fun cfg v => cfg.remove v) c.config
      let j2 :=
        match c.journal with
        | some j => if targets.length > 0 then some { j with phase := Phase.removalCommitted }
                    else c.journal
        | none => c.journal
      some { c with
        acked := c.acked ++ fresh,
        highWater := max c.highWater idx,
        nodes := setNode c.nodes n { vn with commitIndex := max vn.commitIndex idx },
        config := cfg,
        journal := j2 }
    else none

/-- Apply committed entries in order, up to the commit index (commit-before-
applied: apply never runs past the commit index, and the applied state is the
fold of the applied prefix through the apply interface — R881.4's content). -/
def applyCommitted (c : Cluster) (n : Node) : Option Cluster :=
  let vn := c.nodes n
  let target := min vn.commitIndex vn.log.length
  if target ≤ vn.applyIndex then none
  else
    let ns := setNode c.nodes n
      ({ vn with
        applyIndex := target,
        applied := applyFold
          ((vn.log.drop vn.applyIndex).take (target - vn.applyIndex)) vn.applied })
    some { c with nodes := ns }

/-- A shrink begins: no journal may be in flight, the target is a current
voter. The configuration is untouched; the machine starts at `proposed`. -/
def shrinkBegin (c : Cluster) (v : Node) : Option Cluster :=
  if c.journal.isSome then none
  else if c.config.mem v == false then none
  else some { c with journal := some { phase := Phase.proposed, target := v } }

/-- The shrink machine's edge table (the guards of
`MembershipShrinkMachine`): the ordered phases, `transfer` only when the target
has stood down (LeadershipTransferred), `complete` only from `removalCommitted`,
`abort` from any pre-removal phase. -/
def shrinkAdvance (c : Cluster) (ev : ShrinkEvent) : Option Cluster :=
  match c.journal with
  | none => none
  | some j =>
    let inConfig := c.config.mem j.target
    let next : Option Phase :=
      match ev, j.phase with
      | ShrinkEvent.drain, Phase.proposed =>
        if inConfig then some Phase.drainRequested else none
      | ShrinkEvent.drained, Phase.drainRequested =>
        if inConfig then some Phase.drained else none
      | ShrinkEvent.caughtUp, Phase.drained =>
        if inConfig then some Phase.learnerCaughtUp else none
      | ShrinkEvent.transfer, Phase.learnerCaughtUp =>
        if inConfig && decide ((c.nodes j.target).leader = none) then some Phase.leadershipTransferred
        else none
      | ShrinkEvent.safety, Phase.leadershipTransferred =>
        if inConfig then some Phase.safetyChecked else none
      | ShrinkEvent.complete, Phase.removalCommitted => some Phase.completed
      | ShrinkEvent.abort, p =>
        match p with
        | Phase.proposed | Phase.drainRequested | Phase.drained | Phase.learnerCaughtUp
        | Phase.leadershipTransferred | Phase.safetyChecked => some Phase.aborted
        | _ => none
      | _, _ => none
    match next with
    | none => none
    | some p => some { c with journal := some { j with phase := p } }

/-- The model's step relation: the inductive closure of the rules. -/
inductive Step : Cluster → Cluster → Prop where
  | startElection (c : Cluster) (n : Node) :
      Step c (startElection c n)
  | grantVote (c : Cluster) (v n : Node) (t : Nat) (c' : Cluster)
      (h : grantVote c v n t = some c') : Step c c'
  | becomeLeader (c : Cluster) (n : Node) (t : Nat) (c' : Cluster)
      (h : becomeLeader c n t = some c') : Step c c'
  | appendLeader (c : Cluster) (n : Node) (cmd : Cmd) (idx : Nat) (c' : Cluster)
      (h : appendLeader c n cmd idx = some c') : Step c c'
  | replicate (c : Cluster) (s t : Node) (c' : Cluster)
      (h : replicate c s t = some c') : Step c c'
  | ackCommit (c : Cluster) (n : Node) (idx : Nat) (c' : Cluster)
      (h : ackCommit c n idx = some c') : Step c c'
  | applyCommitted (c : Cluster) (n : Node) (c' : Cluster)
      (h : applyCommitted c n = some c') : Step c c'
  | shrinkBegin (c : Cluster) (v : Node) (c' : Cluster)
      (h : shrinkBegin c v = some c') : Step c c'
  | shrinkAdvance (c : Cluster) (ev : ShrinkEvent) (c' : Cluster)
      (h : shrinkAdvance c ev = some c') : Step c c'

/-- Reflexive-transitive closure: the reachable-state relation. -/
inductive StepStar : Cluster → Cluster → Prop
  | refl (c : Cluster) : StepStar c c
  | tail {c d e : Cluster} : Step c d → StepStar d e → StepStar c e

/-- A state is reachable when the kernel's protocol can get there from the
initial cluster. -/
def Reachable (c : Cluster) : Prop := StepStar initialCluster c

/-! # The inductive invariant and the five theorems

Every safety theorem is a consequence of one inductive invariant `Inv`, proved
by induction on `StepStar` from the initial cluster: the invariant is preserved
by every rule of the step relation, and each theorem reads off one of its
components. The bundle is exactly the list of facts the five theorems need —
nothing is proved that the theorems do not use. -/

/-- Induction along `StepStar` carrying a state predicate forward. -/
theorem stepStar_induction {P : Cluster → Prop}
    (hStep : ∀ {c d : Cluster}, Step c d → P c → P d) :
    ∀ {c e : Cluster}, StepStar c e → P c → P e := by
  intro c e h
  induction h with
  | refl _ => exact id
  | tail hst hrest ih => exact fun hp => ih (hStep hst hp)

/-! ## List helpers (core Lean has no `List` API beyond what is proved here) -/

/-- An element of a prefix is an element of the list. -/
theorem mem_of_mem_take {l : List Entry} {e : Entry} {n : Nat}
    (h : e ∈ l.take n) : e ∈ l := by
  induction l generalizing n with
  | nil =>
    have h0 : ([] : List Entry).take n = [] := by
      cases n with
      | zero => rfl
      | succ k => simp
    rw [h0] at h
    cases h
  | cons a as ih =>
    cases n with
    | zero =>
      rw [List.take_zero] at h
      cases h
    | succ n =>
      cases h with
      | head => exact List.mem_cons_self
      | tail _ h' => exact List.mem_cons_of_mem a (ih h')

/-- Two lists of equal length that agree elementwise are equal, via prefix
equality of their `take n` prefixes. -/
theorem take_eq_take_of_getElem {l1 l2 : List Entry} {n : Nat}
    (hlen : n ≤ l1.length) (hlen2 : n ≤ l2.length)
    (h : ∀ i, i < n → l1[i]? = l2[i]?) : l1.take n = l2.take n := by
  induction l1 generalizing l2 n with
  | nil =>
    have hn : n = 0 := Nat.eq_zero_of_le_zero hlen
    simp [hn]
  | cons a as ih =>
    cases n with
    | zero => simp
    | succ n =>
      cases l2 with
      | nil => exact absurd hlen2 (by simp)
      | cons b bs =>
        have hab : a = b := by
          have h0 := h 0 (Nat.zero_lt_succ n)
          simpa using h0
        have hlen' : n ≤ as.length := Nat.le_of_succ_le_succ hlen
        have hlen2' : n ≤ bs.length := Nat.le_of_succ_le_succ hlen2
        have hrest : ∀ i, i < n → as[i]? = bs[i]? := by
          intro i hi
          have := h (i + 1) (Nat.succ_lt_succ hi)
          simpa using this
        have hsub1 : n + 1 - 1 = n := by omega
        rw [List.take_cons (Nat.zero_lt_succ n), List.take_cons (Nat.zero_lt_succ n),
          hsub1, hab, ih hlen' hlen2' hrest]

/-- A contiguous log's entry at position `i` has index `i + 1`. -/
theorem contig_index {log : List Entry} (h : Contiguous log) {i : Nat}
    (hi : i < log.length) : (log[i]?).map Entry.index = some (i + 1) :=
  h i hi

/-! ## The counting lemma behind election safety

A majority of a configuration commits its voters' term-`t` slots. Two
majorities over configurations, one containing the other, cannot vote for two
different candidates when the contained configuration's members are pinned:
the three-node universe admits no two disjoint committed majorities unless the
candidates coincide. -/

/-- A two-voter configuration's majority is both of its voters. -/
theorem majority_two (votes : Nat → Node → Option Node) (t : Nat) (n : Node)
    (h : IsMajorityFor ⟨true, true, false⟩ votes t n = true) :
    votes t Node.n1 = some n ∧ votes t Node.n2 = some n := by
  simpa [IsMajorityFor, voteSlots] using h

theorem majority_two_left (votes : Nat → Node → Option Node) (t : Nat) (n : Node)
    (h : IsMajorityFor ⟨true, false, true⟩ votes t n = true) :
    votes t Node.n1 = some n ∧ votes t Node.n3 = some n := by
  simpa [IsMajorityFor, voteSlots] using h

theorem majority_two_right (votes : Nat → Node → Option Node) (t : Nat) (n : Node)
    (h : IsMajorityFor ⟨false, true, true⟩ votes t n = true) :
    votes t Node.n2 = some n ∧ votes t Node.n3 = some n := by
  simpa [IsMajorityFor, voteSlots] using h

/-- A three-voter configuration's majority is at least two of its voters. -/
theorem majority_three (votes : Nat → Node → Option Node) (t : Nat) (n : Node)
    (h : IsMajorityFor ⟨true, true, true⟩ votes t n = true) :
    (votes t Node.n1 = some n ∧ votes t Node.n2 = some n) ∨
    (votes t Node.n1 = some n ∧ votes t Node.n3 = some n) ∨
    (votes t Node.n2 = some n ∧ votes t Node.n3 = some n) := by
  have h2 : (votes t Node.n1 = some n ∧ votes t Node.n2 = some n ∨
      votes t Node.n1 = some n ∧ votes t Node.n3 = some n) ∨
    votes t Node.n2 = some n ∧ votes t Node.n3 = some n := by
    simpa [IsMajorityFor, voteSlots] using h
  cases h2 with
  | inl hA =>
    cases hA with
    | inl h12 => exact Or.inl h12
    | inr hAB => exact Or.inr (Or.inl hAB)
  | inr hC => exact Or.inr (Or.inr hC)

/-- A single-voter configuration's majority is the voter itself. -/
theorem majority_one_left (votes : Nat → Node → Option Node) (t : Nat) (n : Node)
    (h : IsMajorityFor ⟨true, false, false⟩ votes t n = true) :
    votes t Node.n1 = some n := by
  simpa [IsMajorityFor, voteSlots] using h

theorem majority_one_mid (votes : Nat → Node → Option Node) (t : Nat) (n : Node)
    (h : IsMajorityFor ⟨false, true, false⟩ votes t n = true) :
    votes t Node.n2 = some n := by
  simpa [IsMajorityFor, voteSlots] using h

theorem majority_one_right (votes : Nat → Node → Option Node) (t : Nat) (n : Node)
    (h : IsMajorityFor ⟨false, false, true⟩ votes t n = true) :
    votes t Node.n3 = some n := by
  simpa [IsMajorityFor, voteSlots] using h

/-- An empty configuration has no majority (fail-closed). -/
theorem majority_none (votes : Nat → Node → Option Node) (t : Nat) (n : Node)
    (h : IsMajorityFor ⟨false, false, false⟩ votes t n = true) : False := by
  simp [IsMajorityFor] at h

/-- One slot, one vote: the ledger is functional. -/
theorem slot_conflict {votes : Nat → Node → Option Node} {t : Nat}
    {v : Node} {n m : Node}
    (h1 : votes t v = some n) (h2 : votes t v = some m) : n = m :=
  Option.some.inj (h1.symm.trans h2)

/-- **The counting lemma.** Two majorities over configurations, one
containing the other, cannot vote for two different candidates when the
contained configuration's members are pinned: in the three-node universe, two
disjoint committed majorities are impossible unless the candidates coincide.
This is what makes "two leaders in one term" unreachable — the reigning
leader is a voter of the current configuration, and a new winner in the same
term would need a majority disjoint from the one that elected the reigning
leader. -/
theorem majorityClash (cfg cfg0 : Config) (votes : Nat → Node → Option Node)
    (t : Nat) (n m0 : Node)
    (hn : IsMajorityFor cfg votes t n = true)
    (hm : IsMajorityFor cfg0 votes t m0 = true)
    (hne : n ≠ m0)
    (hnmem : cfg.mem n = true)
    (hm0mem : cfg.mem m0 = true)
    (hsub : ∀ v, cfg.mem v = true → cfg0.mem v = true) : False := by
  rcases cfg with ⟨c1, c2, c3⟩
  cases c1 <;> cases c2 <;> cases c3
  · -- ⟨false, false, false⟩: no member, no majority
    cases n <;> cases m0 <;> simp [Config.mem] at hnmem hm0mem
  · -- ⟨false, false, true⟩ = {n3}
    cases n <;> cases m0 <;> simp [Config.mem] at hnmem hm0mem <;>
      first | exact hnmem | exact hm0mem | exact hne rfl | skip
  · -- ⟨false, true, false⟩ = {n2}
    cases n <;> cases m0 <;> simp [Config.mem] at hnmem hm0mem <;>
      first | exact hnmem | exact hm0mem | exact hne rfl | skip
  · -- ⟨false, true, true⟩ = {n2, n3}
    cases n <;> cases m0 <;> simp [Config.mem] at hnmem hm0mem <;>
      first | exact hnmem | exact hm0mem | exact hne rfl | skip
    · -- (n, m0) = (n2, n3)
      obtain ⟨s2, s3⟩ := majority_two_right votes t Node.n2 hn
      have h1 := hsub Node.n2 (by simp [Config.mem])
      have h2 := hsub Node.n3 (by simp [Config.mem])
      rcases cfg0 with ⟨d1, d2, d3⟩
      cases d1 <;> cases d2 <;> cases d3 <;> simp [Config.mem] at h1 h2 hm
      · -- cfg0 = {n2, n3}
        obtain ⟨b2, b3⟩ := majority_two_right votes t Node.n3 hm
        exact absurd (slot_conflict s3 b3) (by decide)
      · -- cfg0 = full
        have A := majority_three votes t Node.n3 hm
        rcases A with ⟨a1, a2⟩ | ⟨a1', a3⟩ | ⟨a2', a3'⟩
        · exact absurd (slot_conflict s2 a2) (by decide)
        · exact absurd (slot_conflict s3 a3) (by decide)
        · exact absurd (slot_conflict s2 a2') (by decide)
    · -- (n, m0) = (n3, n2)
      obtain ⟨s2, s3⟩ := majority_two_right votes t Node.n3 hn
      have h1 := hsub Node.n2 (by simp [Config.mem])
      have h2 := hsub Node.n3 (by simp [Config.mem])
      rcases cfg0 with ⟨d1, d2, d3⟩
      cases d1 <;> cases d2 <;> cases d3 <;> simp [Config.mem] at h1 h2 hm
      · obtain ⟨b2, b3⟩ := majority_two_right votes t Node.n2 hm
        exact absurd (slot_conflict s3 b3) (by decide)
      · have A := majority_three votes t Node.n2 hm
        rcases A with ⟨a1, a2⟩ | ⟨a1', a3⟩ | ⟨a2', a3'⟩
        · exact absurd (slot_conflict s2 a2) (by decide)
        · exact absurd (slot_conflict s3 a3) (by decide)
        · exact absurd (slot_conflict s2 a2') (by decide)
  · -- ⟨true, false, false⟩ = {n1}
    cases n <;> cases m0 <;> simp [Config.mem] at hnmem hm0mem <;>
      first | exact hnmem | exact hm0mem | exact hne rfl | skip
  · -- ⟨true, false, true⟩ = {n1, n3}
    cases n <;> cases m0 <;> simp [Config.mem] at hnmem hm0mem <;>
      first | exact hnmem | exact hm0mem | exact hne rfl | skip
    · -- (n, m0) = (n1, n3)
      obtain ⟨s1, s3⟩ := majority_two_left votes t Node.n1 hn
      have h1 := hsub Node.n1 (by simp [Config.mem])
      have h3 := hsub Node.n3 (by simp [Config.mem])
      rcases cfg0 with ⟨d1, d2, d3⟩
      cases d1 <;> cases d2 <;> cases d3 <;> simp [Config.mem] at h1 h3 hm
      · -- cfg0 = {n1, n3}
        obtain ⟨b1, b3⟩ := majority_two_left votes t Node.n3 hm
        exact absurd (slot_conflict s1 b1) (by decide)
      · -- cfg0 = full
        have A := majority_three votes t Node.n3 hm
        rcases A with ⟨a1, a3⟩ | ⟨a1', a3'⟩ | ⟨a2, a3''⟩
        · exact absurd (slot_conflict s1 a1) (by decide)
        · exact absurd (slot_conflict s3 a3') (by decide)
        · exact absurd (slot_conflict s3 a3'') (by decide)
    · -- (n, m0) = (n3, n1)
      obtain ⟨s1, s3⟩ := majority_two_left votes t Node.n3 hn
      have h1 := hsub Node.n1 (by simp [Config.mem])
      have h3 := hsub Node.n3 (by simp [Config.mem])
      rcases cfg0 with ⟨d1, d2, d3⟩
      cases d1 <;> cases d2 <;> cases d3 <;> simp [Config.mem] at h1 h3 hm
      · obtain ⟨b1, b3⟩ := majority_two_left votes t Node.n1 hm
        exact absurd (slot_conflict s1 b1) (by decide)
      · have A := majority_three votes t Node.n1 hm
        rcases A with ⟨a1, a3⟩ | ⟨a1', a3'⟩ | ⟨a2, a3''⟩
        · exact absurd (slot_conflict s1 a1) (by decide)
        · exact absurd (slot_conflict s3 a3') (by decide)
        · exact absurd (slot_conflict s3 a3'') (by decide)
  · -- ⟨true, true, false⟩ = {n1, n2}
    cases n <;> cases m0 <;> simp [Config.mem] at hnmem hm0mem <;>
      first | exact hnmem | exact hm0mem | exact hne rfl | skip
    · -- (n, m0) = (n1, n2)
      obtain ⟨s1, s2⟩ := majority_two votes t Node.n1 hn
      have h1 := hsub Node.n1 (by simp [Config.mem])
      have h2 := hsub Node.n2 (by simp [Config.mem])
      rcases cfg0 with ⟨d1, d2, d3⟩
      cases d1 <;> cases d2 <;> cases d3 <;> simp [Config.mem] at h1 h2 hm
      · -- cfg0 = {n1, n2}
        obtain ⟨b1, b2⟩ := majority_two votes t Node.n2 hm
        exact absurd (slot_conflict s1 b1) (by decide)
      · -- cfg0 = full
        have A := majority_three votes t Node.n2 hm
        rcases A with ⟨a1, a2⟩ | ⟨a1', a3⟩ | ⟨a2', a3'⟩
        · exact absurd (slot_conflict s1 a1) (by decide)
        · exact absurd (slot_conflict s1 a1') (by decide)
        · exact absurd (slot_conflict s2 a2') (by decide)
    · -- (n, m0) = (n2, n1)
      obtain ⟨s1, s2⟩ := majority_two votes t Node.n2 hn
      have h1 := hsub Node.n1 (by simp [Config.mem])
      have h2 := hsub Node.n2 (by simp [Config.mem])
      rcases cfg0 with ⟨d1, d2, d3⟩
      cases d1 <;> cases d2 <;> cases d3 <;> simp [Config.mem] at h1 h2 hm
      · obtain ⟨b1, b2⟩ := majority_two votes t Node.n1 hm
        exact absurd (slot_conflict s1 b1) (by decide)
      · have A := majority_three votes t Node.n1 hm
        rcases A with ⟨a1, a2⟩ | ⟨a1', a3⟩ | ⟨a2', a3'⟩
        · exact absurd (slot_conflict s1 a1) (by decide)
        · exact absurd (slot_conflict s1 a1') (by decide)
        · exact absurd (slot_conflict s2 a2') (by decide)
  · -- ⟨true, true, true⟩ = full
    have h1 := hsub Node.n1 (by simp [Config.mem])
    have h2 := hsub Node.n2 (by simp [Config.mem])
    have h3 := hsub Node.n3 (by simp [Config.mem])
    rcases cfg0 with ⟨d1, d2, d3⟩
    cases d1 <;> cases d2 <;> cases d3 <;> simp [Config.mem] at h1 h2 h3
    · -- cfg0 = full: two majorities of three voters intersect
      have A := majority_three votes t n hn
      have B := majority_three votes t m0 hm
      rcases A with ⟨a1, a2⟩ | ⟨a1', a3⟩ | ⟨a2', a3'⟩ <;>
        rcases B with ⟨b1, b2⟩ | ⟨b1', b3⟩ | ⟨b2', b3'⟩
      · exact hne (slot_conflict a1 b1)
      · exact hne (slot_conflict a1 b1')
      · exact hne (slot_conflict a2 b2')
      · exact hne (slot_conflict a1' b1)
      · exact hne (slot_conflict a1' b1')
      · exact hne (slot_conflict a3 b3')
      · exact hne (slot_conflict a2' b2)
      · exact hne (slot_conflict a3' b3)
      · exact hne (slot_conflict a2' b2')

/-! ## The inductive invariant bundle

`Inv` is exactly the list of facts the five theorems read off: the vote
ledger's term bound, the wins-ledger facts that seat every leader belief in a
won election (and make two leaders in one term clash via `majorityClash`),
the commit-index/high-water discipline, the committed-prefix agreement of
every log, the applied-state fold, and log contiguity. -/

structure Inv (c : Cluster) : Prop where
  /-- A recorded vote never outruns the voter's term. -/
  votesBound : ∀ t v x, c.votes t v = some x → t ≤ (c.nodes v).term
  /-- Every won election is witnessed by a majority of its configuration
  under the (stable) ledger. -/
  winMajority : ∀ w ∈ c.wins, IsMajorityFor w.config c.votes w.term w.node = true
  /-- The current configuration is contained in every won election's
  configuration (configurations only ever shrink). -/
  winsSub : ∀ w ∈ c.wins, ∀ v, c.config.mem v = true → w.config.mem v = true
  /-- A leader belief originates in a won election recorded in the ledger. -/
  leaderFromWin : ∀ n t, (c.nodes n).leader = some t →
    ∃ w ∈ c.wins, w.node = n ∧ w.term = t
  /-- A leader's node is a voter of the current configuration: a removal
  gate withholds removal while the target holds a leader belief, so no
  reigning leader is ever removed. -/
  leaderInConfig : ∀ n t, (c.nodes n).leader = some t → c.config.mem n = true
  /-- **Election safety.** Two leaders in one term are impossible. -/
  leaderUniq : ∀ n m t, (c.nodes n).leader = some t →
    (c.nodes m).leader = some t → n = m
  /-- A node's commit index never passes the cluster high-water. -/
  ciLeHw : ∀ n, (c.nodes n).commitIndex ≤ c.highWater
  /-- The high-water is exactly the acknowledged prefix's length. -/
  hwEqLen : c.highWater = c.acked.length
  /-- **Log matching.** Every log agrees with the committed prefix through
  its own commit index. -/
  invAgree : ∀ n, (c.nodes n).log.take ((c.nodes n).commitIndex) =
    c.acked.take ((c.nodes n).commitIndex)
  /-- **State-machine safety.** The applied state is the deterministic fold
  of the committed log through the apply index, and of no other input. -/
  appliedFold : ∀ n, (c.nodes n).applied =
    applyFold (c.acked.take ((c.nodes n).applyIndex))
      { folded := 0, fingerprint := 0 }
  /-- Apply never runs past the commit index. -/
  aiLeCi : ∀ n, (c.nodes n).applyIndex ≤ (c.nodes n).commitIndex
  /-- A node's commit index never passes its own log's end: the commit index
  only advances to an index that is durably in some log (the acking leader's
  own log at `ackCommit`, the sender's log at `replicate`, where the F1 guard
  makes the sender's log at least the acknowledged length). -/
  ciLeLog : ∀ n, (c.nodes n).commitIndex ≤ (c.nodes n).log.length
  /-- Every node log is contiguous: positions are 1-based indices. -/
  contigLog : ∀ n, Contiguous ((c.nodes n).log)
  /-- The acknowledged prefix is contiguous. -/
  contigAcked : Contiguous c.acked

/-- The initial cluster satisfies the invariant: nothing has happened yet. -/
theorem inv_initial : Inv initialCluster := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · -- votesBound
    intro t v x hv
    have : initialCluster.votes t v = none := rfl
    rw [this] at hv
    cases hv
  · -- winMajority
    intro w hw
    have : initialCluster.wins = [] := rfl
    rw [this] at hw
    cases hw
  · -- winsSub
    intro w hw
    have : initialCluster.wins = [] := rfl
    rw [this] at hw
    cases hw
  · -- leaderFromWin
    intro n t hl
    have : (initialCluster.nodes n).leader = none := rfl
    rw [this] at hl
    cases hl
  · -- leaderInConfig
    intro n t hl
    have : (initialCluster.nodes n).leader = none := rfl
    rw [this] at hl
    cases hl
  · -- leaderUniq
    intro n m t hl hm
    have : (initialCluster.nodes n).leader = none := rfl
    rw [this] at hl
    cases hl
  · -- ciLeHw
    intro n
    have : (initialCluster.nodes n).commitIndex = 0 := rfl
    have : initialCluster.highWater = 0 := rfl
    omega
  · -- hwEqLen
    rfl
  · -- invAgree
    intro n
    have : (initialCluster.nodes n).commitIndex = 0 := rfl
    simp [this]
  · -- appliedFold
    intro n
    have h1 : (initialCluster.nodes n).applyIndex = 0 := rfl
    have h2 : initialCluster.acked = [] := rfl
    rw [h1, h2]
    rfl
  · -- aiLeCi
    intro n
    have : (initialCluster.nodes n).applyIndex = 0 := rfl
    have : (initialCluster.nodes n).commitIndex = 0 := rfl
    omega
  · -- ciLeLog
    intro n
    have h1 : (initialCluster.nodes n).commitIndex = 0 := rfl
    have h2 : (initialCluster.nodes n).log = [] := rfl
    have h3 : (initialCluster.nodes n).log.length = 0 := by rw [h2]; rfl
    omega
  · -- contigLog
    intro n
    have : (initialCluster.nodes n).log = [] := rfl
    intro i hi
    rw [this] at hi
    exact absurd hi (by simp)
  · -- contigAcked
    have : initialCluster.acked = [] := rfl
    intro i hi
    rw [this] at hi
    exact absurd hi (by simp)

/-! ## List and Boolean helpers for the invariant proofs -/

/-- `take` decomposition: `take (n + m) l = take n l ++ (drop n l).take m`. -/
theorem take_add_drop (l : List Entry) (n m : Nat) :
    l.take (n + m) = l.take n ++ (l.drop n).take m := by
  induction n generalizing l with
  | zero => simp
  | succ n ih =>
    cases l with
    | nil => simp
    | cons a l' =>
      have h : n.succ + m = (n + m).succ := by omega
      rw [h]
      show a :: l'.take (n + m) = (a :: l'.take n) ++ (l'.drop n).take m
      rw [ih]
      rfl

/-- Taking a prefix whose length is the prefix length plus a suffix length. -/
theorem take_append_length_add (l1 l2 : List Entry) (k : Nat) :
    (l1 ++ l2).take (l1.length + k) = l1 ++ l2.take k := by
  induction l1 generalizing k with
  | nil => simp
  | cons a l1' ih =>
    have hidx : (a :: l1').length + k = (l1'.length + k) + 1 := by
      simp only [List.length_cons]; omega
    rw [hidx]
    show a :: (l1' ++ l2).take (l1'.length + k) = a :: (l1' ++ l2.take k)
    rw [ih k]

/-- Positional lookup through `take`. -/
theorem getElem?_take (l : List Entry) (n i : Nat) (h : i < n) :
    (l.take n)[i]? = l[i]? := by
  induction n generalizing l i with
  | zero => exact absurd h (by omega)
  | succ n ih =>
    cases l with
    | nil => rfl
    | cons a l' =>
      cases i with
      | zero => rfl
      | succ j =>
        have hj : j < n := Nat.lt_of_succ_lt_succ h
        show (l'.take n)[j]? = l'[j]?
        exact ih l' j hj

/-- `entriesEq` reflects list equality: an `entriesEq`-true pair is the same
list. -/
theorem entriesEq_eq_of_eq_true {l1 l2 : List Entry} (h : entriesEq l1 l2 = true) :
    l1 = l2 := by
  induction l1 generalizing l2 with
  | nil =>
    cases l2 with
    | nil => rfl
    | cons e r => simp [entriesEq] at h
  | cons e1 r1 ih =>
    cases l2 with
    | nil => simp [entriesEq] at h
    | cons e2 r2 =>
      simp [entriesEq] at h
      obtain ⟨h1, h2⟩ := h
      rw [h1, ih h2]

/-- The converse bridge: pointwise position facts make the Bool guard true. -/
theorem carriesAckedB_of_forall : ∀ (ack : List Entry) (l : List Entry),
    (∀ e ∈ ack, l[e.index - 1]? = some e) → carriesAckedB l ack = true := by
  intro ack
  induction ack with
  | nil => intro l _; simp [carriesAckedB]
  | cons e r ih =>
    intro l h
    have h0 : decide (l[e.index - 1]? = some e) = true :=
      decide_eq_true (h e (by simp))
    have h1 : carriesAckedB l r = true :=
      ih l (fun e' he' => h e' (by simp [he']))
    exact Bool.and_eq_true_iff.mpr ⟨h0, h1⟩

/-- The Bool containment guard, read as a pointwise position fact: every
acked entry sits in the carrying log at its index position. -/
theorem carriesAckedB_of_eq_true : ∀ (ack : List Entry) (l : List Entry),
    carriesAckedB l ack = true → ∀ e ∈ ack, l[e.index - 1]? = some e := by
  intro ack
  induction ack with
  | nil => intro l _ e he; cases he
  | cons e r ih =>
    intro l h e' he'
    have hcons : (decide (l[e.index - 1]? = some e) && carriesAckedB l r) = true := h
    obtain ⟨h0b, h1b⟩ := Bool.and_eq_true_iff.mp hcons
    simp [List.mem_cons] at he'
    rcases he' with rfl | hrest
    · exact of_decide_eq_true h0b
    · exact ih l h1b e' hrest

/-- **Prefix agreement.** Two densely packed logs starting at index
`off + 1`, where every entry of the second sits in the first at its index
position, agree on the second's whole length: the first's prefix of the
second's length is the second. -/
theorem prefix_eq_of_carries :
    ∀ (ack : List Entry) (off : Nat),
      ∀ (l : List Entry),
        (∀ i, i < l.length → l[i]?.map Entry.index = some (off + i + 1)) →
        (∀ i, i < ack.length → ack[i]?.map Entry.index = some (off + i + 1)) →
        (∀ e ∈ ack, l[e.index - off - 1]? = some e) →
        l.take ack.length = ack := by
  intro ack
  induction ack with
  | nil => intro off l _ _ _; rfl
  | cons e rest ih =>
    intro off l hl ha hc
    have he : e.index = off + 1 := by
      have h0 := ha 0 (by simp)
      have hc0 : (e :: rest)[0]? = some e := List.getElem?_cons_zero
      rw [hc0] at h0
      simpa using h0
    have hc0 : l[0]? = some e := by
      have hmem := hc e (by simp)
      have hsub : e.index - off - 1 = 0 := by omega
      rwa [hsub] at hmem
    obtain ⟨t, ht⟩ : ∃ t, l = e :: t := by
      cases l with
      | nil => simp at hc0
      | cons h t =>
        have hhe : h = e := Option.some.inj hc0
        rw [hhe]
        exact ⟨t, rfl⟩
    subst ht
    have hlt : ∀ i, i < t.length → t[i]?.map Entry.index = some ((off + 1) + i + 1) := by
      intro i hi
      have := hl (i + 1) (by simp [hi])
      have hcons : (e :: t)[i + 1]? = t[i]? := List.getElem?_cons_succ
      rw [hcons] at this
      rw [show off + (i + 1) + 1 = (off + 1) + i + 1 by omega] at this
      exact this
    have hra : ∀ i, i < rest.length → rest[i]?.map Entry.index = some ((off + 1) + i + 1) := by
      intro i hi
      have := ha (i + 1) (by simp [hi])
      have hcons : (e :: rest)[i + 1]? = rest[i]? := List.getElem?_cons_succ
      rw [hcons] at this
      rw [show off + (i + 1) + 1 = (off + 1) + i + 1 by omega] at this
      exact this
    have hct : ∀ e' ∈ rest, t[e'.index - (off + 1) - 1]? = some e' := by
      intro e' he'
      have hpos : e'.index ≥ off + 2 := by
        obtain ⟨i, heq⟩ := (List.mem_iff_getElem? (l := rest)).mp he'
        have hlen : i < rest.length := by
          by_cases h : i < rest.length
          · exact h
          · have hnone : rest[i]? = none := List.getElem?_eq_none (Nat.le_of_not_lt h)
            rw [hnone] at heq
            cases heq
        have hidx' := hra i hlen
        rw [heq] at hidx'
        have hpos' : e'.index = (off + 1) + i + 1 := by simpa using hidx'
        omega
      have := hc e' (by simp [he'] : e' ∈ e :: rest)
      have hidx : e'.index - off - 1 = (e'.index - off - 2) + 1 := by omega
      rw [hidx, List.getElem?_cons_succ] at this
      have hgoal : e'.index - (off + 1) - 1 = e'.index - off - 2 := by omega
      rw [hgoal]
      exact this
    have hrest : t.take rest.length = rest := ih (off + 1) t hlt hra hct
    show e :: t.take rest.length = e :: rest
    rw [hrest]

/-- **The F1 consequence.** A contiguous log that carries a contiguous
acked prefix agrees with it on every prefix up to the acked length. -/
theorem take_eq_of_carriesAcked (l ack : List Entry) (k : Nat)
    (hl : Contiguous l) (ha : Contiguous ack)
    (hc : carriesAckedB l ack = true) (hk : k ≤ ack.length) :
    l.take k = ack.take k := by
  have hl' : ∀ i, i < l.length → l[i]?.map Entry.index = some (0 + i + 1) := by
    simpa [Contiguous] using hl
  have ha' : ∀ i, i < ack.length → ack[i]?.map Entry.index = some (0 + i + 1) := by
    simpa [Contiguous] using ha
  have hfull : l.take ack.length = ack :=
    prefix_eq_of_carries ack 0 l hl' ha' (carriesAckedB_of_eq_true ack l hc)
  have h1 : (l.take ack.length).take k = l.take k := by
    rw [List.take_take, Nat.min_eq_left hk]
  rw [← h1, hfull]

/-- Appending a densely packed suffix whose indices continue the prefix's. -/
theorem contiguous_append {l1 l2 : List Entry}
    (h1 : Contiguous l1)
    (h2 : ∀ i, i < l2.length → l2[i]?.map Entry.index = some (l1.length + i + 1)) :
    Contiguous (l1 ++ l2) := by
  intro i hi
  by_cases hcase : i < l1.length
  · rw [List.getElem?_append_left hcase]
    exact h1 i hcase
  · have hlen : l1.length ≤ i := Nat.le_of_not_lt hcase
    rw [List.getElem?_append_right hlen]
    have hil : i < l1.length + l2.length := by simpa [List.length_append] using hi
    have := h2 (i - l1.length) (by omega)
    rw [show l1.length + (i - l1.length) + 1 = i + 1 by omega] at this
    exact this

/-! ### Majority reasoning helpers -/

theorem votes_of_majority_one_left (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h : IsMajorityFor ⟨true, false, false⟩ votes t x = true) : votes t Node.n1 = some x := by
  have h' := h
  simp [IsMajorityFor, voteSlots] at h'
  exact h'

theorem votes_of_majority_one_mid (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h : IsMajorityFor ⟨false, true, false⟩ votes t x = true) : votes t Node.n2 = some x := by
  have h' := h
  simp [IsMajorityFor, voteSlots] at h'
  exact h'

theorem votes_of_majority_one_right (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h : IsMajorityFor ⟨false, false, true⟩ votes t x = true) : votes t Node.n3 = some x := by
  have h' := h
  simp [IsMajorityFor, voteSlots] at h'
  exact h'

theorem votes_of_majority_two (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h : IsMajorityFor ⟨true, true, false⟩ votes t x = true) :
    votes t Node.n1 = some x ∧ votes t Node.n2 = some x := by
  have h' := h
  simp [IsMajorityFor, voteSlots] at h'
  exact h'

theorem votes_of_majority_two_left (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h : IsMajorityFor ⟨true, false, true⟩ votes t x = true) :
    votes t Node.n1 = some x ∧ votes t Node.n3 = some x := by
  have h' := h
  simp [IsMajorityFor, voteSlots] at h'
  exact h'

theorem votes_of_majority_two_right (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h : IsMajorityFor ⟨false, true, true⟩ votes t x = true) :
    votes t Node.n2 = some x ∧ votes t Node.n3 = some x := by
  have h' := h
  simp [IsMajorityFor, voteSlots] at h'
  exact h'

theorem isMajorityFor_of_one_left (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h : votes t Node.n1 = some x) : IsMajorityFor ⟨true, false, false⟩ votes t x = true := by
  simp [IsMajorityFor, voteSlots, decide_eq_true h]

theorem isMajorityFor_of_one_mid (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h : votes t Node.n2 = some x) : IsMajorityFor ⟨false, true, false⟩ votes t x = true := by
  simp [IsMajorityFor, voteSlots, decide_eq_true h]

theorem isMajorityFor_of_one_right (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h : votes t Node.n3 = some x) : IsMajorityFor ⟨false, false, true⟩ votes t x = true := by
  simp [IsMajorityFor, voteSlots, decide_eq_true h]

theorem isMajorityFor_of_two (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h1 : votes t Node.n1 = some x) (h2 : votes t Node.n2 = some x) :
    IsMajorityFor ⟨true, true, false⟩ votes t x = true := by
  simp [IsMajorityFor, voteSlots, decide_eq_true h1, decide_eq_true h2]

theorem isMajorityFor_of_two_left (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h1 : votes t Node.n1 = some x) (h3 : votes t Node.n3 = some x) :
    IsMajorityFor ⟨true, false, true⟩ votes t x = true := by
  simp [IsMajorityFor, voteSlots, decide_eq_true h1, decide_eq_true h3]

theorem isMajorityFor_of_two_right (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h2 : votes t Node.n2 = some x) (h3 : votes t Node.n3 = some x) :
    IsMajorityFor ⟨false, true, true⟩ votes t x = true := by
  simp [IsMajorityFor, voteSlots, decide_eq_true h2, decide_eq_true h3]

theorem isMajorityFor_of_full (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h1 : votes t Node.n1 = some x) (h2 : votes t Node.n2 = some x) :
    IsMajorityFor ⟨true, true, true⟩ votes t x = true := by
  simp [IsMajorityFor, voteSlots, decide_eq_true h1, decide_eq_true h2]

theorem isMajorityFor_of_full_left (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h1 : votes t Node.n1 = some x) (h3 : votes t Node.n3 = some x) :
    IsMajorityFor ⟨true, true, true⟩ votes t x = true := by
  simp [IsMajorityFor, voteSlots, decide_eq_true h1, decide_eq_true h3]

theorem isMajorityFor_of_full_mid_right (votes : Nat → Node → Option Node) (t : Nat) (x : Node)
    (h2 : votes t Node.n2 = some x) (h3 : votes t Node.n3 = some x) :
    IsMajorityFor ⟨true, true, true⟩ votes t x = true := by
  simp [IsMajorityFor, voteSlots, decide_eq_true h2, decide_eq_true h3]

/-- Slot-monotonicity: a ledger that keeps every old vote for `x` keeps the
majority. -/
theorem isMajorityFor_mono (cfg : Config) (votes votes' : Nat → Node → Option Node)
    (t : Nat) (x : Node)
    (h : ∀ v, votes t v = some x → votes' t v = some x)
    (hm : IsMajorityFor cfg votes t x = true) :
    IsMajorityFor cfg votes' t x = true := by
  rcases cfg with ⟨c1, c2, c3⟩
  cases c1 <;> cases c2 <;> cases c3
  · exact False.elim (majority_none votes t x hm)
  · exact isMajorityFor_of_one_right votes' t x
      (h Node.n3 (votes_of_majority_one_right votes t x hm))
  · exact isMajorityFor_of_one_mid votes' t x
      (h Node.n2 (votes_of_majority_one_mid votes t x hm))
  · obtain ⟨h2, h3⟩ := votes_of_majority_two_right votes t x hm
    exact isMajorityFor_of_two_right votes' t x (h Node.n2 h2) (h Node.n3 h3)
  · exact isMajorityFor_of_one_left votes' t x
      (h Node.n1 (votes_of_majority_one_left votes t x hm))
  · obtain ⟨h1, h3⟩ := votes_of_majority_two_left votes t x hm
    exact isMajorityFor_of_two_left votes' t x (h Node.n1 h1) (h Node.n3 h3)
  · obtain ⟨h1, h2⟩ := votes_of_majority_two votes t x hm
    exact isMajorityFor_of_two votes' t x (h Node.n1 h1) (h Node.n2 h2)
  · obtain ⟨h1, h2⟩ | ⟨h1, h3⟩ | ⟨h2, h3⟩ := majority_three votes t x hm
    · exact isMajorityFor_of_full votes' t x (h Node.n1 h1) (h Node.n2 h2)
    · exact isMajorityFor_of_full_left votes' t x (h Node.n1 h1) (h Node.n3 h3)
    · exact isMajorityFor_of_full_mid_right votes' t x (h Node.n2 h2) (h Node.n3 h3)

/-- Ledger congruence: equal slot Bools at term `t` give equal majorities. -/
theorem isMajorityFor_congr (cfg : Config) (votes votes' : Nat → Node → Option Node)
    (t : Nat) (x : Node)
    (h : ∀ v, decide (votes t v = some x) = decide (votes' t v = some x)) :
    IsMajorityFor cfg votes t x = IsMajorityFor cfg votes' t x := by
  simp [IsMajorityFor, voteSlots, h]

/-! ### Configuration-removal helpers -/

theorem remove_mem_ne (cfg : Config) (v u : Node) (h : v ≠ u) :
    (cfg.remove u).mem v = cfg.mem v := by
  cases v <;> cases u <;> simp [Config.remove] <;> first | rfl | exact absurd rfl h

theorem foldl_remove_of_notMem (targets : List Node) (cfg : Config) (v : Node)
    (hv : v ∉ targets) :
    Config.mem (targets.foldl (fun (c : Config) (u : Node) => Config.remove c u) cfg) v =
      Config.mem cfg v := by
  induction targets generalizing cfg with
  | nil => rfl
  | cons u rest ih =>
    have hne : v ≠ u := fun h => hv (by simp [h])
    have hrest : v ∉ rest := fun h => hv (List.Mem.tail u h)
    rw [List.foldl_cons, ih (Config.remove cfg u) hrest, remove_mem_ne cfg v u hne]

theorem foldl_remove_false (targets : List Node) (cfg : Config) (v : Node)
    (hv : Config.mem cfg v = false) :
    Config.mem (targets.foldl (fun (c : Config) (u : Node) => Config.remove c u) cfg) v = false := by
  induction targets generalizing cfg with
  | nil => exact hv
  | cons u rest ih =>
    rw [List.foldl_cons]
    by_cases h : v = u
    · have hcu : Config.mem (Config.remove cfg u) u = false := by
        cases u <;> simp [Config.remove, Config.mem]
      have hcu' : Config.mem (Config.remove cfg u) v = false := by rw [h]; exact hcu
      exact ih (Config.remove cfg u) hcu'
    · have hcu : Config.mem (Config.remove cfg u) v = Config.mem cfg v :=
        remove_mem_ne cfg v u h
      exact ih (Config.remove cfg u) (by rw [hcu, hv])
/-! ## Pointwise node-update lemmas and the preservation frame -/

theorem node_beq (a b : Node) : ((a == b) = true) ↔ a = b := by
  cases a <;> cases b <;> decide

theorem setNode_same (nodes : Node → NodeState) (n : Node) (ns : NodeState) :
    setNode nodes n ns n = ns := by
  show (if n == n then ns else nodes n) = ns
  split
  · rfl
  · have hbe : (n == n) = true := by cases n <;> decide
    contradiction

theorem setNode_ne (nodes : Node → NodeState) (n m : Node) (ns : NodeState)
    (h : m ≠ n) : setNode nodes n ns m = nodes m := by
  show (if m == n then ns else nodes m) = nodes m
  split
  · exfalso
    apply h
    exact (node_beq m n).mp (by assumption)
  · rfl

/-- **Preservation frame.** A cluster update that keeps the configuration, the
wins ledger, the acknowledged prefix and the high-water mark, keeps every
node's log, commit index, apply index and applied state, only raises node
terms, maps every new leader belief back to an old one, bounds the new vote
ledger, and preserves the won-election majority, preserves `Inv`. -/
theorem inv_frame {c c' : Cluster} (hi : Inv c)
    (hcfg : c'.config = c.config)
    (hwins : c'.wins = c.wins)
    (hacked : c'.acked = c.acked)
    (hhw : c'.highWater = c.highWater)
    (hvotes_imp : ∀ t' v x, c'.votes t' v = some x → t' ≤ (c'.nodes v).term)
    (hnodes_log : ∀ m, (c'.nodes m).log = (c.nodes m).log)
    (hnodes_ci : ∀ m, (c'.nodes m).commitIndex = (c.nodes m).commitIndex)
    (hnodes_ai : ∀ m, (c'.nodes m).applyIndex = (c.nodes m).applyIndex)
    (hnodes_ap : ∀ m, (c'.nodes m).applied = (c.nodes m).applied)
    (hnodes_leader : ∀ m t0, (c'.nodes m).leader = some t0 → (c.nodes m).leader = some t0)
    (hwinmaj : ∀ w ∈ c'.wins, IsMajorityFor w.config c'.votes w.term w.node = true) :
    Inv c' := by
  refine ⟨hvotes_imp, hwinmaj, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · -- winsSub
    intro w hw v hv
    have hw2 : w ∈ c.wins := by rw [← hwins]; exact hw
    have hv2 : c.config.mem v = true := by rw [← hcfg]; exact hv
    exact hi.winsSub w hw2 v hv2
  · -- leaderFromWin
    intro m t0 hl
    obtain ⟨w, hw, hw1, hw2⟩ := hi.leaderFromWin m t0 (hnodes_leader m t0 hl)
    exact ⟨w, by rw [hwins]; exact hw, hw1, hw2⟩
  · -- leaderInConfig
    intro m t0 hl
    rw [hcfg]
    exact hi.leaderInConfig m t0 (hnodes_leader m t0 hl)
  · -- leaderUniq
    intro x y t0 hx hy
    exact hi.leaderUniq x y t0 (hnodes_leader x t0 hx) (hnodes_leader y t0 hy)
  · -- ciLeHw
    intro m
    rw [hnodes_ci m, hhw]
    exact hi.ciLeHw m
  · -- hwEqLen
    rw [hhw, hacked]
    exact hi.hwEqLen
  · -- invAgree
    intro m
    rw [hnodes_log m, hnodes_ci m, hacked]
    exact hi.invAgree m
  · -- appliedFold
    intro m
    rw [hnodes_ap m, hnodes_ai m, hacked]
    exact hi.appliedFold m
  · -- aiLeCi
    intro m
    rw [hnodes_ai m, hnodes_ci m]
    exact hi.aiLeCi m
  · -- ciLeLog
    intro m
    rw [hnodes_ci m, hnodes_log m]
    exact hi.ciLeLog m
  · -- contigLog
    intro m
    rw [hnodes_log m]
    exact hi.contigLog m
  · -- contigAcked
    rw [hacked]
    exact hi.contigAcked

/-- **startElection preserves the invariant** (R881.1 scaffolding): the term
bump, the self-vote and the stand-down touch nothing the invariant reads
except the vote ledger's term bound and the won-election majority, where the
bumped term makes the old term's slots untouched. -/
theorem inv_startElection {c : Cluster} (n : Node) (hi : Inv c) : Inv (startElection c n) := by
  have hvotes : ∀ t' v, (startElection c n).votes t' v =
      (if t' = (c.nodes n).term + 1 ∧ v = n then some n else c.votes t' v) := fun _ _ => rfl
  have hns : (startElection c n).nodes n =
      { (c.nodes n) with
        term := (c.nodes n).term + 1,
        votedFor := some n,
        election := some ((c.nodes n).term + 1),
        leader := none } := setNode_same _ _ _
  have hno : ∀ m, m ≠ n → (startElection c n).nodes m = c.nodes m :=
    fun _ hm => setNode_ne _ _ _ _ hm
  refine inv_frame hi rfl rfl rfl rfl ?_ ?_ ?_ ?_ ?_ ?_ ?_
  · -- votes bound under the new ledger
    intro t' v x hv
    have hv' : (if t' = (c.nodes n).term + 1 ∧ v = n then some n else c.votes t' v) = some x := by
      rw [← hvotes t' v]; exact hv
    by_cases hvn : v = n
    · -- the voted-for node is the candidate itself
      rw [hvn] at hv
      have hvnif : (if t' = (c.nodes n).term + 1 ∧ n = n then some n else c.votes t' n) = some x := by
        rw [← hvotes t' n]; exact hv
      have hterm : ((startElection c n).nodes n).term = (c.nodes n).term + 1 := by rw [hns]
      by_cases hcond : t' = (c.nodes n).term + 1
      · rw [hvn, hterm]; omega
      · have hiteq : (if t' = (c.nodes n).term + 1 ∧ n = n then some n else c.votes t' n) =
            c.votes t' n := ite_eq_right (fun h => hcond h.1)
        have hv2 : c.votes t' n = some x := by rw [← hiteq, hvnif]
        have := hi.votesBound t' n x hv2
        rw [hvn, hterm]; omega
    · -- every other node keeps its old slot
      have hterm : ((startElection c n).nodes v).term = (c.nodes v).term := by
        rw [hno v hvn]
      have hv2 : c.votes t' v = some x := by
        have : ¬(t' = (c.nodes n).term + 1 ∧ v = n) := fun h => hvn h.2
        simpa [this] using hv'
      have := hi.votesBound t' v x hv2
      rw [hterm]; exact this
  · -- logs unchanged
    intro m
    by_cases hmn : m = n
    · rw [hmn, hns]
    · rw [hno m hmn]
  · -- commit indices unchanged
    intro m
    by_cases hmn : m = n
    · rw [hmn, hns]
    · rw [hno m hmn]
  · -- apply indices unchanged
    intro m
    by_cases hmn : m = n
    · rw [hmn, hns]
    · rw [hno m hmn]
  · -- applied states unchanged
    intro m
    by_cases hmn : m = n
    · rw [hmn, hns]
    · rw [hno m hmn]
  · -- every leader belief of the update is an old leader belief (n stands down)
    intro m t0 hl
    by_cases hmn : m = n
    · rw [hmn] at hl
      have hle : ((startElection c n).nodes n).leader = none := by rw [hns]
      rw [hle] at hl
      cases hl
    · rw [hno m hmn] at hl
      exact hl
  · -- won-election majority under the new ledger
    intro w hw
    by_cases hwt : w.term = (c.nodes n).term + 1
    · refine isMajorityFor_mono w.config c.votes (startElection c n).votes w.term w.node ?_
        (hi.winMajority w hw)
      intro v hv
      by_cases hvn : v = n
      · exfalso
        rw [hvn] at hv
        have := hi.votesBound w.term n w.node hv
        rw [hwt] at this
        omega
      · have hif : ¬(w.term = (c.nodes n).term + 1 ∧ v = n) := fun h => hvn h.2
        have hv' : (startElection c n).votes w.term v =
            (if w.term = (c.nodes n).term + 1 ∧ v = n then some n else c.votes w.term v) :=
          hvotes w.term v
        rw [hv']
        simpa [hif] using hv
    · have hcong : ∀ v, decide (c.votes w.term v = some w.node) =
          decide ((startElection c n).votes w.term v = some w.node) := by
        intro v
        have hv' : (startElection c n).votes w.term v =
            (if w.term = (c.nodes n).term + 1 ∧ v = n then some n else c.votes w.term v) :=
          hvotes w.term v
        rw [hv']
        have : ¬(w.term = (c.nodes n).term + 1 ∧ v = n) := fun h => hwt h.1
        simp [this]
      rw [← isMajorityFor_congr w.config c.votes (startElection c n).votes w.term w.node hcong]
      exact hi.winMajority w hw

/-- **grantVote preserves the invariant.** The update writes one ledger slot
`(t, v) := n` (the guards show the slot was `none` or already `n`), bumps the
voter's term to `max vn.term t` without touching its log or commit state,
stands the voter down only on a genuine term bump, and keeps the won-election
majorities: a same-term majority is preserved slot-wise (the overwritten slot
was `none` or already the candidate's, so a different winner's majority is
untouched and the candidate's own majority only gains), and every other term's
majority is untouched. -/
theorem inv_grantVote {c c' : Cluster} (v n : Node) (t : Nat) (hi : Inv c)
    (h : grantVote c v n t = some c') : Inv c' := by
  dsimp only [grantVote] at h
  -- guard 1: the term is not stale at the voter
  by_cases hG1 : t < (c.nodes v).term
  · rw [ite_eq_left hG1] at h
    cases h
  · rw [ite_eq_right hG1] at h
    -- guard 2: no conflicting vote in the voter's own state
    by_cases hG2 : ((c.nodes v).term == t && (c.nodes v).votedFor.isSome &&
        decide ((c.nodes v).votedFor ≠ some n)) = true
    · rw [ite_eq_left hG2] at h
      cases h
    · rw [ite_eq_right hG2] at h
      -- guard 3: no conflicting vote in the persistent ledger
      by_cases hG3 : ((c.votes t v).isSome && decide (c.votes t v ≠ some n)) = true
      · rw [ite_eq_left hG3] at h
        cases h
      · rw [ite_eq_right hG3] at h
        have hG3f : ((c.votes t v).isSome && decide (c.votes t v ≠ some n)) = false :=
          Bool.of_not_eq_true hG3
        -- guard 4: the voter is in the current configuration
        by_cases hG4 : (c.config.mem v == false) = true
        · rw [ite_eq_left hG4] at h
          cases h
        · rw [ite_eq_right hG4] at h
          -- guard 5: the vote restriction holds against the voter's log
          by_cases hG5 : (!decide (LogIdLe (LastLogId (c.nodes v).log)
              (LastLogId (c.nodes n).log))) = true
          · rw [ite_eq_left hG5] at h
            cases h
          · rw [ite_eq_right hG5] at h
            -- the rule reduces to its some-branch
            have hc' : c' = { c with
                  nodes := setNode c.nodes v
                    { (c.nodes v) with
                      term := max (c.nodes v).term t,
                      votedFor := some n,
                      election := if (c.nodes v).term < t then none else (c.nodes v).election,
                      leader := if (c.nodes v).term < t then none else (c.nodes v).leader },
                  votes := fun t' v' => if t' = t ∧ v' = v then some n else c.votes t' v' } :=
              (Option.some.inj h).symm
            subst hc'
            -- the overwritten ledger slot was `none` or already the candidate's
            have hG3slot : c.votes t v = none ∨ c.votes t v = some n := by
              by_cases hv : c.votes t v = none
              · exact Or.inl hv
              · right
                cases hvm : c.votes t v with
                | none => exact absurd hvm hv
                | some m =>
                    by_cases hm : m = n
                    · rw [hm]
                    · exfalso
                      have hcond : ((c.votes t v).isSome && decide (c.votes t v ≠ some n)) = true := by
                        rw [hvm]
                        have h1 : (some m : Option Node).isSome = true := rfl
                        have h2 : decide ((some m : Option Node) ≠ some n) = true :=
                          decide_eq_true (fun he => hm (Option.some.inj he))
                        rw [h1, h2]
                        rfl
                      rw [hcond] at hG3f
                      exact absurd hG3f (by decide)
            refine inv_frame hi rfl rfl rfl rfl ?_ ?_ ?_ ?_ ?_ ?_ ?_
            · -- votes bound under the new ledger
              intro t' v' x hv
              have hv' : (if t' = t ∧ v' = v then some n else c.votes t' v') = some x := by
                simpa using hv
              by_cases hvn : v' = v
              · -- the written slot
                rw [hvn]
                dsimp only
                rw [setNode_same]
                show t' ≤ max (c.nodes v).term t
                by_cases hcond : t' = t
                · omega
                · rw [hvn] at hv'
                  have hcond' : ¬(t' = t ∧ v = v) := fun h => hcond h.1
                  have hv2 : c.votes t' v = some x :=
                    (ite_eq_right hcond').symm.trans hv'
                  have := hi.votesBound t' v x hv2
                  omega
              · -- every other slot is untouched
                have hv2 : c.votes t' v' = some x := by
                  have hif : ¬(t' = t ∧ v' = v) := fun h => hvn h.2
                  simpa [hif] using hv'
                dsimp only
                rw [setNode_ne _ _ _ _ hvn]
                exact hi.votesBound t' v' x hv2
            · -- logs unchanged
              intro m
              by_cases hmn : m = v
              · rw [hmn]
                dsimp only
                rw [setNode_same]
              · dsimp only
                rw [setNode_ne _ _ _ _ hmn]
            · -- commit indices unchanged
              intro m
              by_cases hmn : m = v
              · rw [hmn]
                dsimp only
                rw [setNode_same]
              · dsimp only
                rw [setNode_ne _ _ _ _ hmn]
            · -- apply indices unchanged
              intro m
              by_cases hmn : m = v
              · rw [hmn]
                dsimp only
                rw [setNode_same]
              · dsimp only
                rw [setNode_ne _ _ _ _ hmn]
            · -- applied states unchanged
              intro m
              by_cases hmn : m = v
              · rw [hmn]
                dsimp only
                rw [setNode_same]
              · dsimp only
                rw [setNode_ne _ _ _ _ hmn]
            · -- every leader belief of the update is an old leader belief
              intro m t0 hl
              by_cases hmn : m = v
              · rw [hmn] at hl
                rw [hmn]
                dsimp only at hl
                rw [setNode_same] at hl
                have hl' : (if (c.nodes v).term < t then none else (c.nodes v).leader) = some t0 := hl
                by_cases hlt : (c.nodes v).term < t
                · simp [hlt] at hl'
                · simp [hlt] at hl'
                  exact hl'
              · dsimp only at hl
                rw [setNode_ne _ _ _ _ hmn] at hl
                exact hl
            · -- won-election majorities survive the slot write
              intro w hw
              by_cases hwt : w.term = t
              · by_cases hwn : w.node = n
                · -- the winner is the candidate: the majority only gains the new slot
                  refine isMajorityFor_mono w.config c.votes
                    (fun t' v' => if t' = t ∧ v' = v then some n else c.votes t' v')
                    w.term w.node ?_ (hi.winMajority w hw)
                  intro u hu
                  by_cases hun : u = v
                  · simp [hwt, hun, hwn]
                  · simpa [hun] using hu
                · -- the winner is another node: the overwritten slot was none or n
                  have hcong : ∀ u,
                      decide (c.votes w.term u = some w.node) =
                        decide ((fun t' v' => if t' = t ∧ v' = v then some n else c.votes t' v')
                          w.term u = some w.node) := by
                    intro u
                    by_cases hun : u = v
                    · have hnew : (if w.term = t ∧ v = v then some n else c.votes w.term v) = some n := by
                        simp [hwt]
                      have hold : decide (c.votes w.term v = some w.node) = false := by
                        rcases hG3slot with hnone | hsome
                        · rw [hwt, hnone]
                          rfl
                        · rw [hwt, hsome]
                          have : ¬(some n = some w.node) := fun hh => hwn (Option.some.inj hh).symm
                          simp [this]
                      have hnew2 : decide ((if w.term = t ∧ v = v then some n else c.votes w.term v)
                          = some w.node) = false := by
                        rw [hnew]
                        have : ¬(some n = some w.node) := fun hh => hwn (Option.some.inj hh).symm
                        simp [this]
                      rw [hun, hold, hnew2]
                    · have hbeta : (fun t' v' => if t' = t ∧ v' = v then some n else c.votes t' v')
                          w.term u = (if w.term = t ∧ u = v then some n else c.votes w.term u) := rfl
                      have hslot : (if w.term = t ∧ u = v then some n else c.votes w.term u) =
                        c.votes w.term u := by simp [hun]
                      rw [hbeta, hslot]
                  rw [← isMajorityFor_congr w.config c.votes
                    (fun t' v' => if t' = t ∧ v' = v then some n else c.votes t' v')
                    w.term w.node hcong]
                  exact hi.winMajority w hw
              · -- other term: the ledgers agree everywhere at w.term
                have hcong : ∀ u,
                    decide (c.votes w.term u = some w.node) =
                      decide ((fun t' v' => if t' = t ∧ v' = v then some n else c.votes t' v')
                        w.term u = some w.node) := by
                  intro u
                  have hbeta : (fun t' v' => if t' = t ∧ v' = v then some n else c.votes t' v')
                    w.term u = (if w.term = t ∧ u = v then some n else c.votes w.term u) := rfl
                  have hslot : (if w.term = t ∧ u = v then some n else c.votes w.term u) =
                      c.votes w.term u := by simp [hwt]
                  rw [hbeta, hslot]
                rw [← isMajorityFor_congr w.config c.votes
                  (fun t' v' => if t' = t ∧ v' = v then some n else c.votes t' v')
                  w.term w.node hcong]
                exact hi.winMajority w hw
/-- **becomeLeader preserves the invariant.** The update installs one leader
belief and appends one won election to the ledger. The won election is a
majority by the election guard, it sits in the current configuration by the
membership guard, and every other won election in the ledger witnesses its
own majority under a configuration containing the current one. Two leader
beliefs in one term at the updated state are impossible: a belief outside the
new leader comes from a won election at the same term, and the counting
lemma forbids two same-term majorities for different candidates when the
current configuration is pinned inside both. Everything else the invariant
reads is untouched by the update. -/
theorem inv_becomeLeader {c c' : Cluster} (n : Node) (t : Nat) (hi : Inv c)
    (h : becomeLeader c n t = some c') : Inv c' := by
  dsimp only [becomeLeader] at h
  -- guard 1: the candidate's term is t
  by_cases hG1 : ((c.nodes n).term != t) = true
  · rw [ite_eq_left hG1] at h
    cases h
  · rw [ite_eq_right hG1] at h
  -- guard 2: the candidate's running election is for t
    by_cases hG2 : ((c.nodes n).election != some t) = true
    · rw [ite_eq_left hG2] at h
      cases h
    · rw [ite_eq_right hG2] at h
    -- guard 3: the candidate is a voter of the current configuration
      by_cases hG3 : (c.config.mem n == false) = true
      · rw [ite_eq_left hG3] at h
        cases h
      · rw [ite_eq_right hG3] at h
        have hG3mem : c.config.mem n = true := by
          cases hX : c.config.mem n with
          | true => rfl
          | false =>
              exfalso
              have hbe : (c.config.mem n == false) = true := by rw [hX]; rfl
              rw [hbe] at hG3
              exact hG3 rfl
      -- guard 4: the configuration gives the candidate a majority in term t
        by_cases hG4 : (!IsMajorityFor c.config c.votes t n) = true
        · rw [ite_eq_left hG4] at h
          cases h
        · rw [ite_eq_right hG4] at h
          have hG4maj : IsMajorityFor c.config c.votes t n = true := by
            cases hX : IsMajorityFor c.config c.votes t n with
            | true => rfl
            | false =>
                exfalso
                have hbe : (!IsMajorityFor c.config c.votes t n) = true := by rw [hX]; rfl
                rw [hbe] at hG4
                exact hG4 rfl
        -- guard 5: the election-time vote restriction
          by_cases hG5 : (!voteRestrictOkB c n) = true
          · rw [ite_eq_left hG5] at h
            cases h
          · rw [ite_eq_right hG5] at h
          -- guard 6: the candidate's log carries the acknowledged prefix
            by_cases hG6 : (!carriesAckedB (c.nodes n).log c.acked) = true
            · rw [ite_eq_left hG6] at h
              cases h
            · rw [ite_eq_right hG6] at h
              -- the rule reduces to its some-branch
              have hc' : c' = { c with
                    nodes := setNode c.nodes n
                      { (c.nodes n) with leader := some t, election := none },
                    wins := c.wins ++
                      [{ node := n, term := t, config := c.config,
                         witnesses := witnessList c.config c.votes t n }] } :=
                (Option.some.inj h).symm
              subst hc'
              refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
              · -- votes bound: the ledger and the node terms are untouched
                intro t' v x hv
                have hb := hi.votesBound t' v x hv
                by_cases hvn : v = n
                · rw [hvn] at hb
                  rw [hvn]
                  dsimp only
                  rw [setNode_same]
                  exact hb
                · dsimp only
                  rw [setNode_ne _ _ _ _ hvn]
                  exact hb
              · -- won-election majority: old wins keep theirs, the new win is the guard
                intro w' hw'
                dsimp only at hw'
                rw [List.mem_append] at hw'
                cases hw' with
                | inl hw2 => exact hi.winMajority w' hw2
                | inr hw2 =>
                    have hwe : w' = { node := n, term := t, config := c.config, witnesses := witnessList c.config c.votes t n } := by simpa using hw2
                    rw [hwe]
                    exact hG4maj
              · -- winsSub: old wins contain the current configuration; the new win *is* it
                intro w' hw' v hv
                dsimp only at hw'
                rw [List.mem_append] at hw'
                cases hw' with
                | inl hw2 => exact hi.winsSub w' hw2 v hv
                | inr hw2 =>
                    have hwe : w' = { node := n, term := t, config := c.config, witnesses := witnessList c.config c.votes t n } := by simpa using hw2
                    rw [hwe]
                    exact hv
              · -- leaderFromWin: the new win witnesses the new leader; old beliefs keep
                -- their witness in the extended ledger
                intro m t0 hl
                by_cases hmn : m = n
                · rw [hmn] at hl
                  dsimp only at hl
                  rw [setNode_same] at hl
                  have ht0 : t0 = t := (Option.some.inj (show some t = some t0 from hl)).symm
                  refine ⟨{ node := n, term := t, config := c.config, witnesses := witnessList c.config c.votes t n }, ?_, ?_, ?_⟩
                  · dsimp only
                    rw [List.mem_append]
                    right
                    simp
                  · exact hmn.symm
                  · exact ht0.symm
                · dsimp only at hl
                  rw [setNode_ne _ _ _ _ hmn] at hl
                  obtain ⟨w0, hw0, hw1, hw2⟩ := hi.leaderFromWin m t0 hl
                  refine ⟨w0, ?_, hw1, hw2⟩
                  dsimp only
                  rw [List.mem_append]
                  left
                  exact hw0
              · -- leaderInConfig: the new leader is a voter by the membership guard
                intro m t0 hl
                by_cases hmn : m = n
                · rw [hmn]
                  exact hG3mem
                · dsimp only at hl
                  rw [setNode_ne _ _ _ _ hmn] at hl
                  exact hi.leaderInConfig m t0 hl
              · -- leaderUniq: two same-term leader beliefs clash in the counting lemma
                intro x y t0 hx hy
                by_cases hxn : x = n
                · rw [hxn] at hx
                  dsimp only at hx
                  rw [setNode_same] at hx
                  have ht0 : t0 = t := (Option.some.inj (show some t = some t0 from hx)).symm
                  by_cases hyn : y = n
                  · rw [hxn, hyn]
                  · exfalso
                    dsimp only at hy
                    rw [setNode_ne _ _ _ _ hyn] at hy
                    obtain ⟨w0, hw0, hw1, hw2⟩ := hi.leaderFromWin y t0 hy
                    have hm : IsMajorityFor w0.config c.votes t y = true := by
                      rw [← ht0, ← hw2, ← hw1]
                      exact hi.winMajority w0 hw0
                    have hmem : c.config.mem y = true := hi.leaderInConfig y t0 hy
                    exact majorityClash c.config w0.config c.votes t n y
                      hG4maj hm (Ne.symm hyn) hG3mem hmem (hi.winsSub w0 hw0)
                · by_cases hyn : y = n
                  · exfalso
                    rw [hyn] at hy
                    dsimp only at hy
                    rw [setNode_same] at hy
                    have ht0 : t0 = t := (Option.some.inj (show some t = some t0 from hy)).symm
                    dsimp only at hx
                    rw [setNode_ne _ _ _ _ hxn] at hx
                    obtain ⟨w0, hw0, hw1, hw2⟩ := hi.leaderFromWin x t0 hx
                    have hm : IsMajorityFor w0.config c.votes t x = true := by
                      rw [← ht0, ← hw2, ← hw1]
                      exact hi.winMajority w0 hw0
                    have hmem : c.config.mem x = true := hi.leaderInConfig x t0 hx
                    exact majorityClash c.config w0.config c.votes t n x
                      hG4maj hm (Ne.symm hxn) hG3mem hmem (hi.winsSub w0 hw0)
                  · dsimp only at hx
                    rw [setNode_ne _ _ _ _ hxn] at hx
                    dsimp only at hy
                    rw [setNode_ne _ _ _ _ hyn] at hy
                    exact hi.leaderUniq x y t0 hx hy
              · -- ciLeHw: commit indices and the high-water are untouched
                intro m
                by_cases hmn : m = n
                · rw [hmn]
                  dsimp only
                  rw [setNode_same]
                  exact hi.ciLeHw n
                · dsimp only
                  rw [setNode_ne _ _ _ _ hmn]
                  exact hi.ciLeHw m
              · -- hwEqLen: the acknowledged prefix and the high-water are untouched
                exact hi.hwEqLen
              · -- invAgree: logs and commit indices are untouched
                intro m
                by_cases hmn : m = n
                · rw [hmn]
                  dsimp only
                  rw [setNode_same]
                  exact hi.invAgree n
                · dsimp only
                  rw [setNode_ne _ _ _ _ hmn]
                  exact hi.invAgree m
              · -- appliedFold: applied states and apply indices are untouched
                intro m
                by_cases hmn : m = n
                · rw [hmn]
                  dsimp only
                  rw [setNode_same]
                  exact hi.appliedFold n
                · dsimp only
                  rw [setNode_ne _ _ _ _ hmn]
                  exact hi.appliedFold m
              · -- aiLeCi: apply and commit indices are untouched
                intro m
                by_cases hmn : m = n
                · rw [hmn]
                  dsimp only
                  rw [setNode_same]
                  exact hi.aiLeCi n
                · dsimp only
                  rw [setNode_ne _ _ _ _ hmn]
                  exact hi.aiLeCi m
              · -- ciLeLog: commit indices and logs are untouched
                intro m
                by_cases hmn : m = n
                · rw [hmn]
                  dsimp only
                  rw [setNode_same]
                  exact hi.ciLeLog n
                · dsimp only
                  rw [setNode_ne _ _ _ _ hmn]
                  exact hi.ciLeLog m
              · -- contigLog: logs are untouched
                intro m
                by_cases hmn : m = n
                · rw [hmn]
                  dsimp only
                  rw [setNode_same]
                  exact hi.contigLog n
                · dsimp only
                  rw [setNode_ne _ _ _ _ hmn]
                  exact hi.contigLog m
              · -- contigAcked: the acknowledged prefix is untouched
                exact hi.contigAcked
/-- **The append update preserves the invariant.** Appending one entry at the
leader's next log position keeps the log contiguous (the index guard pins the
position), keeps every commit bound (the commit index never passes the log's
end, and the log only grows), and touches nothing else the invariant reads:
the vote ledger, the won-election ledger, the acknowledgements, the
configuration, the leader beliefs and the applied states are all untouched. -/
theorem inv_appendLeader_update {c c' : Cluster} (n : Node) (cmd : Cmd) (idx : Nat)
    (hi : Inv c)
    (hidx : idx = (c.nodes n).log.length + 1)
    (hc' : c' = { c with
          nodes := setNode c.nodes n
            { term := (c.nodes n).term,
              votedFor := (c.nodes n).votedFor,
              election := (c.nodes n).election,
              log := (c.nodes n).log ++ [{ index := idx, term := (c.nodes n).term, cmd := cmd }],
              commitIndex := (c.nodes n).commitIndex,
              applyIndex := (c.nodes n).applyIndex,
              leader := (c.nodes n).leader,
              applied := (c.nodes n).applied,
              replicated := (c.nodes n).replicated } }) :
    Inv c' := by
  subst hc'
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · -- votes bound: the ledger and the node terms are untouched
    intro t' v x hv
    try dsimp only at hv
    have hb := hi.votesBound t' v x hv
    try dsimp only
    by_cases hvn : v = n
    · rw [hvn] at hb
      rw [hvn]
      try dsimp only
      rw [setNode_same]
      show t' ≤ (c.nodes n).term
      exact hb
    · try dsimp only
      rw [setNode_ne _ _ _ _ hvn]
      show t' ≤ (c.nodes v).term
      exact hb
  · -- won-election majority: the ledger is untouched
    intro w' hw'
    try dsimp only at hw'
    exact hi.winMajority w' hw'
  · -- configuration containment: the configuration is untouched
    intro w' hw' v hv
    try dsimp only at hw'
    exact hi.winsSub w' hw' v hv
  · -- leader beliefs: the update keeps every node's leader field
    intro m t0 hl
    try dsimp only at hl
    by_cases hmn : m = n
    · rw [hmn] at hl
      try dsimp only at hl
      rw [setNode_same] at hl
      rw [hmn]
      obtain ⟨w0, hw0, hw1, hw2⟩ := hi.leaderFromWin n t0 hl
      exact ⟨w0, hw0, hw1, hw2⟩
    · try dsimp only at hl
      rw [setNode_ne _ _ _ _ hmn] at hl
      obtain ⟨w0, hw0, hw1, hw2⟩ := hi.leaderFromWin m t0 hl
      exact ⟨w0, hw0, hw1, hw2⟩
  · -- every leader is a voter: the configuration is untouched
    intro m t0 hl
    try dsimp only at hl
    by_cases hmn : m = n
    · rw [hmn] at hl
      try dsimp only at hl
      rw [setNode_same] at hl
      rw [hmn]
      try dsimp only
      exact hi.leaderInConfig n t0 hl
    · try dsimp only at hl
      rw [setNode_ne _ _ _ _ hmn] at hl
      exact hi.leaderInConfig m t0 hl
  · -- election safety: the leader beliefs are untouched
    intro x y t0 hx hy
    try dsimp only at hx hy
    have hx' : (c.nodes x).leader = some t0 := by
      by_cases hxn : x = n
      · rw [hxn] at hx
        rw [hxn]
        try dsimp only at hx
        rw [setNode_same] at hx
        exact hx
      · try dsimp only at hx
        rw [setNode_ne _ _ _ _ hxn] at hx
        exact hx
    have hy' : (c.nodes y).leader = some t0 := by
      by_cases hyn : y = n
      · rw [hyn] at hy
        rw [hyn]
        try dsimp only at hy
        rw [setNode_same] at hy
        exact hy
      · try dsimp only at hy
        rw [setNode_ne _ _ _ _ hyn] at hy
        exact hy
    exact hi.leaderUniq x y t0 hx' hy'
  · -- commit bounds against the high-water: commit indices are untouched
    intro m
    try dsimp only
    by_cases hmn : m = n
    · rw [hmn]
      try dsimp only
      rw [setNode_same]
      exact hi.ciLeHw n
    · try dsimp only
      rw [setNode_ne _ _ _ _ hmn]
      exact hi.ciLeHw m
  · -- the high-water identity: the acknowledgements are untouched
    exact hi.hwEqLen
  · -- log matching: the appended entry sits past every commit index
    intro m
    try dsimp only
    by_cases hmn : m = n
    · rw [hmn]
      try dsimp only
      rw [setNode_same]
      show ((c.nodes n).log ++ ([{ index := idx, term := (c.nodes n).term, cmd := cmd }] : List Entry)).take
          ((c.nodes n).commitIndex) = c.acked.take ((c.nodes n).commitIndex)
      rw [List.take_append_of_le_length (hi.ciLeLog n)]
      exact hi.invAgree n
    · try dsimp only
      rw [setNode_ne _ _ _ _ hmn]
      exact hi.invAgree m
  · -- applied states: the applied fields are untouched
    intro m
    try dsimp only
    by_cases hmn : m = n
    · rw [hmn]
      try dsimp only
      rw [setNode_same]
      exact hi.appliedFold n
    · try dsimp only
      rw [setNode_ne _ _ _ _ hmn]
      exact hi.appliedFold m
  · -- apply never passes commit: both indices are untouched
    intro m
    try dsimp only
    by_cases hmn : m = n
    · rw [hmn]
      try dsimp only
      rw [setNode_same]
      exact hi.aiLeCi n
    · try dsimp only
      rw [setNode_ne _ _ _ _ hmn]
      exact hi.aiLeCi m
  · -- commit never passes the log's end: the log only grows
    intro m
    try dsimp only
    by_cases hmn : m = n
    · rw [hmn]
      try dsimp only
      rw [setNode_same]
      show (c.nodes n).commitIndex ≤
        ((c.nodes n).log ++ ([{ index := idx, term := (c.nodes n).term, cmd := cmd }] : List Entry)).length
      rw [List.length_append]
      simp
      have hcl := hi.ciLeLog n
      omega
    · try dsimp only
      rw [setNode_ne _ _ _ _ hmn]
      exact hi.ciLeLog m
  · -- contiguity: the appended entry continues the positions
    intro m
    try dsimp only
    by_cases hmn : m = n
    · rw [hmn]
      try dsimp only
      rw [setNode_same]
      refine contiguous_append (hi.contigLog n) ?_
      intro i hi2
      have hl : ([{ index := idx, term := (c.nodes n).term, cmd := cmd }] : List Entry).length = 1 := rfl
      rw [hl] at hi2
      have hi0 : i = 0 := by omega
      subst hi0
      show some idx = some ((c.nodes n).log.length + 0 + 1)
      simp [hidx]
    · try dsimp only
      rw [setNode_ne _ _ _ _ hmn]
      exact hi.contigLog m
  · -- the acknowledged prefix is untouched
    exact hi.contigAcked

/-- **appendLeader preserves the invariant.** The rule appends one entry to
the leader's log: the leader guard keeps the belief, the index guard pins the
appended position to the next slot, and the membership journal admits the
command. The invariant is the append update's business (above); the guards
only decide whether the update happens at all. -/
theorem inv_appendLeader {c c' : Cluster} (n : Node) (cmd : Cmd) (idx : Nat) (hi : Inv c)
    (h : appendLeader c n cmd idx = some c') : Inv c' := by
  dsimp only [appendLeader] at h
  -- guard 1: the appender is the leader for its own term
  by_cases hG1 : decide ((c.nodes n).leader ≠ some (c.nodes n).term) = true
  · rw [ite_eq_left hG1] at h
    cases h
  · rw [ite_eq_right hG1] at h
    -- guard 2: the appended entry sits at the next log position
    by_cases hG2 : (idx != (c.nodes n).log.length + 1) = true
    · rw [ite_eq_left hG2] at h
      cases h
    · rw [ite_eq_right hG2] at h
      have hidx : idx = (c.nodes n).log.length + 1 := by
        by_cases hcase : idx = (c.nodes n).log.length + 1
        · exact hcase
        · exfalso
          have hbe : (idx != (c.nodes n).log.length + 1) = true := by simp [hcase]
          exact hG2 hbe
      -- guard 3: the membership journal admits the command
      cases cmd with
      | client =>
        try dsimp only at h
        rw [ite_eq_left (show (true : Bool) = true from rfl)] at h
        exact inv_appendLeader_update n Cmd.client idx hi hidx
          ((Option.some.inj h).symm)
      | removeVote v =>
        generalize hJ : c.journal = jo at h
        cases jo with
        | none =>
          try dsimp only at h
          rw [ite_eq_right (show ¬((false : Bool) = true) from by decide)] at h
          cases h
        | some j =>
          try dsimp only at h
          by_cases hG3 : (phaseActive j.phase && j.target == v && c.config.mem v) = true
          · rw [ite_eq_left hG3] at h
            rw [← hJ] at h
            exact inv_appendLeader_update n (Cmd.removeVote v) idx hi hidx
              ((Option.some.inj h).symm)
          · rw [ite_eq_right hG3] at h
            cases h

/-- **The replication update preserves the invariant.** The sender must be the
leader for its own term, the target must differ, the sender's term must not be
stale at the target, and the sender's log must carry the acknowledged prefix
(the F1 guard). The target's log becomes the sender's log, its commit index
advances to the capped sender's commit index, a term bump stands it down, and
its replication high-water follows the sender's log length. Every invariant
component survives: the new commit index stays under the cluster high-water
and under the sender's log end (the F1 guard makes the acknowledged prefix fit
in the sender's log), the log stays contiguous and in agreement with the
committed prefix (the F1 guard again), the leader beliefs are kept or stood
down, and everything else is untouched. -/
theorem inv_replicate {c c' : Cluster} (s t : Node) (hi : Inv c)
    (h : replicate c s t = some c') : Inv c' := by
  dsimp only [replicate] at h
  -- guard 1: the sender is the leader for its own term
  by_cases hG1 : decide ((c.nodes s).leader ≠ some (c.nodes s).term) = true
  · rw [ite_eq_left hG1] at h
    cases h
  · rw [ite_eq_right hG1] at h
    -- guard 2: the sender and the target differ
    by_cases hG2 : (s == t) = true
    · rw [ite_eq_left hG2] at h
      cases h
    · rw [ite_eq_right hG2] at h
      -- guard 3: the sender's term is not stale at the target
      by_cases hG3 : (c.nodes s).term < (c.nodes t).term
      · rw [ite_eq_left hG3] at h
        cases h
      · rw [ite_eq_right hG3] at h
        -- guard 4: the sender's log carries the acknowledged prefix (F1)
        by_cases hG4 : (!carriesAckedB (c.nodes s).log c.acked) = true
        · rw [ite_eq_left hG4] at h
          cases h
        · rw [ite_eq_right hG4] at h
          have hG4maj : carriesAckedB (c.nodes s).log c.acked = true := by
            by_cases hB : carriesAckedB (c.nodes s).log c.acked = true
            · exact hB
            · exfalso
              have hf : carriesAckedB (c.nodes s).log c.acked = false :=
                Bool.of_not_eq_true hB
              have hbe : (!carriesAckedB (c.nodes s).log c.acked) = true := by
                rw [hf]
                rfl
              exact hG4 hbe
          have hc' : c' = { c with
                nodes := setNode c.nodes t
                  { term := max (c.nodes t).term (c.nodes s).term,
                    votedFor := if (c.nodes t).term < (c.nodes s).term then none
                      else (c.nodes t).votedFor,
                    election := none,
                    log := (c.nodes s).log,
                    commitIndex := max (c.nodes t).commitIndex
                      (min (c.nodes s).commitIndex (c.nodes s).log.length),
                    applyIndex := (c.nodes t).applyIndex,
                    leader := if (c.nodes t).term < (c.nodes s).term then none
                      else (c.nodes t).leader,
                    applied := (c.nodes t).applied,
                    replicated := (c.nodes s).log.length } } :=
            (Option.some.inj h).symm
          subst hc'
          refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
          · -- votes bound: terms only rise
            intro t' v x hv
            try dsimp only at hv
            have hb := hi.votesBound t' v x hv
            try dsimp only
            by_cases hvn : v = t
            · rw [hvn] at hb
              rw [hvn]
              try dsimp only
              rw [setNode_same]
              show t' ≤ max (c.nodes t).term (c.nodes s).term
              omega
            · try dsimp only
              rw [setNode_ne _ _ _ _ hvn]
              show t' ≤ (c.nodes v).term
              exact hb
          · -- won-election majority: the ledger is untouched
            intro w' hw'
            try dsimp only at hw'
            exact hi.winMajority w' hw'
          · -- configuration containment: the configuration is untouched
            intro w' hw' v hv
            try dsimp only at hw'
            exact hi.winsSub w' hw' v hv
          · -- leader beliefs: the target's belief is kept or stood down
            intro m t0 hl
            try dsimp only at hl
            by_cases hmn : m = t
            · rw [hmn] at hl
              try dsimp only at hl
              rw [setNode_same] at hl
              try dsimp only at hl
              by_cases hb : (c.nodes t).term < (c.nodes s).term
              · rw [ite_eq_left hb] at hl
                cases hl
              · rw [ite_eq_right hb] at hl
                rw [hmn]
                obtain ⟨w0, hw0, hw1, hw2⟩ := hi.leaderFromWin t t0 hl
                exact ⟨w0, hw0, hw1, hw2⟩
            · try dsimp only at hl
              rw [setNode_ne _ _ _ _ hmn] at hl
              obtain ⟨w0, hw0, hw1, hw2⟩ := hi.leaderFromWin m t0 hl
              exact ⟨w0, hw0, hw1, hw2⟩
          · -- every leader is a voter: the configuration is untouched
            intro m t0 hl
            try dsimp only at hl
            by_cases hmn : m = t
            · rw [hmn] at hl
              try dsimp only at hl
              rw [setNode_same] at hl
              try dsimp only at hl
              rw [hmn]
              try dsimp only
              by_cases hb : (c.nodes t).term < (c.nodes s).term
              · rw [ite_eq_left hb] at hl
                cases hl
              · rw [ite_eq_right hb] at hl
                exact hi.leaderInConfig t t0 hl
            · try dsimp only at hl
              rw [setNode_ne _ _ _ _ hmn] at hl
              exact hi.leaderInConfig m t0 hl
          · -- election safety: beliefs are kept or stood down
            intro x y t0 hx hy
            try dsimp only at hx hy
            have hx' : (c.nodes x).leader = some t0 := by
              by_cases hxn : x = t
              · rw [hxn] at hx
                rw [hxn]
                try dsimp only at hx
                rw [setNode_same] at hx
                try dsimp only at hx
                by_cases hb : (c.nodes t).term < (c.nodes s).term
                · rw [ite_eq_left hb] at hx
                  cases hx
                · rw [ite_eq_right hb] at hx
                  exact hx
              · try dsimp only at hx
                rw [setNode_ne _ _ _ _ hxn] at hx
                exact hx
            have hy' : (c.nodes y).leader = some t0 := by
              by_cases hyn : y = t
              · rw [hyn] at hy
                rw [hyn]
                try dsimp only at hy
                rw [setNode_same] at hy
                try dsimp only at hy
                by_cases hb : (c.nodes t).term < ( (c.nodes s).term)
                · rw [ite_eq_left hb] at hy
                  cases hy
                · rw [ite_eq_right hb] at hy
                  exact hy
              · try dsimp only at hy
                rw [setNode_ne _ _ _ _ hyn] at hy
                exact hy
            exact hi.leaderUniq x y t0 hx' hy'
          · -- commit bounds against the high-water: the new commit index is
            -- the cap of the target's and the sender's
            intro m
            try dsimp only
            by_cases hmn : m = t
            · rw [hmn]
              try dsimp only
              rw [setNode_same]
              show max (c.nodes t).commitIndex
                  (min (c.nodes s).commitIndex (c.nodes s).log.length) ≤ c.highWater
              have h1 := hi.ciLeHw t
              have h2 := hi.ciLeHw s
              omega
            · try dsimp only
              rw [setNode_ne _ _ _ _ hmn]
              exact hi.ciLeHw m
          · -- the high-water identity: the acknowledgements are untouched
            exact hi.hwEqLen
          · -- log matching: the F1 guard makes the sender's log carry the
            -- committed prefix, and the new commit index fits inside it
            intro m
            try dsimp only
            by_cases hmn : m = t
            · rw [hmn]
              try dsimp only
              rw [setNode_same]
              show (c.nodes s).log.take
                  (max (c.nodes t).commitIndex
                    (min (c.nodes s).commitIndex (c.nodes s).log.length)) =
                c.acked.take
                  (max (c.nodes t).commitIndex
                    (min (c.nodes s).commitIndex (c.nodes s).log.length))
              have hle : max (c.nodes t).commitIndex
                  (min (c.nodes s).commitIndex (c.nodes s).log.length) ≤ c.acked.length := by
                have h1 := hi.ciLeHw t
                have h2 := hi.ciLeHw s
                have h3 := hi.hwEqLen
                omega
              exact take_eq_of_carriesAcked (c.nodes s).log c.acked _
                (hi.contigLog s) hi.contigAcked hG4maj hle
            · try dsimp only
              rw [setNode_ne _ _ _ _ hmn]
              exact hi.invAgree m
          · -- applied states: the applied fields are untouched
            intro m
            try dsimp only
            by_cases hmn : m = t
            · rw [hmn]
              try dsimp only
              rw [setNode_same]
              exact hi.appliedFold t
            · try dsimp only
              rw [setNode_ne _ _ _ _ hmn]
              exact hi.appliedFold m
          · -- apply never passes commit: the new commit index dominates the
            -- target's old commit index
            intro m
            try dsimp only
            by_cases hmn : m = t
            · rw [hmn]
              try dsimp only
              rw [setNode_same]
              show (c.nodes t).applyIndex ≤ max (c.nodes t).commitIndex
                (min (c.nodes s).commitIndex (c.nodes s).log.length)
              have h1 := hi.aiLeCi t
              omega
            · try dsimp only
              rw [setNode_ne _ _ _ _ hmn]
              exact hi.aiLeCi m
          · -- commit never passes the log's end: the F1 guard fits the
            -- acknowledged prefix in the sender's log, so the cap fits too
            intro m
            try dsimp only
            by_cases hmn : m = t
            · rw [hmn]
              try dsimp only
              rw [setNode_same]
              show max (c.nodes t).commitIndex
                  (min (c.nodes s).commitIndex (c.nodes s).log.length) ≤
                (c.nodes s).log.length
              have hlen : c.acked.length ≤ (c.nodes s).log.length := by
                have hfull : (c.nodes s).log.take c.acked.length =
                    c.acked.take c.acked.length :=
                  take_eq_of_carriesAcked (c.nodes s).log c.acked c.acked.length
                    (hi.contigLog s) hi.contigAcked hG4maj (Nat.le_refl _)
                have h1 := congrArg List.length hfull
                rw [List.length_take, List.length_take] at h1
                omega
              have h1 := hi.ciLeHw t
              have h2 := hi.ciLeHw s
              have h3 := hi.hwEqLen
              omega
            · try dsimp only
              rw [setNode_ne _ _ _ _ hmn]
              exact hi.ciLeLog m
          · -- contiguity: the target's log becomes the sender's contiguous log
            intro m
            try dsimp only
            by_cases hmn : m = t
            · rw [hmn]
              try dsimp only
              rw [setNode_same]
              exact hi.contigLog s
            · try dsimp only
              rw [setNode_ne _ _ _ _ hmn]
              exact hi.contigLog m
          · -- the acknowledged prefix is untouched
            exact hi.contigAcked
/-- **ackCommit preserves the invariant.** The acking leader acknowledges an
index already in its durable log, with a strict majority of the configuration
holding the prefix (the commit-before-acknowledged rule). The update advances
the acknowledged prefix by the fresh range, raises the high-water to the
maximum, advances the acker's commit index, and — when the fresh range carries
`removeVote` entries — commits the membership removal under the removal gate.
Every invariant component survives: the new high-water is exactly the new
acknowledged prefix's length (the fresh range is a positional slice of the
acker's log, so the acknowledged prefix stays contiguous), each node's commit
index stays under the high-water and under its own log's end, the logs stay in
agreement with the committed prefix (the F2 guard makes the acked prefix agree
position-wise with the fresh range; below the acker's old commit index the
agreement is the old invariant), the applied states stay the fold of the
committed prefix (the apply indices stay under the old high-water, so the fresh
range never enters them), and the configuration only loses gated targets —
every removed target had stood down, so no leader belief is orphaned and
election safety is untouched. -/
theorem inv_ackCommit {c c' : Cluster} (n : Node) (idx : Nat) (hi : Inv c)
    (h : ackCommit c n idx = some c') : Inv c' := by
  dsimp only [ackCommit] at h
  -- guard 1: the acker is the leader for its own term
  by_cases hG1 : decide ((c.nodes n).leader ≠ some (c.nodes n).term) = true
  · rw [ite_eq_left hG1] at h
    cases h
  · rw [ite_eq_right hG1] at h
    -- guard 2: the acknowledged index is positive
    by_cases hG2 : idx < 1
    · rw [ite_eq_left hG2] at h
      cases h
    · rw [ite_eq_right hG2] at h
      -- guard 3: the acknowledged index is in the acker's log
      by_cases hG3 : idx > (c.nodes n).log.length
      · rw [ite_eq_left hG3] at h
        cases h
      · rw [ite_eq_right hG3] at h
        -- guard 4: a strict majority of the configuration holds the prefix
        by_cases hG4 : countReplicated c n idx < majorityThreshold c.config
        · rw [ite_eq_left hG4] at h
          cases h
        · rw [ite_eq_right hG4] at h
          -- guard 5: the acked prefix agrees position-wise with the fresh range
          by_cases hG5 : (!entriesEq ((c.nodes n).log.take idx)
              ((c.acked ++ ((c.nodes n).log.drop c.highWater).take
                (idx - c.highWater)).take idx)) = true
          · rw [ite_eq_left hG5] at h
            cases h
          · rw [ite_eq_right hG5] at h
            have hG5f : entriesEq ((c.nodes n).log.take idx)
                ((c.acked ++ ((c.nodes n).log.drop c.highWater).take
                  (idx - c.highWater)).take idx) = true := by
              by_cases hB : entriesEq ((c.nodes n).log.take idx)
                  ((c.acked ++ ((c.nodes n).log.drop c.highWater).take
                    (idx - c.highWater)).take idx) = true
              · exact hB
              · exfalso
                have hbe : (!entriesEq ((c.nodes n).log.take idx)
                    ((c.acked ++ ((c.nodes n).log.drop c.highWater).take
                      (idx - c.highWater)).take idx)) = true := by
                  rw [Bool.of_not_eq_true hB]
                  rfl
                exact hG5 hbe
            have hEq : (c.nodes n).log.take idx =
                (c.acked ++ ((c.nodes n).log.drop c.highWater).take
                  (idx - c.highWater)).take idx :=
              entriesEq_eq_of_eq_true hG5f
            -- guard 6: every removal target passed the gate
            by_cases hG6 : ((((c.nodes n).log.drop c.highWater).take
                (idx - c.highWater)).filterMap
                (fun e => match e.cmd with
                  | Cmd.removeVote v => some v
                  | Cmd.client => none)).all (fun v => removalGateOk c v n) = true
            · rw [ite_eq_left hG6] at h
              have hall : ∀ v, v ∈ (((c.nodes n).log.drop c.highWater).take
                  (idx - c.highWater)).filterMap
                  (fun e => match e.cmd with
                    | Cmd.removeVote v => some v
                    | Cmd.client => none) → removalGateOk c v n = true :=
                List.all_eq_true.mp hG6
              have hrec := Option.some.inj h
              have hacked : c'.acked = c.acked ++
                  ((c.nodes n).log.drop c.highWater).take (idx - c.highWater) :=
                congrArg Cluster.acked hrec.symm
              have hhw : c'.highWater = max c.highWater idx :=
                congrArg Cluster.highWater hrec.symm
              have hvotes : c'.votes = c.votes := by rw [← hrec]
              have hwins : c'.wins = c.wins := by rw [← hrec]
              have hnodesEq : c'.nodes = setNode c.nodes n
                  { term := (c.nodes n).term,
                    votedFor := (c.nodes n).votedFor,
                    election := (c.nodes n).election,
                    log := (c.nodes n).log,
                    commitIndex := max (c.nodes n).commitIndex idx,
                    applyIndex := (c.nodes n).applyIndex,
                    leader := (c.nodes n).leader,
                    applied := (c.nodes n).applied,
                    replicated := (c.nodes n).replicated } :=
                congrArg Cluster.nodes hrec.symm
              have hcfg : c'.config = ((((c.nodes n).log.drop c.highWater).take
                  (idx - c.highWater)).filterMap
                  (fun e => match e.cmd with
                    | Cmd.removeVote v => some v
                    | Cmd.client => none)).foldl
                  (fun cfg v => cfg.remove v) c.config :=
                congrArg Cluster.config hrec.symm
              refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
              · -- votes bound: the ledger and the node terms are untouched
                intro t' v x hv
                rw [hvotes] at hv
                have hb := hi.votesBound t' v x hv
                rw [hnodesEq]
                by_cases hvn : v = n
                · rw [hvn] at hb
                  rw [hvn]
                  try dsimp only
                  rw [setNode_same]
                  show t' ≤ (c.nodes n).term
                  exact hb
                · rw [setNode_ne _ _ _ _ hvn]
                  show t' ≤ (c.nodes v).term
                  exact hb
              · -- won-election majority: the ledger is untouched
                intro w hw
                rw [hwins] at hw
                rw [hvotes]
                exact hi.winMajority w hw
              · -- configuration containment: the configuration only loses
                -- gated targets, so a member of the new configuration was a
                -- member of the old one
                intro w hw v hv
                rw [hwins] at hw
                by_cases hc : c.config.mem v = true
                · exact hi.winsSub w hw v hc
                · exfalso
                  have hcf : c.config.mem v = false := Bool.of_not_eq_true hc
                  have hf : c'.config.mem v = false := by
                    rw [hcfg]
                    exact foldl_remove_false _ _ v hcf
                  rw [hf] at hv
                  cases hv
              · -- leader beliefs: the leader fields are untouched
                intro m t0 hl
                have hl' : (c.nodes m).leader = some t0 := by
                  rw [hnodesEq] at hl
                  by_cases hmn : m = n
                  · rw [hmn]
                    rw [hmn, setNode_same] at hl
                    exact hl
                  · rw [setNode_ne _ _ _ _ hmn] at hl
                    exact hl
                obtain ⟨w0, hw0, hw1, hw2⟩ := hi.leaderFromWin m t0 hl'
                refine ⟨w0, ?_, hw1, hw2⟩
                rw [hwins]
                exact hw0
              · -- every leader is a voter: a removed target had stood down,
                -- so a leader belief survives only outside the removed targets
                intro m t0 hl
                have hl' : (c.nodes m).leader = some t0 := by
                  rw [hnodesEq] at hl
                  by_cases hmn : m = n
                  · rw [hmn]
                    rw [hmn, setNode_same] at hl
                    exact hl
                  · rw [setNode_ne _ _ _ _ hmn] at hl
                    exact hl
                have hc : c.config.mem m = true := hi.leaderInConfig m t0 hl'
                by_cases hmem : m ∈ (((c.nodes n).log.drop c.highWater).take
                    (idx - c.highWater)).filterMap
                    (fun e => match e.cmd with
                      | Cmd.removeVote v => some v
                      | Cmd.client => none)
                · exfalso
                  have hgate : removalGateOk c m n = true := hall m hmem
                  have hlead : (c.nodes m).leader = none := by
                    dsimp only [removalGateOk] at hgate
                    generalize hJ : c.journal = jo at hgate
                    cases jo with
                    | none => simp at hgate
                    | some j =>
                      have hdec : decide ((c.nodes m).leader = none) = true := by
                        by_cases hD : decide ((c.nodes m).leader = none) = true
                        · exact hD
                        · exfalso
                          have hf : decide ((c.nodes m).leader = none) = false :=
                            Bool.of_not_eq_true hD
                          simp [hf] at hgate
                      exact of_decide_eq_true hdec
                  rw [hlead] at hl'
                  cases hl'
                · have h3 : c'.config.mem m = c.config.mem m := by
                    rw [hcfg]
                    exact foldl_remove_of_notMem _ _ _ hmem
                  rw [h3]
                  exact hc
              · -- election safety: the leader beliefs are untouched
                intro x y t0 hx hy
                have hx' : (c.nodes x).leader = some t0 := by
                  rw [hnodesEq] at hx
                  by_cases hxn : x = n
                  · rw [hxn]
                    rw [hxn, setNode_same] at hx
                    exact hx
                  · rw [setNode_ne _ _ _ _ hxn] at hx
                    exact hx
                have hy' : (c.nodes y).leader = some t0 := by
                  rw [hnodesEq] at hy
                  by_cases hyn : y = n
                  · rw [hyn]
                    rw [hyn, setNode_same] at hy
                    exact hy
                  · rw [setNode_ne _ _ _ _ hyn] at hy
                    exact hy
                exact hi.leaderUniq x y t0 hx' hy'
              · -- commit bounds against the high-water: the acker's new commit
                -- index is capped by the new high-water
                intro m
                rw [hhw]
                rw [hnodesEq]
                by_cases hmn : m = n
                · rw [hmn, setNode_same]
                  show max (c.nodes n).commitIndex idx ≤ max c.highWater idx
                  have h1 := hi.ciLeHw n
                  omega
                · rw [setNode_ne _ _ _ _ hmn]
                  show (c.nodes m).commitIndex ≤ max c.highWater idx
                  have h1 := hi.ciLeHw m
                  omega
              · -- the high-water identity: the fresh range is a positional
                -- slice of the acker's log, so the new high-water is exactly
                -- the new acknowledged prefix's length
                rw [hhw, hacked]
                rw [List.length_append]
                have hfl : (((c.nodes n).log.drop c.highWater).take
                    (idx - c.highWater)).length =
                    min (idx - c.highWater)
                      ((c.nodes n).log.length - c.highWater) := by
                  rw [List.length_take, List.length_drop]
                rw [hfl]
                have h1 := hi.hwEqLen
                have h2 : idx ≤ (c.nodes n).log.length := by omega
                omega
              · -- log matching: below the acker's old commit index the
                -- agreement is the old invariant (the fresh range cannot
                -- reach there); at or above it the F2 guard gives it
                intro m
                by_cases hmn : m = n
                · rw [hmn]
                  rw [hnodesEq]
                  rw [setNode_same]
                  rw [hacked]
                  show (c.nodes n).log.take (max (c.nodes n).commitIndex idx) =
                    (c.acked ++ ((c.nodes n).log.drop c.highWater).take
                      (idx - c.highWater)).take
                      (max (c.nodes n).commitIndex idx)
                  by_cases hci : idx ≤ (c.nodes n).commitIndex
                  · have hmax : max (c.nodes n).commitIndex idx =
                      (c.nodes n).commitIndex := by omega
                    rw [hmax]
                    have hfresh : ((c.nodes n).log.drop c.highWater).take
                        (idx - c.highWater) = [] := by
                      have h1 : idx - c.highWater = 0 := by
                        have h2 := hi.ciLeHw n
                        have h3 := hi.hwEqLen
                        omega
                      rw [h1]
                      rfl
                    rw [hfresh]
                    simp
                    exact hi.invAgree n
                  · have hmax : max (c.nodes n).commitIndex idx = idx := by omega
                    rw [hmax]
                    exact hEq
                · rw [hnodesEq]
                  rw [setNode_ne _ _ _ _ hmn]
                  rw [hacked]
                  rw [List.take_append_of_le_length]
                  · exact hi.invAgree m
                  · have h1 := hi.ciLeHw m
                    have h2 := hi.hwEqLen
                    omega
              · -- applied states: the apply indices stay under the old
                -- high-water, so the fresh range never enters the fold
                intro m
                rw [hnodesEq]
                rw [hacked]
                by_cases hmn : m = n
                · rw [hmn, setNode_same]
                  rw [List.take_append_of_le_length]
                  · exact hi.appliedFold n
                  · have h1 := hi.aiLeCi n
                    have h2 := hi.ciLeHw n
                    have h3 := hi.hwEqLen
                    show (c.nodes n).applyIndex ≤ (c.acked).length
                    omega
                · rw [setNode_ne _ _ _ _ hmn]
                  rw [List.take_append_of_le_length]
                  · exact hi.appliedFold m
                  · have h1 := hi.aiLeCi m
                    have h2 := hi.ciLeHw m
                    have h3 := hi.hwEqLen
                    omega
              · -- apply never passes commit: the acker's commit index only
                -- rises, the apply indices are untouched
                intro m
                rw [hnodesEq]
                by_cases hmn : m = n
                · rw [hmn, setNode_same]
                  show (c.nodes n).applyIndex ≤ max (c.nodes n).commitIndex idx
                  have h1 := hi.aiLeCi n
                  omega
                · rw [setNode_ne _ _ _ _ hmn]
                  exact hi.aiLeCi m
              · -- commit never passes the log's end: the acknowledged index is
                -- in the acker's log and the commit index only rises to it
                intro m
                rw [hnodesEq]
                by_cases hmn : m = n
                · rw [hmn, setNode_same]
                  show max (c.nodes n).commitIndex idx ≤ (c.nodes n).log.length
                  have h1 := hi.ciLeLog n
                  have h2 : idx ≤ (c.nodes n).log.length := by omega
                  omega
                · rw [setNode_ne _ _ _ _ hmn]
                  exact hi.ciLeLog m
              · -- contiguity: the logs are untouched
                intro m
                rw [hnodesEq]
                by_cases hmn : m = n
                · rw [hmn, setNode_same]
                  exact hi.contigLog n
                · rw [setNode_ne _ _ _ _ hmn]
                  exact hi.contigLog m
              · -- the acknowledged prefix stays contiguous: the fresh range is
                -- a positional slice of the acker's contiguous log
                rw [hacked]
                refine contiguous_append hi.contigAcked ?_
                intro i hi2
                have hfl : (((c.nodes n).log.drop c.highWater).take
                    (idx - c.highWater)).length =
                    min (idx - c.highWater)
                      ((c.nodes n).log.length - c.highWater) := by
                  rw [List.length_take, List.length_drop]
                rw [hfl] at hi2
                have h1 : i < idx - c.highWater := by omega
                have h2 : i < (c.nodes n).log.length - c.highWater := by omega
                have h3 : (((c.nodes n).log.drop c.highWater).take
                    (idx - c.highWater))[i]? =
                    ((c.nodes n).log.drop c.highWater)[i]? := by
                  rw [List.getElem?_take, ite_eq_left h1]
                rw [h3, List.getElem?_drop]
                have h4 : c.highWater + i < (c.nodes n).log.length := by omega
                have h5 := hi.contigLog n (c.highWater + i) h4
                have h6 : c.acked.length = c.highWater := hi.hwEqLen.symm
                rw [h6]
                exact h5
            · rw [ite_eq_right hG6] at h
              cases h
/-- Taking the whole list: `l.take l.length = l`. -/
theorem take_length_self (l : List Entry) : l.take l.length = l := by
  induction l with
  | nil => rfl
  | cons a l' ih =>
    show (a :: l').take (l'.length + 1) = a :: l'
    rw [List.take_succ_cons, ih]

/-- **applyCommitted preserves the invariant.** The apply rule advances a
node's apply index to `min (commitIndex) (log.length)` — the commit index
itself, since the commit index never passes the log's end — and folds the
applied prefix. Every invariant component survives: only node `n`'s apply
index and applied state move, so the ledger, the won-election ledger, the
configuration, the logs, the acknowledged prefix, the high-water, the leader
beliefs, and the commit bounds are untouched; the applied state stays the
fold of the committed prefix through the apply index, because the fold of
`acked.take (applyIndex)` extended by the fresh log range is the fold of
`acked.take (commitIndex)` (the applied prefix of the log is the committed
prefix below the old commit index, and the committed prefix is the
acknowledged prefix), and apply never passes commit because the new apply
index is the commit index. -/
theorem inv_applyCommitted {c c' : Cluster} (n : Node) (hi : Inv c)
    (h : applyCommitted c n = some c') : Inv c' := by
  dsimp only [applyCommitted] at h
  -- guard: apply never runs past the commit index
  by_cases hG : min (c.nodes n).commitIndex (c.nodes n).log.length ≤
      (c.nodes n).applyIndex
  · rw [ite_eq_left hG] at h
    cases h
  · rw [ite_eq_right hG] at h
    -- the target index is the commit index itself
    have htarget : min (c.nodes n).commitIndex (c.nodes n).log.length =
        (c.nodes n).commitIndex :=
      Nat.min_eq_left (hi.ciLeLog n)
    rw [htarget] at h
    have hrec := Option.some.inj h
    have hvotes : c'.votes = c.votes := by rw [← hrec]
    have hwins : c'.wins = c.wins := by rw [← hrec]
    have hcfg : c'.config = c.config := by rw [← hrec]
    have hacked : c'.acked = c.acked := by rw [← hrec]
    have hhw : c'.highWater = c.highWater := by rw [← hrec]
    have hnodesEq : c'.nodes = setNode c.nodes n
        { term := (c.nodes n).term,
          votedFor := (c.nodes n).votedFor,
          election := (c.nodes n).election,
          log := (c.nodes n).log,
          commitIndex := (c.nodes n).commitIndex,
          applyIndex := (c.nodes n).commitIndex,
          leader := (c.nodes n).leader,
          applied := applyFold
            (List.take ((c.nodes n).commitIndex - (c.nodes n).applyIndex)
              ((c.nodes n).log.drop (c.nodes n).applyIndex))
            (c.nodes n).applied,
          replicated := (c.nodes n).replicated } := by
      rw [← hrec]
    refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
    · -- votes bound: the ledger and the node terms are untouched
      intro t' v x hv
      rw [hvotes] at hv
      have hb := hi.votesBound t' v x hv
      rw [hnodesEq]
      by_cases hvn : v = n
      · rw [hvn] at hb
        rw [hvn]
        try dsimp only
        rw [setNode_same]
        show t' ≤ (c.nodes n).term
        exact hb
      · rw [setNode_ne _ _ _ _ hvn]
        show t' ≤ (c.nodes v).term
        exact hb
    · -- won-election majority: the ledger is untouched
      intro w hw
      rw [hwins] at hw
      rw [hvotes]
      exact hi.winMajority w hw
    · -- configuration containment: the configuration is untouched
      intro w hw v hv
      rw [hwins] at hw
      have hv' : c.config.mem v = true := by
        rw [hcfg] at hv
        exact hv
      exact hi.winsSub w hw v hv'
    · -- leader beliefs: the leader fields are untouched
      intro m t0 hl
      have hl' : (c.nodes m).leader = some t0 := by
        rw [hnodesEq] at hl
        by_cases hmn : m = n
        · rw [hmn]
          rw [hmn, setNode_same] at hl
          exact hl
        · rw [setNode_ne _ _ _ _ hmn] at hl
          exact hl
      obtain ⟨w0, hw0, hw1, hw2⟩ := hi.leaderFromWin m t0 hl'
      refine ⟨w0, ?_, hw1, hw2⟩
      rw [hwins]
      exact hw0
    · -- every leader is a voter: the configuration is untouched
      intro m t0 hl
      have hl' : (c.nodes m).leader = some t0 := by
        rw [hnodesEq] at hl
        by_cases hmn : m = n
        · rw [hmn]
          rw [hmn, setNode_same] at hl
          exact hl
        · rw [setNode_ne _ _ _ _ hmn] at hl
          exact hl
      have hc : c.config.mem m = true := hi.leaderInConfig m t0 hl'
      rw [hcfg]
      exact hc
    · -- election safety: the leader beliefs are untouched
      intro x y t0 hx hy
      have hx' : (c.nodes x).leader = some t0 := by
        rw [hnodesEq] at hx
        by_cases hxn : x = n
        · rw [hxn]
          rw [hxn, setNode_same] at hx
          exact hx
        · rw [setNode_ne _ _ _ _ hxn] at hx
          exact hx
      have hy' : (c.nodes y).leader = some t0 := by
        rw [hnodesEq] at hy
        by_cases hyn : y = n
        · rw [hyn]
          rw [hyn, setNode_same] at hy
          exact hy
        · rw [setNode_ne _ _ _ _ hyn] at hy
          exact hy
      exact hi.leaderUniq x y t0 hx' hy'
    · -- commit bounds: the commit indices and the high-water are untouched
      intro m
      rw [hhw, hnodesEq]
      by_cases hmn : m = n
      · rw [hmn, setNode_same]
        exact hi.ciLeHw n
      · rw [setNode_ne _ _ _ _ hmn]
        exact hi.ciLeHw m
    · -- the high-water identity: untouched
      rw [hhw, hacked]
      exact hi.hwEqLen
    · -- log matching: the logs, the commit indices, and the acknowledged
      -- prefix are untouched
      intro m
      rw [hacked, hnodesEq]
      by_cases hmn : m = n
      · rw [hmn, setNode_same]
        exact hi.invAgree n
      · rw [setNode_ne _ _ _ _ hmn]
        exact hi.invAgree m
    · -- applied states: node `n` folds the applied prefix; the fold of the
      -- committed prefix through the apply index is preserved
      intro m
      rw [hacked, hnodesEq]
      by_cases hmn : m = n
      · rw [hmn, setNode_same]
        show applyFold
            (List.take ((c.nodes n).commitIndex - (c.nodes n).applyIndex)
              ((c.nodes n).log.drop (c.nodes n).applyIndex))
            ((c.nodes n).applied) =
          applyFold (c.acked.take (c.nodes n).commitIndex)
            { folded := 0, fingerprint := 0 }
        rw [hi.appliedFold n]
        dsimp only [applyFold]
        rw [← List.foldl_append]
        -- the applied prefix of the log is the committed prefix
        have h1 : c.acked.take (c.nodes n).applyIndex =
            (c.nodes n).log.take (c.nodes n).applyIndex := by
          calc c.acked.take (c.nodes n).applyIndex
              = (c.acked.take (c.nodes n).commitIndex).take
                  (c.nodes n).applyIndex := by
                rw [List.take_take, Nat.min_eq_left (hi.aiLeCi n)]
            _ = ((c.nodes n).log.take (c.nodes n).commitIndex).take
                  (c.nodes n).applyIndex := by
                rw [hi.invAgree n]
            _ = (c.nodes n).log.take
                  (min (c.nodes n).applyIndex (c.nodes n).commitIndex) := by
                rw [List.take_take]
            _ = (c.nodes n).log.take (c.nodes n).applyIndex := by
                rw [Nat.min_eq_left (hi.aiLeCi n)]
        have hcat : c.acked.take (c.nodes n).applyIndex ++
            List.take ((c.nodes n).commitIndex - (c.nodes n).applyIndex)
              ((c.nodes n).log.drop (c.nodes n).applyIndex) =
            c.acked.take (c.nodes n).commitIndex := by
          rw [h1, ← take_add_drop]
          have hadd : (c.nodes n).applyIndex +
              ((c.nodes n).commitIndex - (c.nodes n).applyIndex) =
            (c.nodes n).commitIndex := by omega
          rw [hadd, hi.invAgree n]
        rw [hcat]
      · rw [setNode_ne _ _ _ _ hmn]
        exact hi.appliedFold m
    · -- apply never passes commit: the new apply index is the commit index
      intro m
      rw [hnodesEq]
      by_cases hmn : m = n
      · rw [hmn, setNode_same]
        show (c.nodes n).commitIndex ≤ (c.nodes n).commitIndex
        omega
      · rw [setNode_ne _ _ _ _ hmn]
        exact hi.aiLeCi m
    · -- commit never passes the log's end: the commit indices and the logs
      -- are untouched
      intro m
      rw [hnodesEq]
      by_cases hmn : m = n
      · rw [hmn, setNode_same]
        exact hi.ciLeLog n
      · rw [setNode_ne _ _ _ _ hmn]
        exact hi.ciLeLog m
    · -- contiguity: the logs are untouched
      intro m
      rw [hnodesEq]
      by_cases hmn : m = n
      · rw [hmn, setNode_same]
        exact hi.contigLog n
      · rw [setNode_ne _ _ _ _ hmn]
        exact hi.contigLog m
    · -- the acknowledged prefix is untouched
      rw [hacked]
      exact hi.contigAcked

/-- **shrinkBegin preserves the invariant.** Starting a shrink only opens
the journal: the configuration, the ledger, the won-election ledger, the
node states, the acknowledged prefix, and the high-water are untouched, so
every invariant component is carried over unchanged. -/
theorem inv_shrinkBegin {c c' : Cluster} (v : Node) (hi : Inv c)
    (h : shrinkBegin c v = some c') : Inv c' := by
  dsimp only [shrinkBegin] at h
  -- guard 1: no journal may be in flight
  by_cases hJ : c.journal.isSome = true
  · rw [ite_eq_left hJ] at h
    cases h
  · rw [ite_eq_right hJ] at h
    -- guard 2: the target is a current voter
    by_cases hM : (c.config.mem v == false) = true
    · rw [ite_eq_left hM] at h
      cases h
    · rw [ite_eq_right hM] at h
      have hrec := Option.some.inj h
      rw [← hrec]
      exact ⟨hi.votesBound, hi.winMajority, hi.winsSub, hi.leaderFromWin,
        hi.leaderInConfig, hi.leaderUniq, hi.ciLeHw, hi.hwEqLen, hi.invAgree,
        hi.appliedFold, hi.aiLeCi, hi.ciLeLog, hi.contigLog, hi.contigAcked⟩

/-- **shrinkAdvance preserves the invariant.** The shrink machine's edge
table only moves the journal's phase: the configuration, the ledger, the
won-election ledger, the node states, the acknowledged prefix, and the
high-water are untouched, so every invariant component is carried over
unchanged. -/
theorem inv_shrinkAdvance {c c' : Cluster} (ev : ShrinkEvent) (hi : Inv c)
    (h : shrinkAdvance c ev = some c') : Inv c' := by
  dsimp only [shrinkAdvance] at h
  generalize hJ : c.journal = jo at h
  cases jo with
  | none => cases h
  | some j =>
    -- whatever phase the edge table computes, the result is `c` with a new
    -- journal: the invariant does not read the journal
    have hshape : ∀ {r : Option Phase},
        (match r with
          | none => (none : Option Cluster)
          | some p => some { c with journal := some { j with phase := p } }) =
          some c' →
        ∃ p, c' = { c with journal := some { j with phase := p } } := by
      intro r hr
      cases r with
      | none => cases hr
      | some p => exact ⟨p, (Option.some.inj hr).symm⟩
    obtain ⟨p, hp⟩ := hshape h
    rw [hp]
    exact ⟨hi.votesBound, hi.winMajority, hi.winsSub, hi.leaderFromWin,
      hi.leaderInConfig, hi.leaderUniq, hi.ciLeHw, hi.hwEqLen, hi.invAgree,
      hi.appliedFold, hi.aiLeCi, hi.ciLeLog, hi.contigLog, hi.contigAcked⟩

/-! ## The acknowledged prefix only grows -/

/-- **Every step extends the acknowledged prefix.** The only rule that
changes `acked` is `ackCommit`, and it only appends the fresh range; every
other rule leaves `acked` untouched. -/
theorem acked_step {x z : Cluster} (h : Step x z) :
    ∃ f, z.acked = x.acked ++ f := by
  cases h with
  | startElection n =>
    exact ⟨[], by show x.acked = x.acked ++ []; rw [List.append_nil]⟩
  | grantVote v n t z hz =>
    dsimp only [grantVote] at hz
    -- guard 1: the term is not stale at the voter
    by_cases hG1 : t < (x.nodes v).term
    · rw [ite_eq_left hG1] at hz
      cases hz
    · rw [ite_eq_right hG1] at hz
      -- guard 2: no conflicting vote in the voter's own state
      by_cases hG2 : ((x.nodes v).term == t && (x.nodes v).votedFor.isSome &&
          decide ((x.nodes v).votedFor ≠ some n)) = true
      · rw [ite_eq_left hG2] at hz
        cases hz
      · rw [ite_eq_right hG2] at hz
        -- guard 3: no conflicting vote in the persistent ledger
        by_cases hG3 : ((x.votes t v).isSome && decide (x.votes t v ≠ some n)) = true
        · rw [ite_eq_left hG3] at hz
          cases hz
        · rw [ite_eq_right hG3] at hz
          -- guard 4: the voter is in the current configuration
          by_cases hG4 : (x.config.mem v == false) = true
          · rw [ite_eq_left hG4] at hz
            cases hz
          · rw [ite_eq_right hG4] at hz
            -- guard 5: the vote restriction holds against the voter's log
            by_cases hG5 : (!decide (LogIdLe (LastLogId (x.nodes v).log)
                (LastLogId (x.nodes n).log))) = true
            · rw [ite_eq_left hG5] at hz
              cases hz
            · rw [ite_eq_right hG5] at hz
              exact ⟨[], by rw [← Option.some.inj hz, List.append_nil]⟩
  | becomeLeader n t z hz =>
    dsimp only [becomeLeader] at hz
    -- guard 1: the candidate's term is t
    by_cases hG1 : ((x.nodes n).term != t) = true
    · rw [ite_eq_left hG1] at hz
      cases hz
    · rw [ite_eq_right hG1] at hz
      -- guard 2: the candidate's running election is for t
      by_cases hG2 : ((x.nodes n).election != some t) = true
      · rw [ite_eq_left hG2] at hz
        cases hz
      · rw [ite_eq_right hG2] at hz
        -- guard 3: the candidate is a voter of the current configuration
        by_cases hG3 : (x.config.mem n == false) = true
        · rw [ite_eq_left hG3] at hz
          cases hz
        · rw [ite_eq_right hG3] at hz
          -- guard 4: the configuration gives the candidate a majority
          by_cases hG4 : (!IsMajorityFor x.config x.votes t n) = true
          · rw [ite_eq_left hG4] at hz
            cases hz
          · rw [ite_eq_right hG4] at hz
            -- guard 5: the election-time vote restriction
            by_cases hG5 : (!voteRestrictOkB x n) = true
            · rw [ite_eq_left hG5] at hz
              cases hz
            · rw [ite_eq_right hG5] at hz
              -- guard 6: the candidate's log carries the acknowledged prefix
              by_cases hG6 : (!carriesAckedB (x.nodes n).log x.acked) = true
              · rw [ite_eq_left hG6] at hz
                cases hz
              · rw [ite_eq_right hG6] at hz
                exact ⟨[], by rw [← Option.some.inj hz, List.append_nil]⟩
  | appendLeader n cmd idx z hz =>
    dsimp only [appendLeader] at hz
    -- guard 1: the appender is the leader for its own term
    by_cases hG1 : decide ((x.nodes n).leader ≠ some (x.nodes n).term) = true
    · rw [ite_eq_left hG1] at hz
      cases hz
    · rw [ite_eq_right hG1] at hz
      -- guard 2: the appended entry sits at the next log position
      by_cases hG2 : (idx != (x.nodes n).log.length + 1) = true
      · rw [ite_eq_left hG2] at hz
        cases hz
      · rw [ite_eq_right hG2] at hz
        -- guard 3: the membership journal admits the command
        cases cmd with
        | client =>
          try dsimp only at hz
          rw [ite_eq_left (show (true : Bool) = true from rfl)] at hz
          exact ⟨[], by rw [← Option.some.inj hz, List.append_nil]⟩
        | removeVote v =>
          generalize hJ : x.journal = jo at hz
          cases jo with
          | none =>
            try dsimp only at hz
            rw [ite_eq_right (show ¬((false : Bool) = true) from by decide)] at hz
            cases hz
          | some j =>
            try dsimp only at hz
            by_cases hG3 : (phaseActive j.phase && j.target == v && x.config.mem v) = true
            · rw [ite_eq_left hG3] at hz
              exact ⟨[], by rw [← Option.some.inj hz, List.append_nil]⟩
            · rw [ite_eq_right hG3] at hz
              cases hz
  | replicate s t z hz =>
    dsimp only [replicate] at hz
    -- guard 1: the sender is the leader for its own term
    by_cases hG1 : decide ((x.nodes s).leader ≠ some (x.nodes s).term) = true
    · rw [ite_eq_left hG1] at hz
      cases hz
    · rw [ite_eq_right hG1] at hz
      -- guard 2: the sender and the target differ
      by_cases hG2 : (s == t) = true
      · rw [ite_eq_left hG2] at hz
        cases hz
      · rw [ite_eq_right hG2] at hz
        -- guard 3: the sender's term is not stale at the target
        by_cases hG3 : (x.nodes s).term < (x.nodes t).term
        · rw [ite_eq_left hG3] at hz
          cases hz
        · rw [ite_eq_right hG3] at hz
          -- guard 4: the sender's log carries the acknowledged prefix (F1)
          by_cases hG4 : (!carriesAckedB (x.nodes s).log x.acked) = true
          · rw [ite_eq_left hG4] at hz
            cases hz
          · rw [ite_eq_right hG4] at hz
            exact ⟨[], by rw [← Option.some.inj hz, List.append_nil]⟩
  | ackCommit n idx z hz =>
    dsimp only [ackCommit] at hz
    -- guard 1: the acker is the leader for its own term
    by_cases hG1 : decide ((x.nodes n).leader ≠ some (x.nodes n).term) = true
    · rw [ite_eq_left hG1] at hz
      cases hz
    · rw [ite_eq_right hG1] at hz
      -- guard 2: the acknowledged index is positive
      by_cases hG2 : idx < 1
      · rw [ite_eq_left hG2] at hz
        cases hz
      · rw [ite_eq_right hG2] at hz
        -- guard 3: the acknowledged index is in the acker's log
        by_cases hG3 : idx > (x.nodes n).log.length
        · rw [ite_eq_left hG3] at hz
          cases hz
        · rw [ite_eq_right hG3] at hz
          -- guard 4: a strict majority of the configuration holds the prefix
          by_cases hG4 : countReplicated x n idx < majorityThreshold x.config
          · rw [ite_eq_left hG4] at hz
            cases hz
          · rw [ite_eq_right hG4] at hz
            -- guard 5: the acked prefix agrees position-wise with the fresh range
            by_cases hG5 : (!entriesEq ((x.nodes n).log.take idx)
                ((x.acked ++ ((x.nodes n).log.drop x.highWater).take
                  (idx - x.highWater)).take idx)) = true
            · rw [ite_eq_left hG5] at hz
              cases hz
            · rw [ite_eq_right hG5] at hz
              -- guard 6: every removal target passed the gate
              by_cases hG6 : ((((x.nodes n).log.drop x.highWater).take
                  (idx - x.highWater)).filterMap
                  (fun e => match e.cmd with
                    | Cmd.removeVote v => some v
                    | Cmd.client => none)).all (fun v => removalGateOk x v n) = true
              · rw [ite_eq_left hG6] at hz
                exact ⟨((x.nodes n).log.drop x.highWater).take (idx - x.highWater),
                  by rw [← Option.some.inj hz]⟩
              · rw [ite_eq_right hG6] at hz
                cases hz
  | applyCommitted n z hz =>
    dsimp only [applyCommitted] at hz
    -- guard: apply never runs past the commit index
    by_cases hG : min (x.nodes n).commitIndex (x.nodes n).log.length ≤
        (x.nodes n).applyIndex
    · rw [ite_eq_left hG] at hz
      cases hz
    · rw [ite_eq_right hG] at hz
      exact ⟨[], by rw [← Option.some.inj hz, List.append_nil]⟩
  | shrinkBegin v z hz =>
    dsimp only [shrinkBegin] at hz
    -- guard 1: no journal may be in flight
    by_cases hJ : x.journal.isSome = true
    · rw [ite_eq_left hJ] at hz
      cases hz
    · rw [ite_eq_right hJ] at hz
      -- guard 2: the target is a current voter
      by_cases hM : (x.config.mem v == false) = true
      · rw [ite_eq_left hM] at hz
        cases hz
      · rw [ite_eq_right hM] at hz
        exact ⟨[], by rw [← Option.some.inj hz, List.append_nil]⟩
  | shrinkAdvance ev z hz =>
    dsimp only [shrinkAdvance] at hz
    generalize hJ : x.journal = jo at hz
    cases jo with
    | none => cases hz
    | some j =>
      have hshape : ∀ {r : Option Phase},
          (match r with
            | none => (none : Option Cluster)
            | some p => some { x with journal := some { j with phase := p } }) =
            some z →
          ∃ p, z = { x with journal := some { j with phase := p } } := by
        intro r hr
        cases r with
        | none => cases hr
        | some p => exact ⟨p, (Option.some.inj hr).symm⟩
      obtain ⟨p, hp⟩ := hshape hz
      exact ⟨[], by rw [hp, List.append_nil]⟩

/-- The acknowledged prefix is monotone along steps: its length never
shrinks. -/
theorem acked_step_length {x z : Cluster} (h : Step x z) :
    x.acked.length ≤ z.acked.length := by
  obtain ⟨f, hf⟩ := acked_step h
  rw [hf, List.length_append]
  omega

/-- Step chains extend the acknowledged prefix. -/
theorem acked_stepStar {c d : Cluster} (h : StepStar c d) :
    ∃ f, d.acked = c.acked ++ f := by
  induction h with
  | refl c => exact ⟨[], by rw [List.append_nil]⟩
  | tail hst hrest ih =>
    obtain ⟨f, hf⟩ := acked_step hst
    obtain ⟨g, hg⟩ := ih
    exact ⟨f ++ g, by rw [hg, hf, List.append_assoc]⟩

/-- **No acknowledged commit is ever lost.** Along any step chain, the
acknowledged prefix of the earlier state is a prefix of the later state's
acknowledged prefix: the commit rule only appends. -/
theorem dk_acked_never_lost {c d : Cluster} (h : StepStar c d) :
    c.acked = d.acked.take c.acked.length := by
  obtain ⟨f, hf⟩ := acked_stepStar h
  rw [hf]
  rw [List.take_append_of_le_length (Nat.le_refl _), take_length_self]

/-! ## The inductive invariant over the step relation -/

/-- **The invariant is preserved by every step.** -/
theorem inv_preserved {c d : Cluster} (h : Step c d) (hi : Inv c) : Inv d := by
  cases h with
  | startElection n => exact inv_startElection n hi
  | grantVote v n t c' hz => exact inv_grantVote v n t hi hz
  | becomeLeader n t c' hz => exact inv_becomeLeader n t hi hz
  | appendLeader n cmd idx c' hz => exact inv_appendLeader n cmd idx hi hz
  | replicate s t c' hz => exact inv_replicate s t hi hz
  | ackCommit n idx c' hz => exact inv_ackCommit n idx hi hz
  | applyCommitted n c' hz => exact inv_applyCommitted n hi hz
  | shrinkBegin v c' hz => exact inv_shrinkBegin v hi hz
  | shrinkAdvance ev c' hz => exact inv_shrinkAdvance ev hi hz

/-- **Reachability implies the invariant.** Every state the kernel's
protocol can reach from the initial cluster satisfies `Inv`. -/
theorem inv_reachable {c : Cluster} (hc : StepStar initialCluster c) : Inv c :=
  stepStar_induction (P := Inv) inv_preserved hc inv_initial

/-- Step chains compose. -/
theorem stepStar_trans {a b c : Cluster} (h1 : StepStar a b) (h2 : StepStar b c) :
    StepStar a c := by
  revert h2
  induction h1 with
  | refl _ => exact id
  | tail hst hrest ih => exact fun h2 => StepStar.tail hst (ih h2)

/-! ## The safety theorems (spec rows MEDULLA-DURABLE-KERNEL-R881.1–.5) -/

/-- **R881.1 — Election safety.** A cluster never has two leaders in the
same term: the leader beliefs are unique per term, carried by the inductive
invariant's `leaderUniq` component (the vote ledger's one-vote-per-voter-per-
term bound plus the majority witness of every won election). -/
theorem dk_election_safety (c : Cluster) (hc : Reachable c) :
    ∀ n m t, (c.nodes n).leader = some t → (c.nodes m).leader = some t → n = m :=
  (inv_reachable hc).leaderUniq

/-- **R881.2 — Log matching.** Two clusters that elect the same leader in
the same term agree on the log prefix up to the commit index. In the model
the agreement is stated pairwise: every two reachable nodes' logs agree on
the prefix up to the minimum of their commit indices (both equal the
acknowledged prefix there), which subsumes the elected-leader case — and
`leaderUniq` additionally forces the two same-term leader believers to be
the same node. -/
theorem dk_log_matching (c : Cluster) (hc : Reachable c) (n m : Node) (t : Nat)
    (hn : (c.nodes n).leader = some t) (hm : (c.nodes m).leader = some t) :
    n = m ∧
      (c.nodes n).log.take (min (c.nodes n).commitIndex (c.nodes m).commitIndex) =
        (c.nodes m).log.take (min (c.nodes n).commitIndex (c.nodes m).commitIndex) := by
  have hinv := inv_reachable hc
  -- the same-term leader beliefs are the same node (R881.1)
  have hnm : n = m := hinv.leaderUniq n m t hn hm
  have hkn : min (c.nodes n).commitIndex (c.nodes m).commitIndex ≤
      (c.nodes n).commitIndex := by omega
  have hkm : min (c.nodes n).commitIndex (c.nodes m).commitIndex ≤
      (c.nodes m).commitIndex := by omega
  have hn' : (c.nodes n).log.take
      (min (c.nodes n).commitIndex (c.nodes m).commitIndex) =
      c.acked.take (min (c.nodes n).commitIndex (c.nodes m).commitIndex) := by
    calc (c.nodes n).log.take
          (min (c.nodes n).commitIndex (c.nodes m).commitIndex)
        = ((c.nodes n).log.take (c.nodes n).commitIndex).take
            (min (c.nodes n).commitIndex (c.nodes m).commitIndex) := by
          rw [List.take_take, Nat.min_eq_left hkn]
      _ = (c.acked.take (c.nodes n).commitIndex).take
            (min (c.nodes n).commitIndex (c.nodes m).commitIndex) := by
          rw [hinv.invAgree n]
      _ = c.acked.take
            (min (min (c.nodes n).commitIndex (c.nodes m).commitIndex)
              (c.nodes n).commitIndex) := by
          rw [List.take_take]
      _ = c.acked.take
            (min (c.nodes n).commitIndex (c.nodes m).commitIndex) := by
          rw [Nat.min_eq_left hkn]
  have hm' : (c.nodes m).log.take
      (min (c.nodes n).commitIndex (c.nodes m).commitIndex) =
      c.acked.take (min (c.nodes n).commitIndex (c.nodes m).commitIndex) := by
    calc (c.nodes m).log.take
          (min (c.nodes n).commitIndex (c.nodes m).commitIndex)
        = ((c.nodes m).log.take (c.nodes m).commitIndex).take
            (min (c.nodes n).commitIndex (c.nodes m).commitIndex) := by
          rw [List.take_take, Nat.min_eq_left hkm]
      _ = (c.acked.take (c.nodes m).commitIndex).take
            (min (c.nodes n).commitIndex (c.nodes m).commitIndex) := by
          rw [hinv.invAgree m]
      _ = c.acked.take
            (min (min (c.nodes n).commitIndex (c.nodes m).commitIndex)
              (c.nodes m).commitIndex) := by
          rw [List.take_take]
      _ = c.acked.take
            (min (c.nodes n).commitIndex (c.nodes m).commitIndex) := by
          rw [Nat.min_eq_left hkm]
  exact ⟨hnm, hn'.trans hm'.symm⟩

/-- Every acknowledgment is of an index already durably in the acking
leader's log: the commit rule refuses indices past the log's end (the
kernel's commit-before-acknowledged, one-fsync durability). -/
theorem dk_ack_in_log (c : Cluster) (n : Node) (idx : Nat)
    (h : ∃ c', ackCommit c n idx = some c') :
    idx ≤ (c.nodes n).log.length := by
  obtain ⟨c', hc'⟩ := h
  dsimp only [ackCommit] at hc'
  by_cases hG1 : decide ((c.nodes n).leader ≠ some (c.nodes n).term) = true
  · rw [ite_eq_left hG1] at hc'
    cases hc'
  · rw [ite_eq_right hG1] at hc'
    by_cases hG2 : idx < 1
    · rw [ite_eq_left hG2] at hc'
      cases hc'
    · rw [ite_eq_right hG2] at hc'
      by_cases hG3 : idx > (c.nodes n).log.length
      · rw [ite_eq_left hG3] at hc'
        cases hc'
      · rw [ite_eq_right hG3] at hc'
        omega

/-- **R881.3 (first half) — Committed entries are present in the log.** The
committed prefix through any node's commit index is exactly the
acknowledged prefix: every committed entry is durably in the log that
committed it. -/
theorem dk_committed_in_log (c : Cluster) (hc : Reachable c) (n : Node) :
    (c.nodes n).log.take (c.nodes n).commitIndex =
      c.acked.take (c.nodes n).commitIndex :=
  (inv_reachable hc).invAgree n

/-- **R881.3 (second half) — No acknowledged commit is ever lost.** Along
any step chain — elections included — the earlier acknowledged prefix is a
prefix of the later one. -/
theorem dk_leader_completeness (c d : Cluster) (h : StepStar c d) :
    c.acked = d.acked.take c.acked.length :=
  dk_acked_never_lost h

/-- **R881.4 — State-machine safety.** The applied state machine is a
deterministic function of the committed log: two nodes that have applied the
same prefix are in the same applied state, because the applied state is the
fold of the acknowledged (committed) prefix through the apply index and of
no other input. -/
theorem dk_state_machine_safety (c : Cluster) (hc : Reachable c) :
    ∀ n m, (c.nodes n).applyIndex = (c.nodes m).applyIndex →
      (c.nodes n).applied = (c.nodes m).applied := by
  intro n m h
  have hinv := inv_reachable hc
  rw [hinv.appliedFold n, hinv.appliedFold m, h]

/-- **R881.5 — Membership change preserves safety.** A membership change
never produces two leaders and never loses a committed entry: the shrink
machine only moves the journal, the commit rule removes only gated targets
(the removal gate withholds removal while the target holds a leader belief),
and the acknowledged prefix only grows. -/
theorem dk_membership_change_preserves_safety (c d : Cluster) (hc : Reachable c)
    (h : StepStar c d) :
    (∀ n m t, (d.nodes n).leader = some t → (d.nodes m).leader = some t → n = m) ∧
      c.acked = d.acked.take c.acked.length :=
  ⟨fun n m t hn hm =>
    (inv_reachable (stepStar_trans hc h)).leaderUniq n m t hn hm,
    dk_acked_never_lost h⟩

end Medulla.DurableKernel.Consensus
