/-
Rule-language model for the medulla forward-chaining rule engine.

MEDULLA-FEDERATED-QUERY-R757.3 (rule soundness), R757.4 (unique well-founded
model), R757.5 (fixpoint termination), R757.7 (reasoning equivalence).

This file is the ONE hand-written mirror of the rule engine sources; the
other four reasoning modules import it and nothing else from this lane:

* `crates/medulla-reasoner-datalog/src/rules/syntax.rs` — the rule AST
  (`RTerm`, `Atom`, `Rule`), the pragmatic SWRL-ish / Datalog surface, the
  range-restriction safety check (`check_range_restricted`), and the
  predicate matching rule (`pred_matches`: exact match, plus a BARE rule
  predicate matching any IRI fact predicate with the same local name).
* `crates/medulla-reasoner-datalog/src/rules/engine.rs` — the fact base
  (`add_fact` with MAX confidence merging and the `1e-9` raise gate), the
  body join (`eval_body`/`eval_at`), head application (`apply_head_atom`),
  and the bounded round-based fixpoint (`run` with `max_steps`,
  `complete = false` on the bound).
* `crates/medulla-reasoner-datalog/src/rules/builtins.rs` — the SWRL
  built-in library, evaluated at fire time as pure functions of the
  current binding.

The language modelled here is EXACTLY the one the engine accepts: positive
Horn rules with conjunction bodies, `->`/`=>`/`⇒`/`:-` implication,
optional `name:` prefix, trailing `@conf` (clamped to [0,1], default 1.0),
range-restricted heads, ground constant terms (`<iri>`, `"literal"`, bare
numerics) and variable terms (`?x` or bare identifiers), plus SWRL
built-in body atoms.

Refused BY NAME (outside the engine's accepted language; never modelled,
and the bound tests plant them to confirm the refusal):

* body negation and negation-as-failure — the grammar has no negation
  constructor at all, so stratification is level-0 for every accepted
  program (see `reasoning_stratification.lean`);
* disjunctive heads, and atoms other than conjunction members /
  implication / built-in filters and producers;
* `owl:sameAs` / `owl:differentFrom` heads and ontology-supplied equality
  (the engine's union-find overlay). The differential fixtures run over
  the empty ontology, where that overlay is inert; a rule whose head is a
  `sameAs` atom is refused here rather than modelled;
* datatype / value comparisons outside the built-in library below;
* recursive value generation over an infinite term universe (e.g.
  `inc(p,a,b) ^ swrlb:add(c,b,1) -> inc(p,a,c)`): the engine stops at its
  step bound with `complete = false`, and the termination theorem is
  scoped to programs with a finite Herbrand base (see
  `reasoning_fixpoint.lean`).

Confidence arithmetic: the engine uses `f64`. This model uses exact `Rat`
confidences and mirrors the engine's structure exactly (clamp, MAX merge,
the `1e-9` raise gate, the product over body confidences). The differential
fixtures use dyadic / integral confidences, where `f64` arithmetic is
exact, so engine and model agree without a tolerance claim
(MEDULLA-FORMAL-VERIFICATION-R001.6: no exactness claims are made for
float kernels in general).

Declared numeric boundaries (outside the fixture domain, where engine and
model are NOT claimed to agree):

* the engine parses built-in arguments as `f64` (accepting exponent forms
  and arbitrary decimals); the model parses signed integers and
  fixed-point decimals exactly as `Rat`;
* `swrlb:upperCase`/`lowerCase` are Unicode-aware in the engine, ASCII in
  the model;
* a producer result that is not integral is printed by the engine in Rust
  float form; the model prints terminating decimals exactly and refuses
  (the atom does not fire) non-terminating ones;
* the engine's output fact list is sorted by `(pred, args)`; the model
  keeps insertion order and the differential sorts both sides before
  comparing (the derived set, confidences, steps, rules-fired and
  completeness flag are order-independent).

Everything is Lean core only (no mathlib): finite data, `decide`, `rfl`
and the inductive definitions themselves.
-/

namespace ReasonerModel

/-! ## The rule AST (mirror of `syntax.rs`) -/

/-- A term in a rule atom: mirror of `RTerm`. `var` is `RTerm::Var`,
`konst` is `RTerm::Const` (an `<iri>`, a `"literal"` stripped of its
quotes, or a bare numeric token). -/
inductive Term where
  | var : String → Term
  | konst : String → Term
  deriving DecidableEq, Repr

