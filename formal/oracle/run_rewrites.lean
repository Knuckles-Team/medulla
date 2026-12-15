import models.query_rewrites

/-!
# The query-rewrite model's battery driver (MEDULLA-FEDERATED-QUERY-R757.1)

Run under the pinned toolchain (`lake env lean oracle/run_rewrites.lean`
from `formal/`, driven by `scripts/reasoning_oracle.py`): evaluate the
model's committed rewrite battery — the engine's answer-preserving rewrite
cases and the planted answer-changing cases — through the model's own
checker (`checkCase`), and print one section marker plus one
tab-separated line per case:

    #engine / #planted
    name \t rule \t rule-arg \t fetch-keys \t source-limit \t join-keys
      \t limit \t source \t verdict \t answers-before \t answers-after

`-` is `none`, `;` separates list elements, a row renders as `key:payload`
(`k0`, `k1`, `k2` are the model's finite key domain). The driver is a
script (outside both lean libs): `#eval` runs it under `lake env lean` —
refusals fail the run, the verdicts go to stdout. The model's theorems
(`rewrite_rules_are_sound`, `engine_cases_are_sound`,
`planted_cases_are_refused`) are checked by the build this driver runs
against; this driver never re-proves them.
-/

open QueryRewrites

namespace RewritesDriver

def keyName : Key → String
  | .k0 => "k0"
  | .k1 => "k1"
  | .k2 => "k2"

def rowStr : Row → String
  | (k, n) => keyName k ++ ":" ++ toString n

def joinStr (sep : String) (xs : List String) : String :=
  String.intercalate sep xs

def rowsStr (xs : List Row) : String := joinStr ";" (xs.map rowStr)

def keysStr (ks : List Key) : String := joinStr ";" (ks.map keyName)

def optKeysStr : Option (List Key) → String
  | none => "-"
  | some ks => keysStr ks

def optNatStr : Option Nat → String
  | none => "-"
  | some n => toString n

def ruleStr : RewriteRule → String
  | .keyPushdown _ => "keyPushdown"
  | .limitPushdown => "limitPushdown"

def ruleArgStr : RewriteRule → String
  | .keyPushdown ks => keysStr ks
  | .limitPushdown => "-"

def caseLine (c : Case) : String :=
  c.name ++ "\t" ++ ruleStr c.rule ++ "\t" ++ ruleArgStr c.rule ++ "\t" ++
    optKeysStr c.plan.fetchKeys ++ "\t" ++ optNatStr c.plan.sourceLimit ++ "\t" ++
    keysStr c.plan.joinKeys ++ "\t" ++ optNatStr c.plan.limit ++ "\t" ++
    rowsStr c.source ++ "\t" ++
    (if checkCase c then "1" else "0") ++ "\t" ++
    rowsStr (answers c.plan c.source) ++ "\t" ++
    rowsStr (answers (apply c.rule c.plan) c.source)

def main : IO Unit := do
  IO.println "#engine"
  for c in engineCases do
    IO.println (caseLine c)
  IO.println "#planted"
  for c in plantedCases do
    IO.println (caseLine c)

-- The driver is a script (outside both lean libs): `#eval` runs it under
-- `lake env lean oracle/run_rewrites.lean` — the verdicts go to stdout,
-- refusals fail the run.
#eval main
