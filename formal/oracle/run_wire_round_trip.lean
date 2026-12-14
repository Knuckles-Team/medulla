import models.wire_round_trip

/-!
# The wire model's battery driver (MEDULLA-CONTRACT-R081.1)

Run under the pinned toolchain (`lake env lean oracle/run_wire_round_trip.lean`
from `formal/`, driven by `scripts/reasoning_oracle.py`): evaluate the
model's wire battery — the engine's wire contract over the modelled
fragment — and print one section marker plus one tab-separated line per
case:

    #engine / #malformed / #planted
    name \t verdict \t holds \t detail

`verdict` is the model's reported verdict about the case; `holds` is the
ground truth the driver computed. The engine cases (served methods, request
envelopes, results — closed instances of `wire_round_trip`) must hold:
`verdict` and `holds` are both 1 and the decoded value is the original.
The malformed cases are wires the honest decoder must REFUSE (verdict 0;
`holds` is 0 by definition — a rejected wire is not a round-trip). The
planted cases run a planted decoder against the honest one on a concrete
witness; `holds` is 1 only when the planted decoder agrees with the honest
one — each planted decoder really drifts, so `holds` is 0. The driver is a
script (outside both lean libs): `#eval` runs it under `lake env lean` —
refusals fail the run, the verdicts go to stdout. The model's theorems
(`wire_round_trip` and its chain) are checked by the build this driver runs
against; this driver never re-proves them.
-/

open WireRoundTrip

namespace WireDriver

-- The engine cases: closed instances of `wire_round_trip`, evaluated.

def methodCases : List (String × Method) :=
  [ ("addNode", .addNode "n1" [112, 114, 111, 112, 115])
  , ("createNodeIfAbsent", .createNodeIfAbsent "n2" [5])
  , ("removeNode", .removeNode "n3")
  , ("hasNode", .hasNode "n4")
  , ("getNodes", .getNodes)
  , ("getNodesByLabel-no-cursor", .getNodesByLabel "Task" none 10)
  , ("getNodesByLabel-cursor", .getNodesByLabel "Task" (some "n0009") 5) ]

def envelopeCases : List (String × ReqEnv) :=
  [ ( "envelope-minimal"
    , { id := 1, graph := "__commons__", authToken := "eg2.token"
      , agentId := none, traceId := none, method := .hasNode "n1" } )
  , ( "envelope-full"
    , { id := 42, graph := "agent:planner", authToken := "eg2.token2"
      , agentId := some "agent:planner"
      , traceId := some "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01"
      , method := .getNodesByLabel "Task" (some "n7") 3 } ) ]

def resultCases : List (String × ResVal) :=
  [ ("result-bool", .single (.bool true))
  , ("result-text", .single (.text "properties"))
  , ("result-bytes", .single (.bytes [1, 2, 3]))
  , ("result-node", .single (.node "n1" ["Task", "urgent"] [7]))
  , ("result-row-list", .list [ .node "n1" ["Task"] [1], .node "n2" [] [2, 3] ]) ]

-- The malformed wires: every one must be refused by the honest decoder.

def malformedCases : List (String × WVal) :=
  [ ("empty-map", .map [])
  , ("non-map", .nil)
  , ("unknown-tag", .map [ ("method", .text "DropTable") ])
  , ("non-text-tag", .map [ ("method", .nil) ])
  , ("wrong-params", .map [ ("method", .text "AddNode"), ("params", .nil) ])
  , ("missing-field"
    , .map [ ("method", .text "AddNode")
          , ("params", .map [ ("node_id", .text "n1") ]) ]) ]

-- The planted decoders, each with a concrete witness: the planted decoder's
-- output vs the honest decoder's on the same wire.

def plantedCases : List (String × WVal × (WVal → Option Method)) :=
  [ ("drops-cursor", encodeMethod (.getNodesByLabel "L" (.some "n5") 3)
    , decodeDropsCursor)
  , ("swaps-keys", encodeMethod .getNodes, decodeSwapsKeys)
  , ("defaults-empty", .map [], decodeDefaultsEmpty) ]

def verdictStr (b : Bool) : String := if b then "1" else "0"

/-- The repr, on one line: the battery is tab-separated, one case per line. -/
def oneLine (s : String) : String :=
  String.intercalate " " (s.splitOn "\n")

def main : IO Unit := do
  IO.println "#engine"
  for (name, m) in methodCases do
    let decoded := decodeMethod (encodeMethod m)
    let rt := decoded == some m
    IO.println
      (name ++ "\t" ++ verdictStr rt ++ "\t" ++ verdictStr rt ++ "\t" ++ oneLine (reprStr decoded))
  for (name, r) in envelopeCases do
    let decoded := decodeReqEnv (encodeReqEnv r)
    let rt := decoded == some r
    IO.println
      (name ++ "\t" ++ verdictStr rt ++ "\t" ++ verdictStr rt ++ "\t" ++ oneLine (reprStr decoded))
  for (name, v) in resultCases do
    let decoded := decodeRes (encodeRes v)
    let rt := decoded == some v
    IO.println
      (name ++ "\t" ++ verdictStr rt ++ "\t" ++ verdictStr rt ++ "\t" ++ oneLine (reprStr decoded))
  IO.println "#malformed"
  for (name, w) in malformedCases do
    let decoded := decodeMethod w
    let accepted := match decoded with | none => false | some _ => true
    IO.println
      (name ++ "\t" ++ verdictStr accepted ++ "\t0\t" ++ oneLine (reprStr decoded))
  IO.println "#planted"
  for (name, w, plant) in plantedCases do
    let pOut := plant w
    let hOut := decodeMethod w
    let agree := pOut == hOut
    IO.println
      (name ++ "\t" ++ verdictStr agree ++ "\t" ++ verdictStr agree ++ "\t" ++ oneLine (reprStr pOut))

#eval main
