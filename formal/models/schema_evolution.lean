/-
 MEDULLA-CONTRACT-R081.2 — schema evolution stays compatible within the
 declared window.

 The engine's schema-evolution surface, referenced as data:

 * the field table of `ChangeEnvelope`
   (`crates/medulla-protocol-types/src/change_envelope.rs`): the five
   fields the struct declares without `#[serde(default)]` —
   `schema_version`, `envelope_id`, `mutation`, `content_version`,
   `privacy` — are the CORE every generation carries and every reader
   must find; the nine fields added additively (`cursor`, `blobs`,
   `features`, `evidence`, `policies`, `lineage`, `material_class`,
   `commit_seq`, `commit_descriptor_ref`) are each `#[serde(default)]`
   — the skippable ones also `skip_serializing_if` — so a reader may be
   sent without them and an old payload never carries a field the new
   schema demands. The struct's own docs declare the discipline:
   `material_class` — "Absent on the wire means `Attested`, so every
   existing envelope keeps its exact serialized form"; `commit_seq` —
   "Additive and optional so an envelope predating that wiring …
   remains valid".
 * the declared window's version gate: `CHANGE_ENVELOPE_VERSION`
   (`u16 = 1`, change_envelope.rs) is checked by STRICT equality in
   `validate_schema_version`, and the nested `MutationBatch`'s
   `MUTATION_BATCH_VERSION` (`u16 = 1`,
   `crates/medulla-mutation-types/src/mutation_scope/outbox.rs`) the
   same way — admission refuses every other version, so the wire
   window is exactly the declared additive chain of envelope
   generations at that version.

 The law: an evolution step APPENDS optional fields only — no field
 removed, no kind changed, no optional promoted to required, no
 reordering. Over such a chain the required-field set is invariant, so
 every two generations of the chain read each other's payloads: the
 old client reads the new payload, the new client reads the old one.
 The planted evolutions (append a required field, remove a core field,
 promote an optional field) each break the law, and the model says so
 with a decide-level refutation and a witness pair.

 Deviations, recorded in the plan's dated Amendment (2026-12-15):

 * the file is `schema_evolution.lean` — hyphens are invalid in Lean
   module names (the row's Shape said `schema-evolution.lean`);
 * payload VALUES are opaque tokens (`v:<field>`): value fidelity is
   the R081.1 theorem (`wire_round_trip`); schema evolution is about
   which fields exist and who can read them;
 * a writer's optional fields are modelled as "present or omitted"
   (`skip_serializing_if` shape); the serde-default fields that are
   always WRITTEN (`blobs` etc. serialise as `[]`) are a subset of
   that — the model's payloads cover every shape the writer may emit,
   and the compatibility theorem quantifies over the whole cover, so
   it holds for the emitted subset too;
 * the reader is serde's `Deserialize` WITHOUT `deny_unknown_fields`
   (the `ChangeEnvelope` derive carries none): unknown extras are
   ignored. The served `Request` envelope DOES deny them (R081.1
   records that) — it is not a versioned payload and carries no
   evolution history;
 * out of scope, stated: the msgpack byte framing and the `eg2.`
   signing (`crates/medulla-method-codec`); the `MutationBatch`
   interior (its own `schema_version` gate is the same strict
   equality, referenced as data); migrations that RENAME a field (the
   engine has none in the served envelope — a rename would be a
   removal plus an addition, which the planted battery covers).

 The theorem `schema_evolution_compatibility` (the row's
 `Formal: pc/schema_evolution_compatibility`): over every declared
 additive chain, every pair of generations is compatible in both
 directions.
-/

namespace SchemaEvolution

-- ── Schemas, fields, kinds ─────────────────────────────────────────────────

/-- How the reader treats a field: EVERY generation's reader must find a
required field; an optional field (`#[serde(default)]` / `Option` /
`skip_serializing_if`) may be absent from a payload. -/
inductive FieldKind where
  | required
  | optional
  deriving DecidableEq, Repr

/-- One declared field of a schema generation: the name serde uses on the
wire and how the reader treats it. -/
structure Field where
  name : String
  kind : FieldKind
  deriving DecidableEq, Repr

/-- A schema generation: the fields serde declares for it, in declaration
order. -/
abbrev Schema := List Field

def requiredFields (s : Schema) : List Field :=
  s.filter (fun f => decide (f.kind = FieldKind.required))

def optionalFields (s : Schema) : List Field :=
  s.filter (fun f => decide (f.kind = FieldKind.optional))

def requiredNames (s : Schema) : List String :=
  (requiredFields s).map Field.name

def optionalNames (s : Schema) : List String :=
  (optionalFields s).map Field.name

-- ── Payloads and the reader ────────────────────────────────────────────────

/-- The payload on the wire: field name → value token. Values are opaque
here (R081.1 owns value fidelity). -/
abbrev Payload := List (String × String)

def payloadKeys (p : Payload) : List String := p.map Prod.fst

/-- The reader at schema `c` over payload `p` — serde's `Deserialize`
without `deny_unknown_fields`: it looks up every field `c` declares and
IGNORES unknown extras. It refuses exactly when a field `c` declares
required is absent. -/
def readerAccepts (c : Schema) (p : Payload) : Bool :=
  (requiredFields c).all fun f => (payloadKeys p).any fun k => k == f.name

/-- The projection the reader at schema `c` sees over payload `p`: the
fields `c` declares, in `c`'s order, with the value the payload carries —
the old client's view of the new payload. -/
def project (c : Schema) (p : Payload) : List (String × String) :=
  c.filterMap fun f =>
    match p.findSome? fun kv => if kv.1 == f.name then some kv.2 else none with
    | some v => some (f.name, v)
    | none => none

/-- What a writer at schema `s` may put on the wire: every required field
always, each optional field present only when not omitted (`skipped` names
the omitted optionals — the `skip_serializing_if` shape). -/
def payloadOf (s : Schema) (skipped : List String) : Payload :=
  List.map (fun f => (f.name, "v:" ++ f.name))
    (s.filter
      fun f => decide (f.kind = FieldKind.required) || !(skipped.any fun o => o == f.name))

/-- Pair compatibility — the row's claim in BOTH directions: the old
client `c` reads every payload the new writer `w` may emit, and the new
client `w` reads every payload the old writer `c` may emit. Acceptance
is monotone in the payload's keys (more keys only help a presence
check), so each direction is checked on the writer's WORST-CASE payload:
all of that writer's optional fields omitted — the fewest keys any
payload of that generation can carry. -/
def pairCompatible (c w : Schema) : Bool :=
  readerAccepts c (payloadOf w (optionalNames w)) &&
    readerAccepts w (payloadOf c (optionalNames c))

