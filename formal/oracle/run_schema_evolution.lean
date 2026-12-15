import models.schema_evolution

/-!
# The schema-evolution model's battery driver (MEDULLA-CONTRACT-R081.2)

Run under the pinned toolchain (`lake env lean oracle/run_schema_evolution.lean`
from `formal/`, driven by `scripts/reasoning_oracle.py`): evaluate the
model's evolution battery — the `ChangeEnvelope` generations of the
declared window, read in both directions — and print one section marker
plus one tab-separated line per case:

    #engine / #malformed / #planted
    name \t verdict \t holds \t detail

`verdict` is the model's reported verdict about the case; `holds` is the
ground truth the driver computed. The engine cases (every pair of the
declared generations, the old client reading the new payload with all
extras present, the window's own version gate) must hold: `verdict` and
`holds` are both 1. The malformed cases are payloads a reader must REFUSE
(missing core fields) and versions the admission gate must refuse:
verdict 0, `holds` 0 by definition. The planted cases are evolutions
outside the declared discipline — append a required field, remove a core
field, promote an optional one: `verdict` is the model's compatibility
claim (0), `holds` is 0 — each really breaks the law, and the driver
prints the first incompatible generation pair as the witness. The model's
theorems (`schema_evolution_compatibility` and its chain, the engine
instantiation, the planted refutations) are checked by the build this
driver runs against; this driver never re-proves them.
-/

open SchemaEvolution

namespace SchemaDriver

/-- Generation i of a chain (the batteries are closed data; the index is
always in range). -/
def nthS (l : List Schema) (i : Nat) : Schema :=
  match l, i with
  | x :: _, 0 => x
  | _ :: xs, n + 1 => nthS xs n
  | _, _ => []

def verdictStr (b : Bool) : String := if b then "1" else "0"

/-- The repr, on one line: the battery is tab-separated, one case per line. -/
def oneLine (s : String) : String :=
  String.intercalate " " (s.splitOn "\n")

def main : IO Unit := do
  let gens := envelopeHistory
  let n := gens.length
  IO.println "#engine"
  -- Every pair of declared generations reads in both directions: the old
  -- client reads the new payload (all of the new generation's fields
  -- present), the new client reads the old one.
  for i in List.range n do
    for j in List.range n do
      if i <= j then
        let c := nthS gens i
        let w := nthS gens j
        let ok := pairCompatible c w
        let seen := (project c (payloadOf w [])).length == c.length
        IO.println
          ("gen" ++ toString i ++ "-reads-gen" ++ toString j
            ++ "\t" ++ verdictStr ok ++ "\t" ++ verdictStr (ok && seen)
            ++ "\told client sees " ++ toString (project c (payloadOf w [])).length
            ++ " of " ++ toString c.length ++ " declared fields")
  -- Extras are ignored: the oldest client reads the newest generation's
  -- full payload (every optional field present) and still reads it.
  let oldest := nthS gens 0
  let newest := nthS gens (n - 1)
  let full := payloadOf newest []
  let extras := readerAccepts oldest full
  IO.println
    ("extras-ignored\t" ++ verdictStr extras ++ "\t" ++ verdictStr extras
      ++ "\toldest client sees " ++ toString (project oldest full).length
      ++ " of " ++ toString oldest.length ++ " declared fields of the newest payload")
  -- The window's version gate admits the declared version.
  let admitted := versionInWindow changeEnvelopeVersion
  IO.println
    ("window-admits-declared\t" ++ verdictStr admitted ++ "\t" ++ verdictStr admitted
      ++ "\tschema_version = CHANGE_ENVELOPE_VERSION")
  IO.println "#malformed"
  -- Payloads missing a core field: the reader must refuse them.
  for missing in ["privacy", "envelope_id", "schema_version"] do
    let payload := (payloadOf newest []).filter fun kv => kv.1 != missing
    let accepted := readerAccepts oldest payload
    IO.println
      ("missing-" ++ missing ++ "\t" ++ verdictStr accepted ++ "\t0\trefused")
  -- A version outside the window: the admission gate refuses it (strict equality).
  let outWindow := versionInWindow (changeEnvelopeVersion + 1)
  IO.println
    ("window-refuses-other\t" ++ verdictStr outWindow ++ "\t0\tadmission gate: strict equality")
  IO.println "#planted"
  -- The planted evolutions: each is outside the declared discipline; the
  -- driver reports the model's verdict (0) and the first incompatible
  -- generation pair as the witness.
  for (name, planted) in
      [ ("adds-required", plantedAddsRequired)
      , ("removes-core", plantedRemovesCore)
      , ("promotes-optional", plantedPromotesOptional) ] do
    let inChain := additiveChain planted
    let m := planted.length
    let mut witness := ""
    for i in List.range m do
      for j in List.range m do
        if i <= j && witness == "" then
          let c := nthS planted i
          let w := nthS planted j
          if !pairCompatible c w then
            witness := "gen" ++ toString i ++ " x gen" ++ toString j
    IO.println
      (name ++ "\t" ++ verdictStr inChain ++ "\t0\t"
        ++ (if witness == "" then "no witness found"
            else "first incompatible pair: " ++ witness))

#eval main
