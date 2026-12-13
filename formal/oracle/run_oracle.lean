import models.reasoning_fixpoint

/-!
# The differential oracle's model side (MEDULLA-FEDERATED-QUERY-R757.3/.5/.7)

Run under the pinned toolchain (`lake env lean oracle/run_oracle.lean`
from `formal/`, driven by `scripts/reasoning_oracle.py`): parse the
committed fixture file `oracle/fixtures/oracle_fixtures.txt`, mirror the
engine's rule AST and its `owl_rules.rs` built-in materialisation, assert
every program is in the modelled language (`programInLanguage`), run the
model evaluator (`reasonFacts`, the engine's bounded fixpoint under the
mirror's exact step accounting) and print the answers as JSON for the
differential comparison against the real Rust engine
(`crates/medulla-reasoner-datalog/tests/oracle_fixtures.rs`).

The fixture grammar is the declared subset (dyadic confidences,
fixed-point decimal terms, `,`-separated conjunctions, `->`
implication). The fixture layer's refusals (wide number forms, negated
atoms, unsafe rules, `owl:sameAs` heads) live in
`scripts/reasoning_oracle.py`, which validates the committed file before
this driver runs; this driver is strict — anything unexpected is a user
error, never a silent skip.
-/

open ReasonerModel

namespace Oracle

