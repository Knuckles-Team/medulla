import models.query_translation

/-!
# The query-translation model's battery driver (MEDULLA-FEDERATED-QUERY-R757.2)

Run under the pinned toolchain (`lake env lean oracle/run_translation.lean`
from `formal/`, driven by `scripts/reasoning_oracle.py`): evaluate the
model's translation battery — the engine's openCypher → SPARQL SELECT
compile over closed queries — and print one section marker plus one
tab-separated line per case:

    #engine / #planted
    name \t verdict \t engine-answers \t sparql-answers

`verdict` is `1` when the compiled translation's answer set equals the
original query's answer set (the engine cases must agree; the planted
translation errors must not). Answers render as `;`-separated tuples of
`,`-separated node ids; the empty field is the empty answer set. The
driver is a script (outside both lean libs): `#eval` runs it under
`lake env lean` — refusals fail the run, the verdicts go to stdout. The
model's theorems (`translation_equivalence`, the witness battery) are
checked by the build this driver runs against; this driver never
re-proves them.
-/

open QueryTranslation

namespace TranslationDriver

def tupleStr (t : List Nat) : String :=
  String.intercalate "," (t.map toString)

def answersStr (xs : List (List Nat)) : String :=
  String.intercalate ";" (xs.map tupleStr)

def verdictStr (agree : Bool) : String :=
  if agree then "1" else "0"

def engineLine (name : String) (q : Query) (view : View) (g : Graph) : String :=
  let eng := cypherAnswers q view g
  let spq := sparqlAnswers (compile q view) g view
  name ++ "\t" ++ verdictStr (spq == eng) ++ "\t" ++ answersStr eng ++
    "\t" ++ answersStr spq

def plantedLine (name : String) (q : Query) (view : View) (g : Graph)
    (planted : SparqlPlan) : String :=
  let eng := cypherAnswers q view g
  let pla := sparqlAnswers planted g view
  name ++ "\t" ++ verdictStr (pla == eng) ++ "\t" ++ answersStr eng ++
    "\t" ++ answersStr pla

-- The engine cases: the compile over the modelled query language
-- preserves the answer set (closed instances of
-- `translation_equivalence`, evaluated).
def engineCases : List (String × Query × View × Graph) :=
  [ ("witness-path", witnessQuery, witnessView, witnessGraph)
  , ("two-hop-filter-limit", exampleQuery2, witnessView, exampleGraph2) ]

-- The planted translation errors: each really changes the answer set,
-- so the model's checker refuses it (the refusal is honest).
def plantedCases :
    List (String × Query × View × Graph × (Query → View → SparqlPlan)) :=
  [ ("flip-orientation", witnessQuery, witnessView, witnessGraph,
      compilePlantedFlip)
  , ("wrong-class", witnessQuery, witnessView, witnessGraph,
      compilePlantedWrongClass)
  , ("wrong-projection", witnessQuery, witnessView, witnessGraph,
      compilePlantedBadProjection) ]

def main : IO Unit := do
  IO.println "#engine"
  for (name, q, view, g) in engineCases do
    IO.println (engineLine name q view g)
  IO.println "#planted"
  for (name, q, view, g, plant) in plantedCases do
    IO.println (plantedLine name q view g (plant q view))

#eval main