-- ── The engine's evolution discipline ───────────────────────────────────────

/-- `prev` is a prefix of `next`: the same fields, in the same order, with
the same kinds. -/
def fieldsPrefix : Schema → Schema → Bool
  | [], _ => true
  | _ :: _, [] => false
  | f :: fs, g :: gs => decide (f = g) && fieldsPrefix fs gs

/-- The engine's evolution discipline: a step APPENDS optional fields
only — no field removed, no kind changed, no optional promoted to
required, no reordering. This is the discipline the served envelope's
own serde annotations declare. -/
def additiveStep (prev next : Schema) : Bool :=
  fieldsPrefix prev next &&
    (next.drop prev.length).all fun f => decide (f.kind = FieldKind.optional)

/-- A declared evolution chain: the generations v₀…vₙ where every step is
additive. -/
def additiveChain : List Schema → Bool
  | [] => true
  | [_] => true
  | a :: b :: rest => additiveStep a b && additiveChain (b :: rest)

-- ── The engine surface as data ──────────────────────────────────────────────

/-- The `ChangeEnvelope` core: the five fields the struct declares without
`#[serde(default)]` — every generation carries them, every reader must
find them. -/
def envelopeCore : Schema :=
  [ { name := "schema_version", kind := FieldKind.required }
  , { name := "envelope_id", kind := FieldKind.required }
  , { name := "mutation", kind := FieldKind.required }
  , { name := "content_version", kind := FieldKind.required }
  , { name := "privacy", kind := FieldKind.required } ]

/-- The nine fields the struct adds additively — each `#[serde(default)]`,
the skippable ones (`cursor`, `material_class`, `commit_seq`,
`commit_descriptor_ref`) also `skip_serializing_if`, in the struct's
declaration order. -/
def envelopeAdditions : List Field :=
  [ { name := "cursor", kind := FieldKind.optional }
  , { name := "blobs", kind := FieldKind.optional }
  , { name := "features", kind := FieldKind.optional }
  , { name := "evidence", kind := FieldKind.optional }
  , { name := "policies", kind := FieldKind.optional }
  , { name := "lineage", kind := FieldKind.optional }
  , { name := "material_class", kind := FieldKind.optional }
  , { name := "commit_seq", kind := FieldKind.optional }
  , { name := "commit_descriptor_ref", kind := FieldKind.optional } ]

/-- The declared evolution window: the envelope's generations, one per
addition — generation i is `core ++ additions.take i`. Every step
appends optional fields only. -/
def envelopeHistory : List Schema :=
  (List.range (envelopeAdditions.length + 1)).map
    fun i => envelopeCore ++ envelopeAdditions.take i