/-- Trim whitespace from both ends (the engine's `trim`). -/
def trimStr (s : String) : String :=
  String.ofList
    ((s.toList.dropWhile Char.isWhitespace).reverse.dropWhile Char.isWhitespace).reverse

/-- Drop the first `n` characters. -/
def dropStr (s : String) (n : Nat) : String :=
  String.ofList (s.toList.drop n)

/-- Take the first `n` characters. -/
def takeStr (s : String) (n : Nat) : String :=
  String.ofList (s.toList.take n)

/-- Does `s` end with `suffix`? -/
def endsWithStr (s suffix : String) : Bool :=
  if suffix.length ≤ s.length then
    dropStr s (s.length - suffix.length) == suffix
  else
    false

/-- Index of the first occurrence of `c`. -/
def indexOf (s : String) (c : Char) : Option Nat :=
  go s.toList 0
where
  go (cs : List Char) (i : Nat) : Option Nat :=
    match cs with
    | [] => none
    | x :: rest => if x == c then some i else go rest (i + 1)

/-- Index of the last occurrence of `c`. -/
def lastIndexOf (s : String) (c : Char) : Option Nat :=
  go s.toList 0 none
where
  go (cs : List Char) (i : Nat) (acc : Option Nat) : Option Nat :=
    match cs with
    | [] => acc
    | x :: rest => go rest (i + 1) (if x == c then some i else acc)

/-- Index of the first occurrence of the substring `sub`. -/
def indexOfSub (s sub : String) : Option Nat :=
  go s.toList 0
where
  go (cs : List Char) (i : Nat) : Option Nat :=
    match cs with
    | [] => none
    | _ :: rest =>
      if cs.take sub.length == sub.toList then some i
      else go rest (i + 1)

/-- The fixture number grammar: `[+-]?([0-9]+|[0-9]+\.[0-9]+)` — the
declared term subset (the model's `parseNum` domain). The engine's wider
number forms (exponents, `inf`, `nan`) are refused by the fixture
layer. -/
def isFixtureNumber (s : String) : Bool :=
  let cs := s.toList
  let cs1 :=
    match cs.head? with
    | some '-' | some '+' => String.ofList (cs.drop 1)
    | _ => s
  match cs1.splitOn "." with
  | [i] => i.length > 0 && i.all Char.isDigit
  | [i, f] =>
    i.length > 0 && f.length > 0 && i.all Char.isDigit && f.all Char.isDigit
  | _ => false

/-- A term in the fixture grammar (mirror of `syntax.rs` `parse_term`
over the declared subset): `?x` ⇒ variable; `<iri>` ⇒ constant kept
as-is; `"lit"` ⇒ constant stripped of its quotes; a fixture-domain
numeric ⇒ constant; a bare identifier ⇒ variable. -/
def parseTerm (t : String) : Option Term :=
  let t := trimStr t
  if t.isEmpty then
    none
  else if t.startsWith "?" then
    some (.var (dropStr t 1))
  else if t.startsWith "<" && endsWithStr t ">" then
    some (.konst t)
  else if t.startsWith "\"" then
    some (.konst (String.ofList ((t.toList.drop 1).take ((t.toList.length) - 2))))
  else if isFixtureNumber t then
    some (.konst t)
  else
    some (.var t)

/-- An atom `pred(t1, t2, …)` (mirror of `syntax.rs` `parse_atom`). -/
def parseAtom (src : String) : Option Atom :=
  let src := trimStr src
  match indexOf src '(' with
  | none => none
  | some openIdx =>
    if !endsWithStr src ")" then
      none
    else
      let pred := trimStr (takeStr src openIdx)
      let inner :=
        takeStr (dropStr src (openIdx + 1)) (src.length - openIdx - 2)
      let parsed :=
        inner.splitOn "," |>.foldl
          (fun (acc : Option (List Term)) a =>
            match acc with
            | none => none
            | some ts => (parseTerm a).map (fun t => ts ++ [t]))
          (some [])
      match parsed with
      | none => none
      | some ts =>
        if ts.isEmpty then none else some ⟨pred, ts⟩

/-- A conjunction of atoms (mirror of `syntax.rs` `parse_atom_list`
over the fixture subset: top-level `,` separators only). -/
def parseAtomList (src : String) : Option (List Atom) :=
  go (trimStr src).toList 0 [] []
where
  go (cs : List Char) (depth : Nat) (cur : List Char) (out : List Atom) :
      Option (List Atom) :=
    match cs with
    | [] =>
      let piece := String.ofList cur
      if (trimStr piece).isEmpty then
        some out
      else
        match parseAtom piece with
        | none => none
        | some a => some (out ++ [a])
    | c :: rest =>
      if c == '(' then
        go rest (depth + 1) (cur ++ [c]) out
      else if c == ')' then
        go rest (depth - 1) (cur ++ [c]) out
      else if c == ',' && depth == 0 then
        let piece := String.ofList cur
        if (trimStr piece).isEmpty then
          go rest depth [] out
        else
          match parseAtom piece with
          | none => none
          | some a => go rest depth [] (out ++ [a])
      else
        go rest depth (cur ++ [c]) out

/-- Strip a trailing `@conf` (engine `extract_trailing_confidence`): when
the suffix parses as a fixture number the conf is clamped and the suffix
removed; otherwise the string is unchanged and the conf is `1`. -/
def stripTrailingConf (s : String) : String × Rat :=
  match lastIndexOf s '@' with
  | none => (s, (1 : Rat))
  | some atIdx =>
    let tail := trimStr (dropStr s (atIdx + 1))
    if isFixtureNumber tail then
      match parseNum tail with
      | some c => (trimStr (takeStr s atIdx), clampConf c)
      | none => (s, (1 : Rat))
    else
      (s, (1 : Rat))

/-- Strip a leading `name:` (engine `extract_leading_name`): a bare
identifier before the first `:` that is not `:-` and whose prefix holds
no `(` or `<`. -/
def extractLeadingName (s : String) : String × String :=
  match indexOf s ':' with
  | none => (s, "")
  | some colon =>
    let headPart := takeStr s colon
    let notDatalog := (dropStr s colon).toList.take 2 != ":-".toList
    let looksLikeName :=
      !headPart.toList.contains '(' && !headPart.toList.contains '<' &&
        !(trimStr headPart).isEmpty
    if notDatalog && looksLikeName then
      (trimStr (dropStr s (colon + 1)), trimStr headPart)
    else
      (s, "")

/-- The rule text of the fixture grammar (mirror of `syntax.rs`
`Rule::parse` over the declared subset): trailing `@conf`, leading
`name:`, the `->` implication, and the range-restriction safety check
(the engine's own parser refusal). -/
def parseRuleText (src : String) : Option Rule :=
  let s0 := trimStr src
  if s0.isEmpty then
    none
  else
    let (s1, conf) := stripTrailingConf s0
    let (s2, name0) := extractLeadingName s1
    match indexOfSub s2 "->" with
    | none => none
    | some arrow =>
      match parseAtomList (takeStr s2 arrow), parseAtomList (dropStr s2 (arrow + 2)) with
      | some body, some head =>
        match head with
        | [] => none
        | h :: _ =>
          let name :=
            if name0.isEmpty then "rule:" ++ stripAngles h.pred else name0
          -- range restriction (the engine's parser refusal)
          let bvars :=
            body.flatMap fun a =>
              a.args.filterMap fun
                | .var v => some v
                | _ => none
          let unsafeFound :=
            head.foldl
              (fun acc h =>
                acc ||
                  h.args.foldl
                    (fun acc t =>
                      match t with
                      | .var v => acc || !bvars.contains v
                      | _ => acc)
                    false)
              false
          if unsafeFound then
            none
          else
            some ⟨name, body, head, conf⟩
      | _, _ => none

/-- The accumulated TBox spec of an owl-mode fixture (named concepts
only — the fixture layer never emits existentials). -/
structure TBoxAcc where
  gcis : List (Rat × List String × String) := []
  subRoles : List (Rat × String × String × String) := []
  domains : List (String × String) := []
  ranges : List (String × String) := []
  symmetric : List String := []
  inverses : List (String × String) := []
  chains : List (Rat × String × String × String × String) := []

/-- The owl-mode rule specs in engine order (subclass, subprop,
domain+range, symmetric, inverse, 2-chains): `(prefix, body, head,
conf)`. Mirror of `owl_rules.rs` `builtin_rules` over the fixture
subset — functional / inverse-functional produce `owl:sameAs` heads
and are outside the modelled language, so the spec never carries
them. -/
def owlRuleSpecs (tb : TBoxAcc) : List (String × List Atom × List Atom × Rat) :=
  let xy := [Term.var "x", Term.var "y"]
  let yx := [Term.var "y", Term.var "x"]
  let subclassRules :=
    tb.gcis.flatMap fun (conf, lhs, rhs) =>
      let body := lhs.map fun c => ⟨c, [Term.var "x"]⟩
      if body.isEmpty then
        []
      else
        [("subclass", body, [⟨rhs, [Term.var "x"]⟩], conf)]
  let subpropRules :=
    tb.subRoles.map fun (conf, sub, sup, _label) =>
      ("subprop", [⟨sub, xy⟩], [⟨sup, xy⟩], conf)
  let domainRules :=
    tb.domains.map fun (role, cls) =>
      ("domain", [⟨role, xy⟩], [⟨cls, [Term.var "x"]⟩], (1 : Rat))
  let rangeRules :=
    tb.ranges.map fun (role, cls) =>
      ("range", [⟨role, xy⟩], [⟨cls, [Term.var "y"]⟩], (1 : Rat))
  let symmetricRules :=
    tb.symmetric.map fun role =>
      ("symmetric", [⟨role, xy⟩], [⟨role, yx⟩], (1 : Rat))
  let inverseRules :=
    tb.inverses.flatMap fun (p1, p2) =>
      [ ("inverse", [⟨p1, xy⟩], [⟨p2, yx⟩], (1 : Rat)),
        ("inverse", [⟨p2, xy⟩], [⟨p1, yx⟩], (1 : Rat)) ]
  let chainRules :=
    tb.chains.filterMap fun (conf, r1, r2, sup, _label) =>
      some
        ( "chain",
          [⟨r1, [Term.var "x", Term.var "y"]⟩,
           ⟨r2, [Term.var "y", Term.var "z"]⟩],
          [⟨sup, [Term.var "x", Term.var "z"]⟩],
          conf )
  subclassRules ++ subpropRules ++ domainRules ++ rangeRules ++
    symmetricRules ++ inverseRules ++ chainRules

/-- The owl-mode rule set: the engine's own `builtin:<prefix>:<n>`
numbering (contiguous across all the helpers, exactly as `owl_rules.rs`
allocates it). -/
def materializeOwlRules (tb : TBoxAcc) : Program :=
  go (owlRuleSpecs tb) 1
where
  go (specs : List (String × List Atom × List Atom × Rat)) (n : Nat) :
      Program :=
    match specs with
    | [] => []
    | spec :: rest =>
      ⟨"builtin:" ++ spec.1 ++ ":" ++ toString n, spec.2.1, spec.2.2.1,
        clampConf spec.2.2.2⟩ :: go rest (n + 1)

/-- One fixture's accumulated lines. -/
structure FixtureAcc where
  name : String
  maxSteps : Nat
  facts : List GFact := []
  rules : List String := []
  tbox : TBoxAcc := {}
  owl : Bool := false

end Oracle

open Oracle

/-- Parse one pipe-separated line group. -/
def splitFields (line : String) (kind : String) (n : Nat) :
    IO (List String) := do
  let fields := line.splitOn "|"
  if fields.length != n then
    throw
      (IO.userError
        s!"{kind} line has {fields.length} pipe-fields, expected {n}: {line}")
  for f in fields do
    if f.isEmpty then
      throw (IO.userError s!"empty field in {kind} line: {line}")
  return fields

/-- Parse a fixture argument list (comma-separated ground strings). -/
def parseArgs (text : String) : IO (List String) := do
  if text.isEmpty then
    return []
  let args := text.splitOn ","
  for a in args do
    if a.isEmpty then
      throw (IO.userError s!"bad fact argument in {text}")
  return args

/-- The fixture file: the committed generated programs, parsed into the
model's own AST. -/
def parseFixtures (text : String) : IO (List FixtureAcc) := do
  let lines :=
    ((text.splitOn "\n").map trimStr).filter
      (fun l => !l.isEmpty && !l.startsWith "#")
  let mut fixtures : List FixtureAcc := []
  let mut current : Option FixtureAcc := none
  for line in lines do
    let keyword := (line.splitOn " ").head!
    let rest :=
      if line.length > keyword.length then
        dropStr line (keyword.length + 1)
      else
        ""
    match keyword with
    | "FIXTURE" =>
      if let some fx := current then
        fixtures := fixtures ++ [fx]
      let parts := rest.splitOn " "
      if parts.length != 2 then
        throw (IO.userError s!"FIXTURE line needs name and max_steps: {line}")
      match parts[1]!.toNat? with
      | none => throw (IO.userError s!"bad max_steps {parts[1]!}: {line}")
      | some ms =>
        if ms == 0 then
          throw (IO.userError s!"max_steps must be positive: {line}")
        current := some { name := parts[0]!, maxSteps := ms }
    | "FACT" =>
      let fields ← splitFields rest "FACT" 3
      match parseNum fields[1]! with
      | none =>
        throw (IO.userError s!"bad confidence {fields[1]!}: {line}")
      | some conf =>
        let args ← parseArgs fields[2]!
        match current with
        | none => throw (IO.userError s!"FACT before FIXTURE: {line}")
        | some fx =>
          current := some
            { fx with
              facts := fx.facts ++ [⟨fields[0]!, args, clampConf conf⟩] }
    | "RULE" =>
      if rest.isEmpty then
        throw (IO.userError s!"empty RULE line: {line}")
      match current with
      | none => throw (IO.userError s!"RULE before FIXTURE: {line}")
      | some fx => current := some { fx with rules := fx.rules ++ [rest] }
    | "SUBCLASS" =>
      let fields ← splitFields rest "SUBCLASS" 3
      match parseNum fields[0]! with
      | none => throw (IO.userError s!"bad SUBCLASS confidence: {line}")
      | some conf =>
        let lhs := fields[1]!.splitOn ","
        match current with
        | none => throw (IO.userError s!"SUBCLASS before FIXTURE: {line}")
        | some fx =>
          current := some
            { fx with
              owl := true
              tbox :=
                { fx.tbox with
                  gcis := fx.tbox.gcis ++ [(clampConf conf, lhs, fields[2]!)] } }
    | "SUBPROP" =>
      let fields ← splitFields rest "SUBPROP" 4
      match parseNum fields[0]! with
      | none => throw (IO.userError s!"bad SUBPROP confidence: {line}")
      | some conf =>
        match current with
        | none => throw (IO.userError s!"SUBPROP before FIXTURE: {line}")
        | some fx =>
          current := some
            { fx with
              owl := true
              tbox :=
                { fx.tbox with
                  subRoles :=
                    fx.tbox.subRoles ++
                      [(clampConf conf, fields[1]!, fields[2]!, fields[3]!)] } }
    | "DOMAIN" =>
      let fields ← splitFields rest "DOMAIN" 2
      match current with
      | none => throw (IO.userError s!"DOMAIN before FIXTURE: {line}")
      | some fx =>
        current := some
          { fx with
            owl := true
            tbox :=
              { fx.tbox with
                domains := fx.tbox.domains ++ [(fields[0]!, fields[1]!)] } }
    | "RANGE" =>
      let fields ← splitFields rest "RANGE" 2
      match current with
      | none => throw (IO.userError s!"RANGE before FIXTURE: {line}")
      | some fx =>
        current := some
          { fx with
            owl := true
            tbox :=
              { fx.tbox with
                ranges := fx.tbox.ranges ++ [(fields[0]!, fields[1]!)] } }
    | "SYMMETRIC" =>
      if rest.isEmpty || rest.toList.contains '|' then
        throw (IO.userError s!"bad SYMMETRIC line: {rest}")
      match current with
      | none => throw (IO.userError s!"SYMMETRIC before FIXTURE: {line}")
      | some fx =>
        current := some
          { fx with
            owl := true
            tbox :=
              { fx.tbox with symmetric := fx.tbox.symmetric ++ [rest] } }
    | "INVERSE" =>
      let fields ← splitFields rest "INVERSE" 2
      match current with
      | none => throw (IO.userError s!"INVERSE before FIXTURE: {line}")
      | some fx =>
        current := some
          { fx with
            owl := true
            tbox :=
              { fx.tbox with
                inverses := fx.tbox.inverses ++ [(fields[0]!, fields[1]!)] } }
    | "CHAIN" =>
      let fields ← splitFields rest "CHAIN" 5
      match parseNum fields[0]! with
      | none => throw (IO.userError s!"bad CHAIN confidence: {line}")
      | some conf =>
        match current with
        | none => throw (IO.userError s!"CHAIN before FIXTURE: {line}")
        | some fx =>
          current := some
            { fx with
              owl := true
              tbox :=
                { fx.tbox with
                  chains :=
                    fx.tbox.chains ++
                      [(clampConf conf, fields[1]!, fields[2]!, fields[3]!,
                        fields[4]!)] } }
    | other =>
      throw (IO.userError s!"unknown keyword {other}: {line}")
  if let some fx := current then
    fixtures := fixtures ++ [fx]
  if fixtures.isEmpty then
    throw (IO.userError "fixture file holds no fixtures")
  return fixtures

/-- A fixture's program: parsed RULE lines (rules-mode) or the
materialised owl built-ins (owl-mode), with the engine's
`RuleSet::register` replace-on-same-name semantics. -/
def fixtureProgram (fx : FixtureAcc) : IO Program := do
  if fx.owl then
    return materializeOwlRules fx.tbox
  let mut program : Program := []
  for text in fx.rules do
    match parseRuleText text with
    | none =>
      throw (IO.userError s!"fixture {fx.name}: model refused rule {text}")
    | some rule =>
      program := program.filter (fun r => r.name != rule.name) ++ [rule]
  return program

/-- Exact rendering of a model confidence: integral values as plain
integers, dyadic values as `num/den` (the comparison parses both with
`Fraction`). -/
def renderConf (q : Rat) : String :=
  if q.den == 1 then
    toString q.num
  else
    toString q.num ++ "/" ++ toString q.den

def renderArgTuple (args : List String) : String :=
  "[" ++ String.intercalate "," (args.map fun a => "\"" ++ a ++ "\"") ++ "]"

/-- Run one fixture through the model evaluator and render its answer. -/
def runFixture (fx : FixtureAcc) : IO String := do
  let program ← fixtureProgram fx
  if !programInLanguage program then
    throw
      (IO.userError
        s!"fixture {fx.name}: program outside the modelled language")
  let res := reasonFacts fx.facts program fx.maxSteps
  let factsJson :=
    String.intercalate ","
      (res.facts.map fun f =>
        "[\"" ++ f.pred ++ "\"," ++ renderArgTuple f.args ++ ",\"" ++
          renderConf f.conf ++ "\"]")
  let derivedJson :=
    String.intercalate ","
      (res.derived.map fun a =>
        "[\"" ++ a.pred ++ "\"," ++ renderArgTuple a.args ++ "]")
  return
    "{\"name\":\"" ++ fx.name ++ "\"" ++
      ",\"facts\":[" ++ factsJson ++ "]" ++
      ",\"derived\":[" ++ derivedJson ++ "]" ++
      ",\"steps\":" ++ toString res.steps ++
      ",\"rules_fired\":" ++ toString res.rulesFired ++
      ",\"complete\":" ++ (if res.complete then "true" else "false") ++
      "}"

def main : IO Unit := do
  let text ←
    IO.FS.readFile ("oracle/fixtures/oracle_fixtures.txt" : System.FilePath)
  let fixtures ← parseFixtures text
  let mut entries : List String := []
  for fx in fixtures do
    entries := entries ++ [← runFixture fx]
  IO.println ("{\"fixtures\":[" ++ String.intercalate "," entries ++ "]}")

-- The driver is a script (outside both lean libs): `#eval` runs it under
-- `lake env lean oracle/run_oracle.lean` — the model answers go to stdout
-- as JSON, refusals fail the run.
#eval main