/-- An atom `pred(t1, t2, …)`; mirror of `Atom`. Unary ⇒ class
membership, binary ⇒ a property edge (the engine's own convention). -/
structure Atom where
  pred : String
  args : List Term
  deriving DecidableEq, Repr

/-- A Horn rule `IF body THEN head`; mirror of `Rule`. `conf` is the
engine's `f64` rule confidence, modelled exactly as a rational. -/
structure Rule where
  name : String
  body : List Atom
  head : List Atom
  conf : Rat
  deriving DecidableEq, Repr

/-- A rule program: registration order matters (the engine applies rules
in registration order and counts one step per application). -/
abbrev Program := List Rule

/-- A ground fact: mirror of an `Engine.by_pred` entry `(pred, tuple)`
plus its `Engine.conf` entry. Args are ground strings (the engine binds
every variable before a head is instantiated). -/
structure GFact where
  pred : String
  args : List String
  conf : Rat
  deriving DecidableEq, Repr

/-- A ground atom: a fact without its confidence. -/
structure GAtom where
  pred : String
  args : List String
  deriving DecidableEq, Repr

/-- The fact's atom projection. -/
def factKey (f : GFact) : GAtom := ⟨f.pred, f.args⟩

/-! ## Out-of-language refusals (named, structural) -/

/-- The engine's `owl:sameAs` predicate ids (mirror of `is_same_as`). A
head atom with one of these predicates is a union-find operation, not a
fact; this model refuses it by name (module docs). -/
def sameAsPreds : List String :=
  ["http://www.w3.org/2002/07/owl#sameAs", "sameAs", "owl:sameAs"]

/-- Refusal check: `false` when a program steps outside the modelled
language — the only structural refusal is a `sameAs` head (the engine
would union its two arguments instead of asserting a fact). -/
def programInLanguage (p : Program) : Bool :=
  p.all fun r => r.head.all fun h => !(sameAsPreds.contains h.pred)

/-! ## Predicate matching (mirror of `pred_matches` / `local_name`) -/

/-- Strip every leading `<` and every trailing `>` (mirror of the
`trim_start_matches('<')` / `trim_end_matches('>')` pair). -/
def stripAngles (p : String) : String :=
  let cs := p.toList
  let cs1 := cs.dropWhile (fun c => c == '<')
  let cs2 := cs1.reverse.dropWhile (fun c => c == '>')
  String.ofList cs2.reverse

/-- The local name of a predicate id (mirror of `local_name`): strip the
angle brackets, then take the part after the last `#` or `/`; when that
part is empty (or there is no separator), the bare id itself. -/
def localName (p : String) : String :=
  let bare := stripAngles p
  match lastSep bare.toList 0 none with
  | none => bare
  | some idx =>
    let rest := String.ofList (bare.toList.drop (idx + 1))
    if rest.isEmpty then bare else rest
where
  lastSep (cs : List Char) (i : Nat) (acc : Option Nat) : Option Nat :=
    match cs with
    | [] => acc
    | c :: rest => lastSep rest (i + 1) (if c == '#' || c == '/' then some i else acc)

/-- Predicate matching (mirror of `pred_matches`): an exact match always
works; an explicit IRI rule predicate (`<...>`) must match exactly; a
BARE rule predicate matches any fact predicate whose local name equals
it (MEDULLA-021: short-form rules over graph-loaded IRI facts). -/
def predMatches (rulePred factPred : String) : Bool :=
  rulePred == factPred ||
    (!rulePred.startsWith "<" && localName factPred == rulePred)

/-! ## Bindings (mirror of the engine's `HashMap<String, String>`) -/

/-- A variable binding: association list, most-recent first (the engine's
`HashMap::insert` overwrites; `bindOne` prepends after dropping older
entries, so `lookupB` sees the value the engine would). -/
abbrev Binding := List (String × String)

def bindOne (bs : Binding) (v : String) (val : String) : Binding :=
  (v, val) :: bs.filter (fun p => p.1 != v)

def lookupB (bs : Binding) (v : String) : Option String :=
  (bs.find? (fun p => p.1 == v)).map Prod.snd

/-! ## Confidence arithmetic (mirror of `add_fact`'s merge) -/

/-- The engine's raise gate: `combined > prev + 1e-9`. Modelled exactly as
the rational `1/10^9`; the differential fixtures keep every confidence a
dyadic rational far from the gate's boundary. -/
def raiseEps : Rat := 1 / Rat.ofInt (Int.ofNat (10 ^ 9))

def clampConf (c : Rat) : Rat :=
  if c < 0 then 0 else if c > 1 then 1 else c

/-- Rational absolute value (the engine's `(x - y).abs`). -/
def rabs (v : Rat) : Rat := if v < 0 then -v else v

/-- Rational maximum (the engine's `prev.max(conf)`). -/
def rmax (a b : Rat) : Rat := if a < b then b else a

/-! ## The fact base state (mirror of `Engine`'s fact-bearing fields) -/

/-- The modelled engine state: the fact list plus the set of facts that
were DERIVED (not asserted) — mirror of `Engine.by_pred` + `Engine.conf` +
`Engine.derived`. The union-find / justification / conflict fields have no
counterpart here because their inputs (`owl:sameAs` heads, ontology
supplied equality, `owl:differentFrom`) are refused by name above.
Invariant: `facts` has no duplicate `(pred, args)` keys. -/
structure FactState where
  facts : List GFact
  derived : List GAtom
  deriving DecidableEq, Repr

def emptyState : FactState := ⟨[], []⟩

def findFact (st : FactState) (pred : String) (args : List String) : Option GFact :=
  st.facts.find? (fun f => f.pred == pred && f.args == args)

/-- The new-membership branch of `add_fact` (engine.rs): append the fact
with its clamped confidence, marking it derived when the origin is a
derivation. -/
def addFactNew (st : FactState) (pred : String) (args : List String) (conf : Rat)
    (derivedOrigin : Bool) : FactState :=
  { st with
    facts := st.facts ++ [⟨pred, args, clampConf conf⟩],
    derived := if derivedOrigin then st.derived ++ [⟨pred, args⟩] else st.derived }

/-- The existing-membership branch of `add_fact`: MAX-merge the confidence
and apply the raise gate (`combined > prev + 1e-9`); a merge that does
not rise changes nothing. -/
def addFactRaised (st : FactState) (old : GFact) (pred : String) (args : List String)
    (conf : Rat) : FactState × Bool :=
  let prev := old.conf
  let combined := rmax prev (clampConf conf)
  let raised := combined > prev + raiseEps
  if raised then
    (⟨st.facts.map (fun f =>
        if f.pred == pred && f.args == args then { f with conf := combined } else f),
      st.derived⟩,
      true)
  else
    (st, false)

/-- `add_fact` mirror (engine.rs): insert, or raise the confidence by MAX
merge. Returns the new state and whether membership was added OR the
confidence rose by more than the raise gate. Without the union-find
overlay, `rep` is the identity, so arguments are stored verbatim. -/
def addFact (st : FactState) (pred : String) (args : List String) (conf : Rat)
    (derivedOrigin : Bool) : FactState × Bool :=
  match findFact st pred args with
  | none => (addFactNew st pred args conf derivedOrigin, true)
  | some old => addFactRaised st old pred args conf

/-- Seed the state from the input fact list exactly as `reason_facts`
does: every input fact goes through `add_fact` with the asserted origin
(MAX merge on duplicates, clamp, no derived marking). -/
def seedState (base : List GFact) : FactState :=
  base.foldl
    (fun (st : FactState) f => (addFact st f.pred f.args f.conf false).1)
    emptyState

/-! ## Body evaluation (mirror of `eval_body` / `eval_at`) -/

/-- One satisfying assignment of a rule body: the variable binding and the
product of the matched facts' confidences (mirror of `BodySolution`; the
engine's `premises` list only feeds the justification map, which the
differential does not compare, so the model omits it). -/
structure Solution where
  binding : Binding
  conf : Rat
  deriving DecidableEq, Repr

/-- `try_bind_one_arg` mirror: a const argument matches a stored value
only when equal (no union-find overlay ⇒ `rep` is the identity); a var
argument binds (when unbound) or must equal the bound value. -/
def bindArg (arg : Term) (val : String) (bs : Binding) : Option Binding :=
  match arg with
  | Term.konst c => if c == val then some bs else none
  | Term.var v =>
    match lookupB bs v with
    | some b => if b == val then some bs else none
    | none => some (bindOne bs v val)

/-- `try_bind_tuple` mirror: bind a whole atom against one stored fact
tuple; `none` when the arity differs or any argument fails to bind. -/
def bindArgs (as : List Term) (ts : List String) (bs : Binding) : Option Binding :=
  match as, ts with
  | [], [] => some bs
  | a :: as', t :: ts' => bindArg a t bs >>= bindArgs as' ts'
  | _, _ => none

def bindTuple (atom : Atom) (f : GFact) (bs : Binding) : Option Binding :=
  if f.args.length != atom.args.length then
    none
  else
    bindArgs atom.args f.args bs

/-- The SWRL built-in namespace (mirror of `SWRLB_NS`). -/
def swrlbNs : String := "http://www.w3.org/2003/11/swrlb#"

/-- `swrl_builtin_name` mirror: the `swrlb:name` short form OR the full
`<http://www.w3.org/2003/11/swrlb#name>` IRI; else `none` (so recognition
stays disjoint from ordinary fact predicates). The engine tests the
`swrlb:` prefix first, then the `swrlb` IRI prefix on the bare id. -/
def swrlBuiltinName (pred : String) : Option String :=
  match (if pred.startsWith "swrlb:" then some (String.ofList (pred.toList.drop 6)) else none) with
  | some n => some n
  | none =>
    let bare := stripAngles pred
    match bare.splitOn swrlbNs with
    | [pre, n] => if pre.isEmpty then some n else none
    | _ => none

/-! ### Built-in evaluation (mirror of `builtins.rs`) -/

/-- Parse a string as the engine's `f64` parse would on the fixture
domain: optional sign, digits, optional fractional part. Exponent forms
are a declared boundary outside the fixtures (module docs). -/
def parseNum (s : String) : Option Rat :=
  let (neg, cs1) :=
    match s.toList with
    | '-' :: rest => (true, String.ofList rest)
    | '+' :: rest => (false, String.ofList rest)
    | _ => (false, s)
  match cs1.splitOn "." with
  | [i] => digitsOnly i >>= fun _ => mkRat neg i ""
  | [i, f] => (digitsOnly i >>= fun _ => digitsOnly f) >>= fun _ => mkRat neg i f
  | _ => none
where
  digitsOnly (s : String) : Option Unit :=
    if s.toList.all fun c => c.isDigit then some () else none
  mkRat (neg : Bool) (i f : String) : Option Rat :=
    let intVal := i.toList.foldl (init := (0 : Int)) fun acc c =>
      acc * 10 + Int.ofNat (c.toNat - '0'.toNat)
    let fracVal := f.toList.foldl (init := (0 : Int)) fun acc c =>
      acc * 10 + Int.ofNat (c.toNat - '0'.toNat)
    let scale := Rat.ofInt (Int.ofNat (10 ^ f.length))
    let num :=
      if neg then -(Rat.ofInt intVal) * scale - Rat.ofInt fracVal
      else Rat.ofInt intVal * scale + Rat.ofInt fracVal
    some (num / scale)

/-- Count the multiplicity of the prime factor `2` in `d` (the divisor is
a literal, so the recursion is trivially decreasing). -/
def countTwos (d : Nat) : Nat :=
  go d 0
where
  go (x acc : Nat) : Nat :=
    if h : x % 2 = 0 ∧ x ≠ 0 then go (x / 2) (acc + 1) else acc
termination_by x
decreasing_by exact Nat.div_lt_self (Nat.pos_of_ne_zero h.right) (by decide)

/-- Count the multiplicity of the prime factor `5` in `d`. -/
def countFives (d : Nat) : Nat :=
  go d 0
where
  go (x acc : Nat) : Nat :=
    if h : x % 5 = 0 ∧ x ≠ 0 then go (x / 5) (acc + 1) else acc
termination_by x
decreasing_by exact Nat.div_lt_self (Nat.pos_of_ne_zero h.right) (by decide)

/-- Integral values print as plain integers (mirror of `fmt_num`'s
integral branch: `19`, not `19.0`); terminating decimals print in
fixed-point form; a non-terminating decimal is refused (the bound
declares non-integral producer results outside the fixture domain).

The rendering is exact: with `v = n / d` in reduced form, strip every
factor 2 and 5 out of `d`; when a cofactor remains the decimal does not
terminate and the value is refused. Otherwise `d ∣ 10^k` for
`k = max (countTwos d, countFives d)`, and `n * 10^k / d` is the exact
digit string with the point `k` places from the right. -/
def fmtNum (v : Rat) : Option String :=
  if v.den = 1 then
    some (toString v.num)
  else
    let d := v.den
    let e2 := countTwos d
    let e5 := countFives d
    let cofactor := d / (2 ^ e2 * 5 ^ e5)
    if cofactor ≠ 1 then
      none
    else
      let k := max e2 e5
      let n := v.num.natAbs * 10 ^ k / d
      let body := renderDigits n k
      some (if v.num < 0 then "-" ++ body else body)
where
  renderDigits (n k : Nat) : String :=
    let dcs := (toString n).toList
    if k = 0 then
      toString n
    else if dcs.length ≥ k + 1 then
      String.ofList (dcs.take (dcs.length - k) ++ ('.' :: dcs.drop (dcs.length - k)))
    else
      String.ofList (List.replicate (k + 1 - dcs.length) '0' ++ ('.' :: dcs))

/-- `bind_or_check_num` mirror: bind a producer's numeric result to an
unbound output variable, or verify numeric equality (tolerance `1e-9`)
when the output is already bound or a constant. A non-renderable result
refuses the atom (declared boundary). -/
def bindOrCheckNum (out : Term) (value : Rat) (bs : Binding) : Option (List (String × String)) :=
  match out with
  | Term.var v =>
    match lookupB bs v with
    | none => fmtNum value |>.map (fun s => [(v, s)])
    | some bound =>
      match parseNum bound with
      | some b => if rabs (b - value) < raiseEps then some [] else none
      | none => none
  | Term.konst c =>
    match parseNum c with
    | some b => if rabs (b - value) < raiseEps then some [] else none
    | none => none

/-- `bind_or_check_str` mirror: bind a producer's string result, or verify
string equality. -/
def bindOrCheckStr (out : Term) (value : String) (bs : Binding) : Option (List (String × String)) :=
  match out with
  | Term.var v =>
    match lookupB bs v with
    | none => some [(v, value)]
    | some bound => if bound == value then some [] else none
  | Term.konst c => if c == value then some [] else none

/-- `contains` on strings (char lists); an empty needle matches. -/
def stringContains (a b : String) : Bool :=
  go a.toList b.toList
where
  go (as bs : List Char) : Bool :=
    match as, bs with
    | _, [] => true
    | [], _ => false
    | a :: as', b :: bs' => (a == b && go as' bs') || go as' bs

def startsWithCharList (a b : String) : Bool :=
  let bl := b.toList
  a.toList.length ≥ bl.length && (a.toList.take bl.length) == bl

def endsWithCharList (a b : String) : Bool :=
  let bl := b.toList
  let al := a.toList
  al.length ≥ bl.length && (al.drop (al.length - bl.length)) == bl

/-- ASCII upper-casing (mirror boundary: the engine is Unicode-aware). -/
def asciiUpper (s : String) : String :=
  String.ofList (s.toList.map fun c => if 'a' ≤ c && c ≤ 'z' then Char.ofNat (c.toNat - 32) else c)

/-- ASCII lower-casing (mirror boundary: the engine is Unicode-aware). -/
def asciiLower (s : String) : String :=
  String.ofList (s.toList.map fun c => if 'A' ≤ c && c ≤ 'Z' then Char.ofNat (c.toNat + 32) else c)

/-- Total list index (core Lean has no `List.get?`). -/
def listGet {α : Type} (l : List α) (i : Nat) : Option α :=
  go l i
where
  go (xs : List α) (j : Nat) : Option α :=
    match xs, j with
    | [], _ => none
    | x :: _, 0 => some x
    | _ :: xs', j + 1 => go xs' j

/-- Resolve the i-th built-in argument to its current string value (the
engine's `val` closure): a const is its own value; a var is its bound
value; `none` when missing or unbound. -/
def valOf (args : List Term) (bs : Binding) (i : Nat) : Option String :=
  match listGet args i with
  | none => none
  | some t =>
    match t with
    | Term.konst c => some c
    | Term.var v => lookupB bs v

/-- Resolve the i-th built-in argument to its numeric value (the engine's
`num` closure). -/
def numOf (args : List Term) (bs : Binding) (i : Nat) : Option Rat :=
  valOf args bs i >>= parseNum

/-- Collect the numeric values of every index, all-or-nothing (the
engine's `numeric_arg(...)?` chain). -/
def collectNums (args : List Term) (bs : Binding) (idxs : List Nat) : Option (List Rat) :=
  go idxs []
where
  go (is : List Nat) (acc : List Rat) : Option (List Rat) :=
    match is with
    | [] => some acc.reverse
    | i :: rest =>
      match numOf args bs i with
      | some v => go rest (v :: acc)
      | none => none

/-- Collect the string values of every index, all-or-nothing (the
engine's `val` chain for `stringConcat`). -/
def collectVals (args : List Term) (bs : Binding) (idxs : List Nat) : Option (List String) :=
  go idxs []
where
  go (is : List Nat) (acc : List String) : Option (List String) :=
    match is with
    | [] => some acc.reverse
    | i :: rest =>
      match valOf args bs i with
      | some v => go rest (v :: acc)
      | none => none

/-- The built-in argument indices from 1 on (the engine's `1..args.len()`
iterator). -/
def inputIndices (args : List Term) : List Nat :=
  if args.isEmpty then [] else (List.range (args.length - 1)).map (fun i => i + 1)

/-- `eval_builtin_math` mirror: `add`/`subtract`/`multiply`/`divide` with
the first argument as the result variable; every argument from index 1 on
must be bound and numeric (any failure kills the atom), `subtract` and
`divide` need exactly two inputs, `divide` refuses a zero divisor. -/
def mathResult (name : String) (args : List Term) (bs : Binding) : Option Rat :=
  if args.isEmpty then
    none
  else
    match collectNums args bs (inputIndices args) with
    | none => none
    | some inputs =>
      match name with
      | "add" => some (inputs.foldl (init := 0) fun acc v => acc + v)
      | "multiply" => some (inputs.foldl (init := 1) fun acc v => acc * v)
      | "subtract" =>
        match listGet inputs 0, listGet inputs 1 with
        | some a, some b => if inputs.length = 2 then some (a - b) else none
        | _, _ => none
      | _ =>
        match listGet inputs 0, listGet inputs 1 with
        | some a, some b => if inputs.length = 2 && b ≠ 0 then some (a / b) else none
        | _, _ => none

/-- `eval_builtin` mirror over the fixture domain: comparisons
(`equal`/`notEqual` — numeric when BOTH arguments parse as numbers, else
string equality — the four orderings, the three string tests) and
producers (`add`/`subtract`/`multiply`/`divide`, `stringConcat`,
`stringLength`, `upperCase`, `lowerCase`). An unknown name or a missing /
unbound / non-numeric required argument yields `none` (the join path
dies — sound: it simply never fires). -/
def evalBuiltin (name : String) (args : List Term) (bs : Binding) :
    Option (List (String × String)) :=
  match name with
  | "equal" | "notEqual" =>
    match valOf args bs 0, valOf args bs 1 with
    | some a, some b =>
      let eq : Bool :=
        match parseNum a, parseNum b with
        | some x, some y => if rabs (x - y) < raiseEps then true else false
        | _, _ => a == b
      if (name == "equal") == eq then some [] else none
    | _, _ => none
  | "lessThan" | "lessThanOrEqual" | "greaterThan" | "greaterThanOrEqual" =>
    match numOf args bs 0, numOf args bs 1 with
    | some a, some b =>
      match name with
      | "lessThan" => if a < b then some [] else none
      | "lessThanOrEqual" => if a ≤ b then some [] else none
      | "greaterThan" => if a > b then some [] else none
      | _ => if a ≥ b then some [] else none
    | _, _ => none
  | "contains" | "startsWith" | "endsWith" =>
    match valOf args bs 0, valOf args bs 1 with
    | some a, some b =>
      let ok :=
        match name with
        | "contains" => stringContains a b
        | "startsWith" => startsWithCharList a b
        | _ => endsWithCharList a b
      if ok then some [] else none
    | _, _ => none
  | "add" | "subtract" | "multiply" | "divide" =>
    match listGet args 0 with
    | none => none
    | some out =>
      match mathResult name args bs with
      | some result => bindOrCheckNum out result bs
      | none => none
  | "stringConcat" =>
    match listGet args 0 with
    | none => none
    | some out =>
      match collectVals args bs (inputIndices args) with
      | none => none
      | some parts =>
        bindOrCheckStr out (String.ofList (parts.foldl (init := ([] : List Char)) fun acc s => acc ++ s.toList)) bs
  | "stringLength" =>
    match listGet args 0 with
    | none => none
    | some out =>
      match valOf args bs 1 with
      | some s => bindOrCheckNum out (Rat.ofInt (Int.ofNat s.toList.length)) bs
      | none => none
  | "upperCase" =>
    match listGet args 0 with
    | none => none
    | some out =>
      match valOf args bs 1 with
      | some s => bindOrCheckStr out (asciiUpper s) bs
      | none => none
  | "lowerCase" =>
    match listGet args 0 with
    | none => none
    | some out =>
      match valOf args bs 1 with
      | some s => bindOrCheckStr out (asciiLower s) bs
      | none => none
  | _ => none

mutual
  /-- The body join (mirror of `eval_body`/`eval_at`): every satisfying
  assignment of the body, with its binding and the product of the matched
  facts' confidences. Built-in atoms are evaluated at fire time against the
  current binding (their outputs bind freshly — the engine removes them
  after the descent; since a producer only ever binds UNBOUND variables,
  the prepend-and-keep binding here is the same mapping). The engine
  multiplies conf_acc by the matched fact's confidence (defaulting to 1.0
  when absent); matched facts always have a conf entry, so the product
  below is exact. -/
  def solveBody (body : List Atom) (base : List GFact) (bs : Binding) (confAcc : Rat) :
      List Solution :=
    match body with
    | [] => [{ binding := bs, conf := confAcc }]
    | a :: rest =>
      match swrlBuiltinName a.pred with
      | some bn =>
        match evalBuiltin bn a.args bs with
        | none => []
        | some extra =>
          let bs' := extra.foldl (fun b (v, val) => bindOne b v val) bs
          solveBody rest base bs' confAcc
      | none => solveBodyFacts a rest base bs confAcc

  /-- The fact-atom join of the body walk (mirror of `eval_fact_atom`'s
  loop over the stored tuples): for each candidate fact in the FULL fact
  base whose predicate matches, bind the atom against it and continue the
  walk with the matched fact's confidence multiplied in. The descent always
  runs against the full `base`: the engine's `eval_fact_atom` reads the whole
  `by_pred` state for every candidate and `descend`/`eval_at` re-reads it, so
  the join is the full cross-product of matching tuples (an earlier suffix
  recursion under-derived repeated-predicate bodies and was corrected). -/
  def solveBodyFacts (a : Atom) (rest : List Atom) (base : List GFact) (bs : Binding)
      (confAcc : Rat) : List Solution :=
    (base.filter fun f => predMatches a.pred f.pred).flatMap fun f =>
      match bindTuple a f bs with
      | none => []
      | some bs' => solveBody rest base bs' (confAcc * f.conf)
end

/-- Instantiate one head atom's arguments under a binding (mirror of
`instantiate_head_args`): a const to its own value (`rep` is the identity
without the union-find overlay), a var to its bound value; `none` when a
head var has no body binding (the safety net behind the range-restriction
parse check). -/
def instantiateArgs (ts : List Term) (bs : Binding) : Option (List String) :=
  match ts with
  | [] => some []
  | t :: rest =>
    match t with
    | Term.konst c => (instantiateArgs rest bs).map (c :: ·)
    | Term.var v =>
      match lookupB bs v with
      | some val => (instantiateArgs rest bs).map (val :: ·)
      | none => none

def instantiateHead (atom : Atom) (bs : Binding) : Option (List String) :=
  instantiateArgs atom.args bs

/-- Apply one head atom under a binding (mirror of `apply_head_atom`, less
the `sameAs` branch — `sameAs` heads are refused by name): instantiate and
`add_fact` with the derived origin; an uninstantiable head (the safety net
behind the range-restriction check) changes nothing. -/
def applyHead (st : FactState) (h : Atom) (σ : Binding) (conf : Rat) : FactState × Bool :=
  match instantiateHead h σ with
  | none => (st, false)
  | some args => addFact st h.pred args conf true

/-- Apply every head atom of a rule under one binding. -/
def applyHeads (st : FactState) (heads : List Atom) (σ : Binding) (conf : Rat) :
    FactState × Bool :=
  heads.foldl
    (fun (acc : FactState × Bool) h =>
      let (stAcc, chAcc) := acc
      let (st2, ch2) := applyHead stAcc h σ conf
      (st2, chAcc ∨ ch2))
    (st, false)

/-- One solution's contribution to a rule application (the engine's
`apply_rule` inner loop over `rule.head`). -/
def applySolutionStep (st : FactState) (sol : Solution) (rule : Rule) : FactState × Bool :=
  let conf := clampConf (rule.conf * sol.conf)
  applyHeads st rule.head sol.binding conf

/-- Apply one rule (mirror of `apply_rule`): every body solution fires
every head atom with confidence `(rule.conf × solution.conf)` clamped to
[0,1]; returns the new state and whether anything changed. A `sameAs`
head would be a union — programs outside the language are refused before
this point (`programInLanguage`). -/
def applySolutions (st : FactState) (sols : List Solution) (rule : Rule) : FactState × Bool :=
  sols.foldl
    (fun (acc : FactState × Bool) sol =>
      let (stAcc, chAcc) := acc
      let (st2, ch2) := applySolutionStep stAcc sol rule
      (st2, chAcc ∨ ch2))
    (st, false)

def applyRule (st : FactState) (rule : Rule) : FactState × Bool :=
  applySolutions st (solveBody rule.body st.facts [] 1) rule

/-! ## The bounded fixpoint (mirror of `run`) -/

/-- The bounded run result: mirror of `RuleReasonResult`'s fact-bearing
fields plus the engine's step accounting (`FixpointStats`). -/
structure RunResult where
  facts : List GFact
  derived : List GAtom
  steps : Nat
  rulesFired : Nat
  complete : Bool
  deriving DecidableEq, Repr

/-- One round of the engine's rule loop (mirror of `run`'s inner `for`):
apply every rule in registration order, one step per application — the
engine checks `stats.steps >= max_steps` BEFORE every touch and stops the
whole loop when it holds (the bound is global across rounds, so the check
is the engine's own). `hit` reports the bound stopping the round. -/
def applyRoundGo (maxSteps : Nat) (rs : Program) (st : FactState)
    (steps fired : Nat) (changed : Bool) :
    FactState × Nat × Nat × Bool × Bool :=
  match rs with
  | [] => (st, steps, fired, changed, false)
  | r :: rest =>
    if steps ≥ maxSteps then
      (st, steps, fired, changed, true)
    else
      let (st2, ch) := applyRule st r
      applyRoundGo maxSteps rest st2 (steps + 1)
        (if ch then fired + 1 else fired) (changed ∨ ch)

def applyRound (maxSteps : Nat) (st : FactState) (rules : Program)
    (steps fired : Nat) :
    FactState × Nat × Nat × Bool × Bool :=
  applyRoundGo maxSteps rules st steps fired false

/-- The bounded fixpoint (mirror of `run` + `reason_facts`' projection):
round after round until a round changes nothing (complete) or the global
step budget stops a round (the facts derived so far stay in place,
`complete = false`). `fuel` is the structural-recursion counter only —
one unit per round; the engine's budget lives in the `steps ≥ maxSteps`
check of `applyRoundGo`, exactly as in `run`. The engine also re-canonicalises
after a round that performed any union; with the union-find overlay
refused, that branch is inert. -/
def runGo (maxSteps : Nat) (fuel : Nat) (st : FactState) (steps fired : Nat)
    (rules : Program) : RunResult :=
  match fuel with
  | 0 =>
    if rules.isEmpty then
      ⟨st.facts, st.derived, steps, fired, true⟩
    else
      ⟨st.facts, st.derived, steps, fired, false⟩
  | fuel' + 1 =>
    let (st2, steps2, fired2, changed, hit) :=
      applyRound maxSteps st rules steps fired
    if hit then
      ⟨st2.facts, st2.derived, steps2, fired2, false⟩
    else if changed then
      runGo maxSteps fuel' st2 steps2 fired2 rules
    else
      ⟨st2.facts, st2.derived, steps2, fired2, true⟩

/-- The bounded run (mirror of `run` + `reason_facts`' projection). -/
def runBounded (base : List GFact) (rules : Program) (maxSteps : Nat) : RunResult :=
  runGo maxSteps maxSteps (seedState base) 0 0 rules

/-- Run a program over ground facts to its fixpoint under the engine's
accounting. `maxSteps` mirrors the `reasoning.rule_max_steps` knob (the
differential passes the same bound the engine run uses). -/
def reasonFacts (facts : List GFact) (rules : Program) (maxSteps : Nat) : RunResult :=
  runBounded facts rules maxSteps

end ReasonerModel
