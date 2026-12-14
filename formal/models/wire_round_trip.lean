/-
 MEDULLA-CONTRACT-R081.1 — the served wire round-trip identity.

 The engine's wire contract, referenced as data:

 * the value shapes `rmp_serde` writes — bool, int, text, nil, bytes
   (`serde_bytes` on `Vec<u8>` fields → a msgpack bin, modelled as a byte
   list), list, map — are the `WVal` inductive below;
 * the method fragment is served variants of
   `crates/medulla-protocol-types/src/protocol/method/method_00.rs`:
   `AddNode`, `CreateNodeIfAbsent`, `RemoveNode`, `HasNode`, `GetNodes`,
   `GetNodesByLabel` (with `#[serde(default)] after` and `limit`), encoded
   with the engine's adjacent tagging
   (`#[serde(tag = "method", content = "params")]`, `Method::tag_name`);
 * the request envelope follows `crates/medulla-protocol-types/src/protocol.rs::Request`:
   `id`, `graph`, `auth_token`, optional `agent_id` (`deserialize_required_option`
   is plain `Option::deserialize`: nil → none, text → some), optional `trace_id`
   (`skip_serializing_if`), and the method FLATTENED into the envelope map
   (`#[serde(flatten)]`);
 * the result fragment covers the result shapes of the modelled methods:
   scalars — bool (`HasNode`), text/bytes (`GetNodeProperties`) — and the
   flat row lists the engine serves (`GetNodes`/`GetNodesByLabel` return
   `Vec<Node>`: node id, labels, `properties_msgpack`).

 Deviations, recorded in the plan's dated Amendment (2026-12-14):

 * the file is `wire_round_trip.lean` — hyphens are invalid in Lean module
   names (the row's Shape said `wire-round-trip.lean`);
 * bytes are `List Nat` (the engine's `Vec<u8>`); the model does not enforce
   the byte range — the engine's `serde_bytes` does not either at this layer;
 * unsigned fields (`usize`/`u64`) are modelled with the `Int.ofNat`
   constructor, so a negative integer decodes to `none` (the engine's
   unsigned types cannot hold one);
 * result lists are flat (the engine's served result lists are `Vec<Node>`,
   one level of rows — no nested result lists exist in the served shapes);
 * the envelope decoder looks up only the known keys and ignores unknown
   extras; the engine's `deny_unknown_fields` would reject them — the
   identity theorems quantify over ENCODED values, which never carry extras,
   so the claim is unaffected;
 * out of scope, stated: the full `Method` enum (the engine's own per-variant
   bound is the wire-vector round-trip tests,
   `crates/medulla-protocol-types/tests/process_wire_vectors.rs` and
   `capacity_lease_wire_vectors.rs`); byte-level msgpack framing and the
   `eg2.` canonical-body signing (`crates/medulla-method-codec`);
   schema evolution (`MEDULLA-CONTRACT-R081.2`).

 The theorem `wire_round_trip` (the row's `Formal: pc/wire_round_trip`):
 for every method, request envelope, and result in the fragment, decoding
 the encoded value returns the original value — and every malformed wire the
 honest decoder refuses, it refuses. The planted decoders (drop the cursor,
 swap the tag and params keys, accept an empty map as a default method)
 each really drift, and the model says so with a witness.
-/

namespace WireRoundTrip

-- ── Wire values ────────────────────────────────────────────────────────────

/-- The value-level wire form: a stand-in for the MessagePack values
`rmp_serde` writes. `bytes` is the `serde_bytes` shape of a `Vec<u8>` field;
`nil` is serde's `Option::None` / `null`. -/
inductive WVal where
  | bool : Bool → WVal
  | int : Int → WVal
  | text : String → WVal
  | nil : WVal
  | bytes : List Nat → WVal
  | list : List WVal → WVal
  | map : List (String × WVal) → WVal
  deriving Repr

mutual
/-- Structural boolean equality on wire values. Hand-written: the type is
recursive, so `deriving` has no handler; the driver's verdicts compare
through it. -/
def wvalEq : WVal → WVal → Bool
  | .bool a, .bool b => a == b
  | .int a, .int b => a == b
  | .text a, .text b => a == b
  | .nil, .nil => true
  | .bytes a, .bytes b => a == b
  | .list a, .list b => listWvalEq a b
  | .map a, .map b => pairWvalEq a b
  | _, _ => false

def listWvalEq : List WVal → List WVal → Bool
  | [], [] => true
  | x :: xs, y :: ys => wvalEq x y && listWvalEq xs ys
  | _, _ => false

def pairWvalEq : List (String × WVal) → List (String × WVal) → Bool
  | [], [] => true
  | (k1, v1) :: ks1, (k2, v2) :: ks2 => k1 == k2 && wvalEq v1 v2 && pairWvalEq ks1 ks2
  | _, _ => false
end

-- ── The method fragment ────────────────────────────────────────────────────

/-- The modelled fragment of the served `Method` enum: variants of
`crates/medulla-protocol-types/src/protocol/method/method_00.rs`, with the
engine's field types (`String`, `Option<String>`, `usize`, `Vec<u8>` via
`serde_bytes`). -/
inductive Method where
  /-- `AddNode { node_id, properties_msgpack }`. -/
  | addNode : String → List Nat → Method
  /-- `CreateNodeIfAbsent { node_id, properties_msgpack }`. -/
  | createNodeIfAbsent : String → List Nat → Method
  /-- `RemoveNode { node_id }`. -/
  | removeNode : String → Method
  /-- `HasNode { node_id }`. -/
  | hasNode : String → Method
  /-- `GetNodes` (the unit variant: no params on the wire). -/
  | getNodes : Method
  /-- `GetNodesByLabel { label, after, limit }`. -/
  | getNodesByLabel : String → Option String → Nat → Method
  deriving DecidableEq, BEq, Repr

/-- The adjacent tag of a method: `Method::tag_name` — the variant's name. -/
def tagName : Method → String
  | .addNode .. => "AddNode"
  | .createNodeIfAbsent .. => "CreateNodeIfAbsent"
  | .removeNode .. => "RemoveNode"
  | .hasNode .. => "HasNode"
  | .getNodes => "GetNodes"
  | .getNodesByLabel .. => "GetNodesByLabel"

/-- The params field map of a method, in declaration order (serde struct
order). The unit variant carries no params at all — `#[serde(tag, content)]`
writes only `{"method": ...}` for it. -/
def paramsOf : Method → List (String × WVal)
  | .addNode id props =>
    [ ("node_id", .text id), ("properties_msgpack", .bytes props) ]
  | .createNodeIfAbsent id props =>
    [ ("node_id", .text id), ("properties_msgpack", .bytes props) ]
  | .removeNode id => [ ("node_id", .text id) ]
  | .hasNode id => [ ("node_id", .text id) ]
  | .getNodes => []
  | .getNodesByLabel label after limit =>
    [ ( "label", .text label )
    , ( "after", match after with | none => .nil | some s => .text s )
    , ( "limit", .int (Int.ofNat limit) ) ]

/-- The encode: the adjacent-tagged form `{"method": <tag>, "params": <fields>}`. -/
def encodeMethod : Method → WVal
  | .getNodes => .map [ ("method", .text "GetNodes") ]
  | m =>
    .map
      [ ("method", .text (tagName m)), ("params", .map (paramsOf m)) ]

-- ── Decoding ───────────────────────────────────────────────────────────────

/-- Struct-map field lookup by key (serde's field-name lookup). -/
def lookup (k : String) : List (String × WVal) → Option WVal
  | [] => none
  | (k', v) :: rest => if k = k' then some v else lookup k rest

def decText : WVal → Option String
  | .text s => some s
  | _ => none

def decBytes : WVal → Option (List Nat)
  | .bytes bs => some bs
  | _ => none

/-- `Option<String>` decoding: serde's `null` is `none`, a string is `some`. -/
def decOptText : WVal → Option (Option String)
  | .nil => some none
  | .text s => some (some s)
  | _ => none

/-- An unsigned field: only a non-negative integer decodes (the engine's
types are unsigned; a negative integer is a wire error, not a wraparound). -/
def decNatInt : WVal → Option Nat
  | .int (Int.ofNat k) => some k
  | _ => none

/-- The params of a method must be a struct map. -/
def decFields : WVal → Option (List (String × WVal))
  | .map fs => some fs
  | _ => none

def decodeAddNode (fs : List (String × WVal)) : Option Method :=
  match lookup "params" fs with
  | none => none
  | some params =>
    match decFields params with
    | none => none
    | some fields =>
      match lookup "node_id" fields with
      | none => none
      | some nodeIdVal =>
        match decText nodeIdVal with
        | none => none
        | some id =>
          match lookup "properties_msgpack" fields with
          | none => none
          | some propsVal =>
            match decBytes propsVal with
            | none => none
            | some props => some (.addNode id props)

def decodeCreateNodeIfAbsent (fs : List (String × WVal)) : Option Method :=
  match lookup "params" fs with
  | none => none
  | some params =>
    match decFields params with
    | none => none
    | some fields =>
      match lookup "node_id" fields with
      | none => none
      | some nodeIdVal =>
        match decText nodeIdVal with
        | none => none
        | some id =>
          match lookup "properties_msgpack" fields with
          | none => none
          | some propsVal =>
            match decBytes propsVal with
            | none => none
            | some props => some (.createNodeIfAbsent id props)

def decodeRemoveNode (fs : List (String × WVal)) : Option Method :=
  match lookup "params" fs with
  | none => none
  | some params =>
    match decFields params with
    | none => none
    | some fields =>
      match lookup "node_id" fields with
      | none => none
      | some nodeIdVal =>
        match decText nodeIdVal with
        | none => none
        | some id => some (.removeNode id)

def decodeHasNode (fs : List (String × WVal)) : Option Method :=
  match lookup "params" fs with
  | none => none
  | some params =>
    match decFields params with
    | none => none
    | some fields =>
      match lookup "node_id" fields with
      | none => none
      | some nodeIdVal =>
        match decText nodeIdVal with
        | none => none
        | some id => some (.hasNode id)

def decodeGetNodesByLabel (fs : List (String × WVal)) : Option Method :=
  match lookup "params" fs with
  | none => none
  | some params =>
    match decFields params with
    | none => none
    | some fields =>
      match lookup "label" fields with
      | none => none
      | some labelVal =>
        match decText labelVal with
        | none => none
        | some label =>
          match lookup "after" fields with
          | none => none
          | some afterVal =>
            match decOptText afterVal with
            | none => none
            | some after =>
              match lookup "limit" fields with
              | none => none
              | some limitVal =>
                match decNatInt limitVal with
                | none => none
                | some limit => some (.getNodesByLabel label after limit)

/-- The decode: `none` for every wire the engine's decoder refuses — a
non-map, a missing or non-text tag, an unknown tag, a missing or wrongly
typed params field. -/
def decodeMethod : WVal → Option Method
  | .map fs =>
    match lookup "method" fs with
    | none => none
    | some tag =>
      match decText tag with
      | none => none
      | some t =>
        match t with
        | "AddNode" => decodeAddNode fs
        | "CreateNodeIfAbsent" => decodeCreateNodeIfAbsent fs
        | "RemoveNode" => decodeRemoveNode fs
        | "HasNode" => decodeHasNode fs
        | "GetNodes" => some .getNodes
        | "GetNodesByLabel" => decodeGetNodesByLabel fs
        | _ => none
  | _ => none

/-- The round-trip identity, per method: decode ∘ encode is the identity on
the fragment. -/
theorem decodeMethod_encodeMethod (m : Method) :
    decodeMethod (encodeMethod m) = some m := by
  cases m with
  | addNode id props =>
    simp [decodeMethod, decodeAddNode, encodeMethod, paramsOf, tagName,
      lookup, decText, decBytes, decFields]
  | createNodeIfAbsent id props =>
    simp [decodeMethod, decodeCreateNodeIfAbsent, encodeMethod, paramsOf,
      tagName, lookup, decText, decBytes, decFields]
  | removeNode id =>
    simp [decodeMethod, decodeRemoveNode, encodeMethod, paramsOf, tagName,
      lookup, decText, decFields]
  | hasNode id =>
    simp [decodeMethod, decodeHasNode, encodeMethod, paramsOf, tagName,
      lookup, decText, decFields]
  | getNodes =>
    simp [decodeMethod, encodeMethod, lookup, decText]
  | getNodesByLabel label after limit =>
    cases after with
    | none =>
      simp [decodeMethod, decodeGetNodesByLabel, encodeMethod, paramsOf,
        tagName, lookup, decText, decOptText, decNatInt, decFields]
    | some s =>
      simp [decodeMethod, decodeGetNodesByLabel, encodeMethod, paramsOf,
        tagName, lookup, decText, decOptText, decNatInt, decFields]

-- ── The request envelope ───────────────────────────────────────────────────

/-- The modelled request envelope: `protocol.rs::Request` — the method is
FLATTENED into the envelope map (`#[serde(flatten)]`). -/
structure ReqEnv where
  id : Nat
  graph : String
  authToken : String
  agentId : Option String
  traceId : Option String
  method : Method
  deriving DecidableEq, BEq, Repr

/-- The method's entries inside the flattened envelope map. -/
def methodEntries : Method → List (String × WVal)
  | .getNodes => [ ("method", .text "GetNodes") ]
  | m =>
    [ ("method", .text (tagName m)), ("params", .map (paramsOf m)) ]

/-- The encode: envelope fields in declaration order, then the flattened
method entries — one map, as serde's `flatten` writes it. -/
def encodeReqEnv (r : ReqEnv) : WVal :=
  .map
    ( [ ("id", .int (Int.ofNat r.id))
      , ("graph", .text r.graph)
      , ("auth_token", .text r.authToken)
      , ("agent_id", match r.agentId with | none => .nil | some s => .text s)
      , ("trace_id", match r.traceId with | none => .nil | some s => .text s) ]
      ++ methodEntries r.method )

def decodeReqEnvBase (fs : List (String × WVal)) :
    Option (Nat × String × String) :=
  match lookup "id" fs with
  | none => none
  | some idVal =>
    match decNatInt idVal with
    | none => none
    | some id =>
      match lookup "graph" fs with
      | none => none
      | some graphVal =>
        match decText graphVal with
        | none => none
        | some graph =>
          match lookup "auth_token" fs with
          | none => none
          | some authTokenVal =>
            match decText authTokenVal with
            | none => none
            | some authToken => some (id, graph, authToken)

def decodeReqEnvOpts (fs : List (String × WVal)) :
    Option (Option String × Option String) :=
  match lookup "agent_id" fs with
  | none => none
  | some agentVal =>
    match decOptText agentVal with
    | none => none
    | some agentId =>
      match lookup "trace_id" fs with
      | none => none
      | some traceVal =>
        match decOptText traceVal with
        | none => none
        | some traceId => some (agentId, traceId)

/-- The decode: `none` when a known field is missing or wrongly typed; the
flattened method is decoded from the same map. -/
def decodeReqEnv : WVal → Option ReqEnv
  | .map fs =>
    match decodeReqEnvBase fs with
    | none => none
    | some (id, graph, authToken) =>
      match decodeReqEnvOpts fs with
      | none => none
      | some (agentId, traceId) =>
        match decodeMethod (.map fs) with
        | none => none
        | some method =>
          some { id := id, graph := graph, authToken := authToken
               , agentId := agentId, traceId := traceId, method := method }
  | _ => none

/-- The round-trip identity, per request envelope. -/
theorem decodeReqEnv_encodeReqEnv (r : ReqEnv) :
    decodeReqEnv (encodeReqEnv r) = some r := by
  cases r with
  | mk id graph authToken agentId traceId method =>
    cases method with
    | addNode nid props =>
      cases agentId <;> cases traceId <;>
        rfl
    | createNodeIfAbsent nid props =>
      cases agentId <;> cases traceId <;>
        rfl
    | removeNode nid =>
      cases agentId <;> cases traceId <;>
        rfl
    | hasNode nid =>
      cases agentId <;> cases traceId <;>
        rfl
    | getNodes =>
      cases agentId <;> cases traceId <;>
        rfl
    | getNodesByLabel label after limit =>
      cases after <;> cases agentId <;> cases traceId <;>
        rfl


-- ── The result fragment ────────────────────────────────────────────────────

/-- A modelled result scalar: the result shapes of the modelled methods —
bool (`HasNode`), text/bytes (`GetNodeProperties`). -/
inductive ResItem where
  | bool : Bool → ResItem
  | text : String → ResItem
  | bytes : List Nat → ResItem
  /-- A node row: node id, labels, `properties_msgpack`. -/
  | node : String → List String → List Nat → ResItem
  deriving DecidableEq, BEq, Repr

/-- A modelled result: one scalar, or the flat row list the engine serves
(`GetNodes`/`GetNodesByLabel` return `Vec<Node>`). -/
inductive ResVal where
  | single : ResItem → ResVal
  | list : List ResItem → ResVal
  deriving DecidableEq, BEq, Repr

/-- The encode of a result scalar: a node row is a struct map with the row
fields. -/
def encodeResItem : ResItem → WVal
  | .bool b => .bool b
  | .text s => .text s
  | .bytes bs => .bytes bs
  | .node id labels props =>
    .map
      [ ("node_id", .text id)
      , ( "labels", .list (labels.map (fun s => WVal.text s)) )
      , ("properties_msgpack", .bytes props) ]

/-- The encode: a result list is a wire list of encoded rows. -/
def encodeRes : ResVal → WVal
  | .single x => encodeResItem x
  | .list xs => .list (xs.map encodeResItem)

def decodeTexts : List WVal → Option (List String)
  | [] => some []
  | v :: vs =>
    match decText v with
    | none => none
    | some s =>
      match decodeTexts vs with
      | none => none
      | some rest => some (s :: rest)

def decodeLabels : WVal → Option (List String)
  | .list xs => decodeTexts xs
  | _ => none

def decodeResItem : WVal → Option ResItem
  | .bool b => some (.bool b)
  | .text s => some (.text s)
  | .bytes bs => some (.bytes bs)
  | .map fs =>
    match lookup "node_id" fs with
    | none => none
    | some idVal =>
      match decText idVal with
      | none => none
      | some id =>
        match lookup "labels" fs with
        | none => none
        | some labelsVal =>
          match decodeLabels labelsVal with
          | none => none
          | some labels =>
            match lookup "properties_msgpack" fs with
            | none => none
            | some propsVal =>
              match decBytes propsVal with
              | none => none
              | some props => some (.node id labels props)
  | _ => none

def decodeResItems : List WVal → Option (List ResItem)
  | [] => some []
  | v :: vs =>
    match decodeResItem v with
    | none => none
    | some r =>
      match decodeResItems vs with
      | none => none
      | some rs => some (r :: rs)

def decodeRes : WVal → Option ResVal
  | .list xs =>
    match decodeResItems xs with
    | none => none
    | some items => some (.list items)
  | w =>
    match decodeResItem w with
    | none => none
    | some x => some (.single x)

/-- Decoding a list of encoded texts is the identity. -/
theorem decodeTexts_map_text (xs : List String) :
    decodeTexts (xs.map (fun s => WVal.text s)) = some xs := by
  induction xs with
  | nil => rfl
  | cons s xs ih => simp [decodeTexts, decText, ih]

/-- The round-trip identity, per result scalar. -/
theorem decodeResItem_encodeResItem (x : ResItem) :
    decodeResItem (encodeResItem x) = some x := by
  cases x with
  | bool b => rfl
  | text s => rfl
  | bytes bs => rfl
  | node id labels props =>
    simp [decodeResItem, encodeResItem, lookup, decText, decodeLabels,
      decodeTexts_map_text, decBytes]

/-- Decoding a list of encoded rows is the identity on the list. -/
theorem decodeResItems_encodeResItems (xs : List ResItem) :
    decodeResItems (xs.map encodeResItem) = some xs := by
  induction xs with
  | nil => rfl
  | cons x xs ih => simp [decodeResItems, decodeResItem_encodeResItem, ih]

/-- The round-trip identity, per result. -/
theorem decodeRes_encodeRes (v : ResVal) : decodeRes (encodeRes v) = some v := by
  cases v with
  | single x =>
    cases x with
    | bool b => rfl
    | text s => rfl
    | bytes bs => rfl
    | node id labels props =>
      simp [decodeRes, decodeResItem, encodeRes, encodeResItem, lookup, decText,
        decodeLabels, decodeTexts_map_text, decBytes]
  | list xs => simp [decodeRes, encodeRes, decodeResItems_encodeResItems]

-- ── The theorem the row names ───────────────────────────────────────────────

/-- **The wire round-trip** (MEDULLA-CONTRACT-R081.1, `pc/wire_round_trip`):
every served method, request envelope, and result in the modelled fragment
survives encode/decode unchanged; the list encoder composes over the row
encoder, so the claim covers the served shapes (scalar results and row
lists). -/
theorem wire_round_trip :
    (∀ m : Method, decodeMethod (encodeMethod m) = some m) ∧
      (∀ r : ReqEnv, decodeReqEnv (encodeReqEnv r) = some r) ∧
      (∀ v : ResVal, decodeRes (encodeRes v) = some v) :=
  ⟨decodeMethod_encodeMethod, decodeReqEnv_encodeReqEnv, decodeRes_encodeRes⟩

-- ── Honest refusals: the malformed wires ───────────────────────────────────

theorem decodeMethod_rejects_empty_map : decodeMethod (.map []) = none := by
  simp [decodeMethod, lookup]

theorem decodeMethod_rejects_non_map : decodeMethod .nil = none := by
  rfl

theorem decodeMethod_rejects_unknown_tag :
    decodeMethod (.map [ ("method", .text "DropTable") ]) = none := by
  simp [decodeMethod, lookup, decText]

theorem decodeMethod_rejects_non_text_tag :
    decodeMethod (.map [ ("method", .nil) ]) = none := by
  simp [decodeMethod, lookup, decText]

theorem decodeMethod_rejects_wrong_params :
    decodeMethod (.map [ ("method", .text "AddNode"), ("params", .nil) ]) =
      none := by
  simp [decodeMethod, decodeAddNode, lookup, decText, decFields]

theorem decodeMethod_rejects_missing_field :
    decodeMethod
      (.map [ ("method", .text "AddNode")
           , ("params", .map [ ("node_id", .text "n1") ]) ]) =
      none := by
  simp [decodeMethod, decodeAddNode, lookup, decText, decFields]

-- ── The planted decoders: each really drifts ───────────────────────────────

def dropsCursorByLabel (fs : List (String × WVal)) : Option Method :=
  match lookup "params" fs with
  | none => none
  | some params =>
    match decFields params with
    | none => none
    | some fields =>
      match lookup "label" fields with
      | none => none
      | some labelVal =>
        match decText labelVal with
        | none => none
        | some label =>
          match lookup "limit" fields with
          | none => none
          | some limitVal =>
            match decNatInt limitVal with
            | none => none
            | some limit => some (.getNodesByLabel label none limit)

/-- Planted decoder 1 — drops the cursor: decodes `GetNodesByLabel` with
`after := none` whatever the wire carries. -/
def decodeDropsCursor : WVal → Option Method
  | .map fs =>
    match lookup "method" fs with
    | some (.text "GetNodesByLabel") => dropsCursorByLabel fs
    | _ => decodeMethod (.map fs)
  | m => decodeMethod m

/-- Planted decoder 2 — swaps the keys: reads the tag from `"params"` and
the params from `"method"`. -/
def decodeSwapsKeys : WVal → Option Method
  | .map fs =>
    match lookup "params" fs with
    | some (.text t) =>
      match t with
      | "GetNodes" => some .getNodes
      | _ => none
    | _ => none
  | _ => none

/-- Planted decoder 3 — accepts an empty map as the default method; the
honest decoder refuses it. -/
def decodeDefaultsEmpty : WVal → Option Method
  | .map [] => some .getNodes
  | m => decodeMethod m

theorem planted_cursor_drifts :
    decodeDropsCursor (encodeMethod (.getNodesByLabel "L" (.some "n5") 3)) ≠
      some (.getNodesByLabel "L" (.some "n5") 3) := by
  decide

theorem planted_swap_drifts :
    decodeSwapsKeys (encodeMethod .getNodes) ≠ some .getNodes := by
  decide

theorem planted_accepts_empty_map :
    decodeDefaultsEmpty (.map []) = some .getNodes := by
  rfl

theorem planted_drifts_on_empty_map :
    decodeDefaultsEmpty (.map []) ≠ decodeMethod (.map []) := by
  simp [planted_accepts_empty_map, decodeMethod_rejects_empty_map]

end WireRoundTrip