/-- The window's version gate, as data: `CHANGE_ENVELOPE_VERSION`
(`u16 = 1`) — `validate_schema_version` admits by STRICT equality, and
the nested `MutationBatch`'s `MUTATION_BATCH_VERSION` (`u16 = 1`) the
same way. The wire window is the declared additive chain at exactly
these versions. -/
def changeEnvelopeVersion : Nat := 1

def mutationBatchVersion : Nat := 1

def versionInWindow (v : Nat) : Bool := v == changeEnvelopeVersion

/-- The last generation of a chain. -/
def lastGeneration (gens : List Schema) : Schema :=
  match gens.reverse with
  | g :: _ => g
  | [] => []

-- ── The planted incompatible evolutions ────────────────────────────────────

/-- Planted evolution 1 — the last generation APPENDS A REQUIRED field.
The additive discipline forbids it: the new client now demands a field
every earlier generation's payloads lack. -/
def plantedAddsRequired : List Schema :=
  envelopeHistory ++ [lastGeneration envelopeHistory ++
    [{ name := "envelope_digest", kind := FieldKind.required }]]

/-- Planted evolution 2 — the last generation REMOVES a core field. The
old client still demands it; the new payloads never carry it. -/
def plantedRemovesCore : List Schema :=
  envelopeHistory ++ [(lastGeneration envelopeHistory).filter
    fun f => f.name != "privacy"]

/-- Planted evolution 3 — the last generation PROMOTES an optional field
to required. The new client demands a field older writers may omit. -/
def plantedPromotesOptional : List Schema :=
  envelopeHistory ++ [(lastGeneration envelopeHistory).map fun f =>
    if f.name == "cursor" then { f with kind := FieldKind.required } else f]

-- ── Bool plumbing ──────────────────────────────────────────────────────────

theorem and_true_left {p q : Bool} (h : p && q = true) : p = true := by
  cases p <;> cases q <;> simp_all

theorem and_true_right {p q : Bool} (h : p && q = true) : q = true := by
  cases p <;> cases q <;> simp_all

theorem and_eq_true {p q : Bool} (hp : p = true) (hq : q = true) : p && q = true := by
  cases p <;> cases q <;> simp_all

/-- Every element of a list satisfies a decidable predicate when the
list's `all` of `decide` is true. -/
theorem all_decide_of_all {α : Type} {p : α → Prop} [DecidablePred p] :
    ∀ (l : List α), l.all (fun x => decide (p x)) = true → ∀ x ∈ l, p x := by
  intro l
  induction l with
  | nil => intro _ x hx; cases hx
  | cons y ys ih =>
    intro h x hx
    simp only [List.mem_cons] at hx
    rcases hx with rfl | hx
    · exact of_decide_eq_true (and_true_left h)
    · exact ih (and_true_right h) x hx

-- ── The law: additive steps preserve the required-field set ────────────────

theorem append_of_fieldsPrefix :
    ∀ (a b : Schema), fieldsPrefix a b = true → b = a ++ b.drop a.length := by
  intro a
  induction a with
  | nil =>
    intro b _
    rfl
  | cons f fs ih =>
    intro b hb
    cases b with
    | nil =>
      simp [fieldsPrefix] at hb
    | cons g gs =>
      have hfg : f = g := of_decide_eq_true (and_true_left hb)
      have hrest : fieldsPrefix fs gs = true := and_true_right hb
      have hgs : gs = fs ++ gs.drop fs.length := ih gs hrest
      have hdrop : (g :: gs).drop (f :: fs).length = gs.drop fs.length := rfl
      rw [hdrop]
      show g :: gs = f :: (fs ++ gs.drop fs.length)
      rw [← hgs, hfg]

theorem filter_required_nil (t : Schema)
    (h : ∀ f ∈ t, f.kind = FieldKind.optional) :
    t.filter (fun f => decide (f.kind = FieldKind.required)) = [] := by
  revert h
  induction t with
  | nil => intro _; rfl
  | cons y ys ih =>
    intro h
    have hy : y.kind = FieldKind.optional := h y (List.mem_cons.mpr (Or.inl rfl))
    have hyne : (decide (y.kind = FieldKind.required)) = false := by
      rw [hy]
      rfl
    simp only [List.filter_cons, hyne]
    exact ih (fun f hf => h f (List.mem_cons.mpr (Or.inr hf)))

theorem requiredNames_append (a t : Schema) :
    requiredNames (a ++ t) = requiredNames a ++ requiredNames t := by
  simp only [requiredNames, requiredFields, List.filter_append, List.map_append]

