import models.shape_validation

/-!
# The shape-validation model's battery driver (MEDULLA-FEDERATED-QUERY-R757.6)

Run under the pinned toolchain (`lake env lean
oracle/run_shape_validation.lean` from `formal/`, driven by
`scripts/reasoning_oracle.py`): evaluate the model's committed battery —
the SHACL and ShEx engine cases and the planted refusals — and print one
section marker plus one tab-separated line per case:

    #engine-shacl / #engine-shex / #planted-shacl / #planted-shex
    name \t verdict \t holds \t detail

`verdict` is the model's own checker's verdict about the committed case
(`checkShaclCase` / `checkShexCase`); `holds` is the driver's exactness
ground truth, computed independently of the case's stored report: the
engine pipeline's report over the case's shapes and graph EQUALS the
case's committed declared set (nothing invented, nothing missed) and the
`conforms` flag is derived from it. The detail is pipe-separated:

* SHACL: reported-conforms | reported-results | declared-results |
  shapes | graph — results are `;`-separated violations
  `focus,shape,componentIri,value` (`-` for no value); shapes are
  `;`-separated `shape,focus,path,minCount,maxCount,hasValue,allowed`
  (`-` for none, `+` inside the allowed list); graph triples are
  `;`-separated `s,p,o` (`n`/`p` + index are the model's finite domains).
* ShEx: reported-conforms | reported-verdicts | declared-verdicts |
  shape | graph | entries — verdicts are `;`-separated `0`/`1`; the shape
  is `closed,extra,constraints` (`-` for an empty extra; constraints are
  `;`-separated `pred,values,min,max`, `-` for no value set or an
  unbounded max); entries are `;`-separated `node,shapeLabel`.

The bound check recomputes the declared side independently (the
reference computation in `scripts/reasoning_oracle.py`) and accepts a
case only when verdict, ground truth and reference all agree; a planted
invented or missed violation is refused. The model's theorems
(`shacl_shex_validation_semantics`, its lemmas and the battery
theorems) are checked by the build this driver runs against; this driver
never re-proves them.
-/

open ShapeValidation

namespace ShapeDriver

def nodeName : Node → String
  | .n0 => "n0"
  | .n1 => "n1"
  | .n2 => "n2"
  | .n3 => "n3"

def predName : Pred → String
  | .p0 => "p0"
  | .p1 => "p1"
  | .p2 => "p2"

def verdictStr (b : Bool) : String := if b then "1" else "0"

def joinStr (sep : String) (xs : List String) : String :=
  String.intercalate sep xs

def tripleStr (t : Triple) : String :=
  nodeName t.subject ++ "," ++ predName t.predicate ++ "," ++ nodeName t.object

def graphStr (g : List Triple) : String := joinStr ";" (g.map tripleStr)

def violationStr (v : ShaclViolation) : String :=
  nodeName v.focus ++ "," ++ nodeName v.shape ++ "," ++ v.component ++ "," ++
    (match v.value with
     | none => "-"
     | some x => nodeName x)

def violationsStr (vs : List ShaclViolation) : String :=
  joinStr ";" (vs.map violationStr)

def optNodeStr : Option Node → String
  | none => "-"
  | some x => nodeName x

def optPredStr : Option Pred → String
  | none => "-"
  | some p => predName p

def optNatStr : Option Nat → String
  | none => "-"
  | some n => toString n

def nodesStr (xs : List Node) : String := joinStr "+" (xs.map nodeName)

def shaclShapeStr (s : ShaclShape) : String :=
  nodeName s.shape ++ "," ++ nodeName s.focus ++ "," ++ optPredStr s.path ++ "," ++
    optNatStr s.minCount ++ "," ++ optNatStr s.maxCount ++ "," ++ optNodeStr s.hasValue ++
    "," ++ (match s.allowed with
            | none => "-"
            | some xs => nodesStr xs)

def shaclCaseLine (c : ShaclCase) : String :=
  let report := shaclEngineReport c.shapes c.graph
  let exact := report.results == c.declared && report.conforms == c.declared.isEmpty
  c.name ++ "\t" ++ verdictStr (checkShaclCase c) ++ "\t" ++ verdictStr exact ++ "\t" ++
    verdictStr report.conforms ++ "|" ++ violationsStr report.results ++ "|" ++
    violationsStr c.declared ++ "|" ++ joinStr ";" (c.shapes.map shaclShapeStr) ++ "|" ++
    graphStr c.graph

def shexShapeStr (sh : ShExShape) : String :=
  verdictStr sh.closed ++ "," ++
    (if sh.extra.isEmpty then "-" else joinStr "+" (sh.extra.map predName)) ++ "," ++
    joinStr ";"
      (sh.constraints.map fun c =>
        predName c.predicate ++ "," ++
          (match c.values with
           | none => "-"
           | some vs => nodesStr vs) ++ "," ++
          toString c.min ++ "," ++ optNatStr c.max)

def entryStr (e : ShExEntry) : String := nodeName e.node ++ "," ++ e.shape

def boolsStr (bs : List Bool) : String := joinStr ";" (bs.map verdictStr)

def shexCaseLine (c : ShExCase) : String :=
  let report := shexEngineReport c.shape c.graph c.entries
  let verdicts := report.results.map ShExNodeResult.conforms
  let exact :=
    verdicts == c.declared && report.conforms == c.declared.all (fun b => b)
  c.name ++ "\t" ++ verdictStr (checkShexCase c) ++ "\t" ++ verdictStr exact ++ "\t" ++
    verdictStr report.conforms ++ "|" ++ boolsStr verdicts ++ "|" ++ boolsStr c.declared ++
    "|" ++ shexShapeStr c.shape ++ "|" ++ graphStr c.graph ++ "|" ++
    joinStr ";" (c.entries.map entryStr)

def main : IO Unit := do
  IO.println "#engine-shacl"
  for c in engineShaclCases do
    IO.println (shaclCaseLine c)
  IO.println "#engine-shex"
  for c in engineShexCases do
    IO.println (shexCaseLine c)
  IO.println "#planted-shacl"
  for c in plantedShaclCases do
    IO.println (shaclCaseLine c)
  IO.println "#planted-shex"
  for c in plantedShexCases do
    IO.println (shexCaseLine c)

-- The driver is a script (outside the lean libs): `#eval` runs it under
-- `lake env lean oracle/run_shape_validation.lean` — the verdicts go to
-- stdout, refusals fail the run.
#eval main
