import models.incremental_views

/-!
# The incremental-view model's battery driver (MEDULLA-INCREMENTAL-VIEWS-R017.1)

Run under the pinned toolchain (`lake env lean oracle/run_incremental.lean`
from `formal/`, driven by `scripts/reasoning_oracle.py`): evaluate the
model's maintenance battery — the engine's set-mode membership circuit over
a plan and an input sequence — and print one section marker plus one
tab-separated line per case:

    #engine / #planted
    name \t verdict \t maintained-view \t recompute-view (engine rows)
    name \t verdict \t maintained-view \t planted-view  (planted rows)

`verdict` is `1` when the two views agree (the engine cases must agree;
the planted maintenance rules must not). Views render as `,`-separated
node indices in the canonical serving order; the empty field is the empty
view. The driver is a script (outside both lean libs): `#eval` runs it
under `lake env lean` — refusals fail the run, the verdicts go to stdout.
The model's theorems (`incremental_equals_full_recompute` and its chain)
are checked by the build this driver runs against; this driver never
re-proves them.
-/

open IncrementalViews

namespace IncrementalDriver

/-- A stage predicate: props equal to a fixed natural number — the model's
`Scan`/`Filter` over props. -/
def predEq (k : Props) : Pred := fun props => props == k

/-- A stage predicate: props even. -/
def predEven : Pred := fun props => props % 2 == 0

/-- A node renders as its index in the canonical serving order. -/
def nodeIdStr : NodeId → String
  | .n0 => "0"
  | .n1 => "1"
  | .n2 => "2"
  | .n3 => "3"

def viewStr (xs : List NodeId) : String :=
  String.intercalate "," (xs.map nodeIdStr)

def verdictStr (agree : Bool) : String :=
  if agree then "1" else "0"

def engineLine (name : String) (ms : List Stage) (seq : List Change) : String :=
  let inc := incrementalView ms seq
  let full := recomputeView ms seq
  name ++ "\t" ++ verdictStr (inc == full) ++ "\t" ++ viewStr inc ++
    "\t" ++ viewStr full

def plantedLine (name : String) (ms : List Stage) (seq : List Change)
    (plant : List Stage → List Change → List NodeId) : String :=
  let inc := incrementalView ms seq
  let pla := plant ms seq
  name ++ "\t" ++ verdictStr (pla == inc) ++ "\t" ++ viewStr inc ++
    "\t" ++ viewStr pla

-- The plans: single-stage and two-stage membership plans over props.
def stageEq5 : List Stage := [{ pred := predEq 5, weight := fun _ => 0 }]
def stageEq7 : List Stage := [{ pred := predEq 7, weight := fun _ => 0 }]
def stages7Even : List Stage :=
  [ { pred := predEq 7, weight := fun _ => 0 }
  , { pred := predEven, weight := fun _ => 0 } ]

-- The engine cases: closed instances of `incremental_equals_full_recompute`,
-- evaluated — add/update/remove sequences over a plan.
def engineCases : List (String × List Stage × List Change) :=
  [ ("single-stage", stageEq5,
      [ Change.set .n0 5, Change.set .n1 9, Change.set .n0 7,
        Change.set .n2 5 ])
  , ("empty-source-rule", stages7Even, [ Change.set .n3 4 ]) ]

-- The planted maintenance rules: each really drifts from the recompute,
-- so the model's checker refuses it (the refusal is honest).
def plantedCases :
    List (String × List Stage × List Change ×
      (List Stage → List Change → List NodeId)) :=
  [ ("insert-only", stageEq7,
      [ Change.set .n0 7, Change.set .n0 9 ], plantedViewInsertOnly)
  , ("ignore-pred", stages7Even,
      [ Change.set .n1 8, Change.set .n0 7 ], plantedViewIgnorePred)
  , ("plain-intersection", stages7Even, [ Change.set .n3 4 ],
      plantedViewPlainIntersection) ]

def main : IO Unit := do
  IO.println "#engine"
  for (name, ms, seq) in engineCases do
    IO.println (engineLine name ms seq)
  IO.println "#planted"
  for (name, ms, seq, plant) in plantedCases do
    IO.println (plantedLine name ms seq plant)

#eval main