theorem requiredNames_nil_of_all_optional (t : Schema)
    (h : ∀ f ∈ t, f.kind = FieldKind.optional) : requiredNames t = [] := by
  simp only [requiredNames, requiredFields, filter_required_nil t h, List.map_nil]

theorem additiveStep_requiredNames_eq :
    ∀ (a b : Schema), additiveStep a b = true → requiredNames a = requiredNames b := by
  intro a b hstep
  have hpre : fieldsPrefix a b = true := and_true_left hstep
  have hopt :
      (b.drop a.length).all (fun f => decide (f.kind = FieldKind.optional)) = true :=
    and_true_right hstep
  have hforall : ∀ f ∈ b.drop a.length, f.kind = FieldKind.optional :=
    all_decide_of_all _ hopt
  have heq : b = a ++ b.drop a.length := append_of_fieldsPrefix a b hpre
  rw [heq, requiredNames_append, requiredNames_nil_of_all_optional _ hforall,
    List.append_nil]

/-- Over a declared additive chain, every generation carries the SAME
required-field set: the law the window's compatibility rests on. -/
theorem requiredNames_stable :
    ∀ (chain : List Schema), additiveChain chain = true →
      ∀ c ∈ chain, ∀ w ∈ chain, requiredNames c = requiredNames w := by
  intro chain
  induction chain with
  | nil => intro _ c hc; cases hc
  | cons a rest ih =>
    intro hchain c hc w hw
    cases rest with
    | nil =>
      simp only [List.mem_cons] at hc hw
      rcases hc with rfl | hc <;> rcases hw with rfl | hw
      · rfl
      · cases hw
      · cases hc
      · cases hc
    | cons b rest' =>
      have hstep : additiveStep a b = true := and_true_left hchain
      have htail : additiveChain (b :: rest') = true := and_true_right hchain
      have hab : requiredNames a = requiredNames b :=
        additiveStep_requiredNames_eq a b hstep
      have hst :
          ∀ x ∈ b :: rest', ∀ y ∈ b :: rest', requiredNames x = requiredNames y :=
        ih htail
      have hb : b ∈ b :: rest' := List.mem_cons.mpr (Or.inl rfl)
      simp only [List.mem_cons] at hc hw
      rcases hc with rfl | rfl | hc <;>
        rcases hw with rfl | rfl | hw
      · rfl
      · exact hab
      · exact hab.trans (hst b hb w (List.mem_cons.mpr (Or.inr hw)))
      · exact hab.symm
      · rfl
      · exact hst _ hb _ (List.mem_cons.mpr (Or.inr hw))
      · exact (hst c (List.mem_cons.mpr (Or.inr hc)) b hb).trans hab.symm
      · exact hst c (List.mem_cons.mpr (Or.inr hc)) w hb
      · exact hst c (List.mem_cons.mpr (Or.inr hc)) w
          (List.mem_cons.mpr (Or.inr hw))

-- ── The reader's presence facts ─────────────────────────────────────────────

/-- A required name is always in the payload's keys: the writer emits
every required field whatever it omits. -/
theorem requiredNames_mem_keys (s : Schema) (skipped : List String) (n : String) :
    n ∈ requiredNames s → n ∈ payloadKeys (payloadOf s skipped) := by
  intro hn
  have h1 : ∃ f ∈ requiredFields s, f.name = n := List.mem_map.mp hn
  rcases h1 with ⟨f, hf, hfn⟩
  have hf' : f ∈ s := (List.mem_filter.mp hf).1
  have hk : decide (f.kind = FieldKind.required) = true := (List.mem_filter.mp hf).2
  have hemit :
      (decide (f.kind = FieldKind.required) ||
        !(skipped.any fun o => o == f.name)) = true := by
    rw [hk]
    exact Bool.true_or _
  have hmem :
      f ∈ s.filter
        (fun f => decide (f.kind = FieldKind.required) ||
          !(skipped.any fun o => o == f.name)) :=
    List.mem_filter.mpr ⟨hf', hemit⟩
  show n ∈ List.map Prod.fst
    (List.map (fun f => (f.name, "v:" ++ f.name))
      (s.filter (fun f => decide (f.kind = FieldKind.required) ||
        !(skipped.any fun o => o == f.name))))
  rw [← hfn]
  exact List.mem_map.mpr ⟨(f.name, "v:" ++ f.name),
    List.mem_map.mpr ⟨f, hmem, rfl⟩, rfl⟩

theorem readerAccepts_of_requiredNames (c w : Schema) (skipped : List String)
    (h : ∀ f ∈ requiredFields c, f.name ∈ requiredNames w) :
    readerAccepts c (payloadOf w skipped) = true := by
  simp only [readerAccepts, List.all_eq_true, List.any_eq_true]
  intro f hf
  exact ⟨f.name, requiredNames_mem_keys w skipped f.name (h f hf),
    beq_self_eq_true f.name⟩

-- ── The theorem the row names ───────────────────────────────────────────────

/-- **Schema evolution stays compatible within the declared window**
(MEDULLA-CONTRACT-R081.2, `pc/schema_evolution_compatibility`): over
every declared additive chain of schema generations, every pair of
generations is compatible in both directions — the old client reads the
new payload, the new client reads the old one. An evolution that
appends a required field, removes a field, or promotes an optional one
is outside the chain's discipline, and the planted battery below says
so with a witness. -/
theorem schema_evolution_compatibility :
    ∀ (chain : List Schema), additiveChain chain = true →
      ∀ c ∈ chain, ∀ w ∈ chain, pairCompatible c w = true := by
  intro chain hchain c hc w hw
  have hreq : requiredNames c = requiredNames w :=
    requiredNames_stable chain hchain c hc w hw
  have h1 : readerAccepts c (payloadOf w (optionalNames w)) = true :=
    readerAccepts_of_requiredNames c w (optionalNames w) (fun f hf => by
      have hname : f.name ∈ requiredNames c := by
        simp only [requiredNames, List.mem_map]
        exact ⟨f, hf, rfl⟩
      rw [hreq] at hname
      exact hname)
  have h2 : readerAccepts w (payloadOf c (optionalNames c)) = true :=
    readerAccepts_of_requiredNames w c (optionalNames c) (fun f hf => by
      have hname : f.name ∈ requiredNames w := by
        simp only [requiredNames, List.mem_map]
        exact ⟨f, hf, rfl⟩
      rw [← hreq] at hname
      exact hname)
  exact and_eq_true h1 h2

-- ── The engine instantiation ────────────────────────────────────────────────

theorem envelopeCore_required_names :
    requiredNames envelopeCore =
      ["schema_version", "envelope_id", "mutation", "content_version", "privacy"] := by
  decide

theorem envelopeHistory_is_additive : additiveChain envelopeHistory = true := by
  decide

/-- The law discharges the engine data: every pair of envelope
generations reads each other's payloads. -/
theorem envelopeHistory_pairs_compatible :
    ∀ c ∈ envelopeHistory, ∀ w ∈ envelopeHistory, pairCompatible c w = true :=
  schema_evolution_compatibility envelopeHistory envelopeHistory_is_additive

theorem versionGate_admits_declared :
    versionInWindow changeEnvelopeVersion = true := by
  rfl

theorem versionGate_refuses_other :
    versionInWindow (changeEnvelopeVersion + 1) = false := by
  rfl

-- ── Honest refusals: payloads missing a core field ─────────────────────────

theorem readerRefuses_missing_privacy :
    readerAccepts (lastGeneration envelopeHistory)
      ((payloadOf (lastGeneration envelopeHistory) []).filter
        fun kv => kv.1 != "privacy") = false := by
  decide

theorem readerRefuses_missing_envelope_id :
    readerAccepts (lastGeneration envelopeHistory)
      ((payloadOf (lastGeneration envelopeHistory) []).filter
        fun kv => kv.1 != "envelope_id") = false := by
  decide

theorem readerRefuses_missing_schema_version :
    readerAccepts (lastGeneration envelopeHistory)
      ((payloadOf (lastGeneration envelopeHistory) []).filter
        fun kv => kv.1 != "schema_version") = false := by
  decide

-- ── The planted evolutions: each really breaks the law ─────────────────────

theorem plantedAddsRequired_not_additive :
    additiveChain plantedAddsRequired = false := by
  decide

theorem plantedAddsRequired_breaks :
    pairCompatible (lastGeneration envelopeHistory)
      (lastGeneration plantedAddsRequired) = false := by
  decide

theorem plantedRemovesCore_not_additive :
    additiveChain plantedRemovesCore = false := by
  decide

theorem plantedRemovesCore_breaks :
    pairCompatible (lastGeneration envelopeHistory)
      (lastGeneration plantedRemovesCore) = false := by
  decide

theorem plantedPromotesOptional_not_additive :
    additiveChain plantedPromotesOptional = false := by
  decide

theorem plantedPromotesOptional_breaks :
    pairCompatible (lastGeneration envelopeHistory)
      (lastGeneration plantedPromotesOptional) = false := by
  decide

end SchemaEvolution
