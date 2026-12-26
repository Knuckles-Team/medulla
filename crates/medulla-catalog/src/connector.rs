//! The catalog of one connector, derived from the pack the engine holds
//! (MEDULLA-TYPED-PACKS-R106.3).
//!
//! [`connector_catalog`] is pure: the caller hands over what the current head of the pack says
//! and what the onboarding host adds, and gets every catalog triple of the connector. What a
//! tool does comes from the pack. A host can only state it stricter
//! ([`ToolAction::stricter`]), and a tool nobody states an effect for counts as writing.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

pub use crate::emit::encode;
use medulla_protocol_types::change_envelope::{asset_name, names_a_node, shown_address};

use crate::emit::{Object, Triple, CAT, CORE, OWNER_MISSING_FLAG, SKOS_PREF_LABEL};

/// The connector pack vocabulary namespace.
pub const CP: &str = "https://knuckles-team.github.io/ontology/connector-pack#";
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDFS_LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";
const RDFS_COMMENT: &str = "http://www.w3.org/2000/01/rdf-schema#comment";
const OWL_CLASS: &str = "http://www.w3.org/2002/07/owl#Class";
const ONTOLOGY_ROOT: &str = "https://knuckles-team.github.io/ontology/";
/// How many characters of a description the catalog shows.
const COMMENT_CHARS: usize = 500;

/// What a call of a tool does, from harmless to destructive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ToolAction {
    /// Reads only.
    Read,
    /// Writes, or nobody says what it does.
    Write,
    /// Can destroy what it touches.
    Destroy,
}

impl ToolAction {
    /// What the statements of a pack amount to. When they contradict each other the
    /// strictest one counts, and no statement at all counts as a write.
    pub fn stated(
        read_only: Option<bool>,
        destructive: Option<bool>,
        writes: Option<bool>,
    ) -> Self {
        if destructive == Some(true) {
            Self::Destroy
        } else if writes == Some(true) || read_only != Some(true) {
            Self::Write
        } else {
            Self::Read
        }
    }

    /// The stricter one of the pack's statement and the host's.
    pub fn stricter(self, host: Option<Self>) -> Self {
        host.map_or(self, |host| self.max(host))
    }

    fn iri(self) -> &'static str {
        match self {
            Self::Read => "http://schema.org/SearchAction",
            Self::Write => "http://schema.org/UpdateAction",
            Self::Destroy => "http://schema.org/DeleteAction",
        }
    }
}

/// The kind of one member of the pack that is an asset of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemberKind {
    /// A tool and what a call of it does.
    Tool(ToolAction),
    /// A prompt and the tasks it says it can frame.
    Prompt(Vec<String>),
    /// A skill.
    Skill,
    /// A resource the server hands out under a URI, which is its name here.
    Resource,
}

/// One tool, prompt, skill or resource the current head of the pack publishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// What it is.
    pub kind: MemberKind,
    /// Its name inside the connector.
    pub name: String,
    /// What it is shown as when its name, which can be an address, may not be stored.
    pub title: Option<String>,
    /// The SHA-256 of its body in the pack, as 64 lowercase hex digits.
    pub digest: String,
    /// The description it declares.
    pub description: Option<String>,
}

/// The agent template one prompt of the pack makes (MEDULLA-TYPED-PACKS-R106.14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    /// The prompt, which names the template too.
    pub prompt: String,
    /// The digest of its definition, as 64 lowercase hex digits.
    pub digest: String,
    /// The node of the template in the library, which its agents name.
    pub describes: String,
    /// Its job in a sentence.
    pub goal: Option<String>,
    /// Why no agent can be made of it.
    pub blocked: Option<&'static str>,
    /// The tools and the skills of the pack its prompt names and the pack holds.
    pub uses: Vec<(AssetKind, String)>,
}

/// What a prompt can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    /// A tool.
    Tool,
    /// A skill.
    Skill,
}

impl AssetKind {
    fn token(self) -> &'static str {
        match self {
            Self::Tool => "tool",
            Self::Skill => "skill",
        }
    }
}

/// Everything the catalog of one connector is derived from.
#[derive(Debug, Clone, Copy)]
pub struct ConnectorSurface<'a> {
    /// The connector.
    pub connector: &'a str,
    /// The digest of the pack the members come from. Every asset carries it, so a reader, the
    /// receipt and the removal compare one value.
    pub pack_digest: &'a str,
    /// The published members of the head.
    pub members: &'a [Member],
    /// The agent templates its prompts make.
    pub templates: &'a [Template],
    /// The connector's own declaration of its sources and mappings; `Null` when it has none.
    pub declaration: &'a Value,
    /// The classes the pack's own ontologies declare, by local name.
    pub classes: &'a BTreeMap<String, String>,
    /// The owner the host states; it counts only when the pack declares none.
    pub owner: Option<&'a str>,
    /// The classes of the pack's ontologies that belong to another connector, because it holds
    /// their namespace.
    pub refused: &'a BTreeSet<String>,
}

/// The tasks a prompt says it can frame as a system prompt, read from its declaration
/// (`systemPromptFor`, then `useCase`, in its metadata or beside it). One tagged `system` that names none frames its own
/// title. Nothing is inferred from the text of the prompt.
pub fn prompt_targets(definition: &Value) -> Vec<String> {
    let meta = ["_meta", "meta"]
        .iter()
        .find_map(|key| definition.get(*key).filter(|meta| meta.is_object()));
    let field = |keys: [&str; 2], inner: &str| {
        let found = keys.iter().find_map(|key| meta?.get(*key));
        found.and_then(|found| found.get(inner))
    };
    let text = |value: &Value| {
        let text = value
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty());
        text.map(str::to_string)
    };
    let mut targets: Vec<String> = Vec::new();
    for key in ["systemPromptFor", "useCase"] {
        let named = field(["team.knuckles/prompt"; 2], key).or_else(|| definition.get(key));
        let named = match named {
            Some(Value::Array(named)) => named.iter().filter_map(text).collect(),
            Some(one) => text(one).into_iter().collect::<Vec<_>>(),
            None => Vec::new(),
        };
        for target in named {
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
    }
    let tags = field(["fastmcp", "_fastmcp"], "tags").and_then(Value::as_array);
    let system = tags.is_some_and(|tags| tags.iter().any(|tag| tag == "system"));
    if targets.is_empty() && system {
        let title = definition.get("title").and_then(text);
        targets.extend(title.or_else(|| definition.get("name").and_then(text)));
    }
    targets
}

/// The node of a connector.
pub fn connector_node(connector: &str) -> String {
    format!("urn:arbora:connector:{}", encode(connector))
}

/// The node of one asset of a connector.
///
/// A name that says a host path, a person or a secret is judged before it is encoded and is not in
/// the id, see [`asset_name`].
pub fn asset_node(connector: &str, kind: &str, name: &str) -> String {
    let connector = encode(connector);
    let name = encode(&asset_name(name, name));
    format!("urn:arbora:asset:{connector}:{kind}:{name}")
}

/// The node that names who looks after an asset.
fn steward_node(asset: &str) -> String {
    asset.replacen("urn:arbora:asset:", "urn:arbora:steward:", 1)
}

/// The node of one lineage hop.
fn lineage_node(hop: &str, from: &str, to: &str) -> String {
    format!(
        "urn:arbora:lineage:{hop}:{}:to:{}",
        encode(from),
        encode(to)
    )
}

/// Whether the catalog of `connector` is the only writer of this node.
pub fn owns_node(connector: &str, node: &str) -> bool {
    let connector = encode(connector);
    let of_connector = |node: &str, kind: &str| {
        let rest = node
            .strip_prefix("urn:arbora:")
            .and_then(|rest| rest.strip_prefix(kind));
        rest.and_then(|rest| rest.strip_prefix(connector.as_str()))
            .is_some_and(|rest| rest.starts_with(':'))
    };
    let hop_from = node
        .strip_prefix("urn:arbora:lineage:")
        .and_then(|rest| rest.split_once(':'))
        .and_then(|(_, ends)| ends.strip_prefix(encode("urn:arbora:asset:").as_str()))
        .and_then(|from| from.strip_prefix(encode(&connector).as_str()))
        .is_some_and(|rest| rest.starts_with("%3A"));
    of_connector(node, "asset:") || of_connector(node, "steward:") || hop_from
}

/// The catalog triples of one connector, each once, in a stable order.
pub fn connector_catalog(surface: &ConnectorSurface<'_>) -> Vec<Triple> {
    let mut catalog = Catalog {
        surface,
        node: connector_node(surface.connector),
        assets: BTreeSet::new(),
        triples: BTreeSet::new(),
    };
    let node = catalog.node.clone();
    catalog.iri(&node, RDF_TYPE, &format!("{CP}Connector"));
    catalog.text(&node, RDFS_LABEL, surface.connector);
    // Here and at no asset: a new pack changes the assets whose content is another, and no others.
    catalog.text(&node, &format!("{CP}packVersion"), surface.pack_digest);
    for member in surface.members {
        catalog.member(member);
    }
    for template in surface.templates {
        catalog.template(template);
    }
    let sources = surface.declaration.get("sources").and_then(Value::as_array);
    for source in sources.into_iter().flatten() {
        catalog.source(source);
    }
    catalog.ownership();
    catalog.triples.into_iter().collect()
}

struct Catalog<'a> {
    surface: &'a ConnectorSurface<'a>,
    node: String,
    assets: BTreeSet<String>,
    triples: BTreeSet<Triple>,
}

impl Catalog<'_> {
    fn add(&mut self, subject: &str, predicate: &str, object: Object) {
        self.triples.insert(Triple {
            subject: subject.to_string(),
            predicate: predicate.to_string(),
            object,
        });
    }

    fn iri(&mut self, subject: &str, predicate: &str, object: &str) {
        self.add(subject, predicate, Object::Iri(object.to_string()));
    }

    fn text(&mut self, subject: &str, predicate: &str, object: &str) {
        self.add(subject, predicate, Object::Literal(object.to_string()));
    }

    fn cat(&mut self, subject: &str, local: &str, object: &str) {
        self.iri(subject, &format!("{CAT}{local}"), object);
    }

    fn comment(&mut self, node: &str, description: Option<&str>) {
        if let Some(text) = description.map(str::trim).filter(|text| !text.is_empty()) {
            let shown: String = text.chars().take(COMMENT_CHARS).collect();
            self.text(node, RDFS_COMMENT, &shown);
        }
    }

    /// The node of one asset with what every asset carries.
    fn asset(&mut self, kind: &str, class: &str, name: &str, digest: &str) -> String {
        self.titled(kind, class, (name, name), digest)
    }

    /// The node of one asset by its name, under the title it is shown with.
    fn titled(
        &mut self,
        kind: &str,
        class: &str,
        (name, title): (&str, &str),
        digest: &str,
    ) -> String {
        let node = asset_node(self.surface.connector, kind, &asset_name(name, title));
        let connector = self.node.clone();
        self.iri(&node, RDF_TYPE, &format!("{CAT}{class}"));
        // The write path types each asset so. Said here too, or a later pass would take it out.
        self.iri(&node, RDF_TYPE, &format!("{CAT}Asset"));
        let label = shown_address(if names_a_node(name) { name } else { title });
        self.text(&node, RDFS_LABEL, &label);
        self.text(&node, SKOS_PREF_LABEL, &label);
        self.iri(&node, &format!("{CP}ofConnector"), &connector);
        self.text(&node, &format!("{CP}digest"), digest);
        self.assets.insert(node.clone());
        node
    }

    fn member(&mut self, member: &Member) {
        let (kind, class) = match member.kind {
            MemberKind::Tool(_) => ("tool", "ToolAsset"),
            MemberKind::Prompt(_) => ("prompt", "PromptAsset"),
            MemberKind::Skill => ("skill", "SkillAsset"),
            // Not `resource`: that is a source of records, which has fields and a key.
            MemberKind::Resource => ("mcp-resource", "ResourceAsset"),
        };
        let title = member.title.as_deref().unwrap_or(&member.name);
        let node = self.titled(kind, class, (&member.name, title), &member.digest);
        self.comment(&node, member.description.as_deref());
        match &member.kind {
            MemberKind::Tool(action) => {
                self.cat(&node, "actionType", action.iri());
                let connector = self.node.clone();
                self.cat(&connector, "lineageTo", &node);
            }
            MemberKind::Prompt(targets) => self.prompt_targets(&node, targets),
            MemberKind::Skill | MemberKind::Resource => {}
        }
    }

    /// A template with its prompt, and the prompt with what it names. A template has the tools
    /// of its prompt, so they are written once.
    fn template(&mut self, template: &Template) {
        let connector = self.surface.connector;
        let class = "AgentTemplateAsset";
        let node = self.asset("template", class, &template.prompt, &template.digest);
        let prompt = asset_node(connector, "prompt", &template.prompt);
        self.cat(&node, "usesAsset", &prompt);
        self.cat(&node, "describes", &template.describes);
        self.comment(&node, template.goal.as_deref());
        if let Some(why) = template.blocked {
            self.text(&node, &format!("{CAT}notStartable"), why);
        }
        for (kind, name) in &template.uses {
            let used = asset_node(connector, kind.token(), name);
            self.cat(&prompt, "usesAsset", &used);
        }
    }

    fn prompt_targets(&mut self, node: &str, targets: &[String]) {
        if !targets.is_empty() {
            self.iri(node, RDF_TYPE, &format!("{CORE}PromptCandidate"));
        }
        for target in targets {
            let task = format!("urn:arbora:task:{}", slug(target));
            self.iri(node, &format!("{CORE}systemPromptFor"), &task);
            self.iri(&task, RDF_TYPE, &format!("{CORE}Task"));
            self.text(&task, RDFS_LABEL, target);
            if is_class_name(target) {
                let served = self.class_named(target);
                if !self.surface.refused.contains(&served) {
                    self.iri(&task, &format!("{CP}servesClass"), &served);
                }
            }
        }
    }

    fn class_named(&self, name: &str) -> String {
        let own = self.surface.classes.get(name).cloned();
        own.unwrap_or_else(|| format!("{CORE}{name}"))
    }

    /// The class a declaration names: its own IRI, the pack's class, else the core one.
    fn class_of(&self, name: &str) -> Option<String> {
        if is_absolute(name) {
            return Some(name.to_string());
        }
        is_class_name(name).then(|| self.class_named(name))
    }

    /// One data resource with its schema, fields and key. A source whose records are of no
    /// single class is none, and neither is one of a class that belongs to another connector.
    fn source(&mut self, source: &Value) {
        let Some(id) = scalar(source.get("source_id")) else {
            return;
        };
        let record_type = scalar(source.get("record_type")).unwrap_or_default();
        let mapping = self.surface.declaration.get("schema_mappings");
        let mapping = mapping.and_then(|all| all.get(&record_type));
        let named = mapping.and_then(|mapping| scalar(mapping.get("ontology_class")));
        let served = self.class_of(&named.unwrap_or(record_type));
        let Some(served) = served.filter(|class| !self.surface.refused.contains(class)) else {
            return;
        };
        let digest = digest_of(source);
        let node = self.asset("resource", "DataResource", &id, &digest);
        self.comment(&node, source.get("description").and_then(Value::as_str));
        self.iri(&node, &format!("{CP}servesClass"), &served);
        if self.declares(&served) {
            self.iri(&served, RDF_TYPE, OWL_CLASS);
        }
        for tool in source
            .get("tools")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            self.read_by(tool.as_str().unwrap_or_default(), &node);
        }
        let schema = self.asset("schema", "SchemaAsset", &id, &digest);
        self.cat(&schema, "schemaTable", &node);
        let fields = mapping.and_then(|mapping| mapping.get("fields"));
        self.fields(&node, &id, fields.and_then(Value::as_object));
        if let Some(key) = source.get("key_field").and_then(Value::as_str) {
            self.key(&node, &id, key);
        }
    }

    fn read_by(&mut self, tool: &str, resource: &str) {
        let is_tool = |member: &Member| matches!(member.kind, MemberKind::Tool(_));
        let mut members = self.surface.members.iter();
        if members.any(|member| is_tool(member) && member.name == tool) {
            let node = asset_node(self.surface.connector, "tool", tool);
            self.hop(&node, resource, "operation");
        }
    }

    /// Only a mapped field is a node; a resource with an unmapped one says so.
    fn fields(&mut self, node: &str, id: &str, fields: Option<&serde_json::Map<String, Value>>) {
        for (name, value) in fields.into_iter().flatten() {
            let Some(property) = property_of(value) else {
                self.text(node, &format!("{CAT}flag"), "field_unmapped");
                continue;
            };
            let digest = digest_of(&serde_json::json!([name, value]));
            let field = self.asset("field", "Field", &format!("{id}.{name}"), &digest);
            self.cat(node, "hasField", &field);
            self.text(&field, &format!("{CAT}columnName"), name);
            self.iri(&field, &format!("{CP}servesProperty"), &property);
            self.hop(node, &field, "resource");
        }
    }

    fn key(&mut self, resource: &str, id: &str, key: &str) {
        if key.is_empty() {
            return;
        }
        let name = format!("{id}.{key}");
        let digest = digest_of(&serde_json::json!([id, key]));
        let node = self.asset("key", "KeyAsset", &name, &digest);
        let field = asset_node(self.surface.connector, "field", &name);
        self.text(&node, &format!("{CAT}keyKind"), "primary");
        self.cat(&node, "keyOf", resource);
        self.cat(&node, "keyField", &field);
    }

    fn hop(&mut self, from: &str, to: &str, hop: &str) {
        let edge = lineage_node(hop, from, to);
        self.iri(&edge, RDF_TYPE, &format!("{CAT}LineageEdge"));
        self.cat(&edge, "from", from);
        self.cat(&edge, "to", to);
        self.text(&edge, &format!("{CAT}hop"), hop);
        self.cat(from, "lineageTo", to);
    }

    /// The declared owner of each asset, or the mark that nobody names one.
    fn ownership(&mut self) {
        let owner = self
            .surface
            .declaration
            .get("owner")
            .and_then(Value::as_str);
        let owner = owner.or(self.surface.owner);
        let owner = owner.map(str::trim).filter(|owner| !owner.is_empty());
        for asset in std::mem::take(&mut self.assets) {
            let Some(owner) = owner else {
                self.text(&asset, &format!("{CAT}flag"), OWNER_MISSING_FLAG);
                continue;
            };
            let node = steward_node(&asset);
            let principal = if !names_a_node(owner) {
                // An e-mail address or a secret in it stays out: the owner of this connector,
                // whoever that is. No name encodes to an id with this colon.
                let connector = encode(self.surface.connector);
                format!("urn:arbora:principal:owner-of:{connector}")
            } else if is_absolute(owner) {
                owner.to_string()
            } else {
                format!("urn:arbora:principal:{}", encode(owner))
            };
            self.cat(&asset, "hasOwner", &principal);
            self.iri(&node, RDF_TYPE, &format!("{CAT}StewardshipAssignment"));
            self.cat(&node, "assignedTo", &asset);
            self.cat(&node, "principal", &principal);
            self.cat(&node, "role", &format!("{CAT}owner"));
        }
    }

    /// Whether the pack may say of this class that it is one: its own ontology declares it, and
    /// its namespace is not another connector's nor the engine's.
    fn declares(&self, class: &str) -> bool {
        self.surface.classes.values().any(|own| own == class)
            && !self.surface.refused.contains(class)
            && !is_of_the_engine(class)
    }
}

/// Whether a class is in the engine's own vocabulary, where no connector declares one.
pub fn is_of_the_engine(class: &str) -> bool {
    class
        .strip_prefix(ONTOLOGY_ROOT)
        .is_some_and(|rest| !rest.starts_with("connector/"))
}

fn digest_of(value: &Value) -> String {
    let text = medulla_types_contract::contract::canonical_json_bytes(value);
    medulla_types_contract::contract::Digest256::sha256(&text).to_hex()
}

fn scalar(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn is_absolute(name: &str) -> bool {
    ["http://", "https://", "urn:"]
        .iter()
        .any(|start| name.starts_with(start))
}

fn is_class_name(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_uppercase())
        && name.chars().all(|c| c.is_ascii_alphanumeric())
}

/// The ontology property a field mapping names, or `None` for an unmapped field.
fn property_of(value: &Value) -> Option<String> {
    let name = match value {
        Value::Object(map) => ["property", "predicate", "ontology_property"]
            .iter()
            .find_map(|key| scalar(map.get(*key))),
        other => scalar(Some(other)),
    }?;
    if is_absolute(&name) {
        return Some(name);
    }
    let named = name.starts_with(|first: char| first.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    named.then(|| format!("{CORE}{name}"))
}

fn slug(label: &str) -> String {
    let mut out = String::new();
    for c in label.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() { "task" } else { out }.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PACK: &str = "aa";

    fn tool(name: &str, action: ToolAction) -> Member {
        Member {
            kind: MemberKind::Tool(action),
            name: name.to_string(),
            title: None,
            digest: format!("digest-of-{name}"),
            description: Some("Reads orders. ".repeat(100)),
        }
    }

    fn catalog(members: &[Member], declaration: &Value, refused: &[&str]) -> Vec<Triple> {
        let own = "https://knuckles-team.github.io/ontology/connector/demo#Order";
        let foreign = "https://example.org/orders#Order";
        connector_catalog(&ConnectorSurface {
            connector: "demo",
            pack_digest: PACK,
            owner: None,
            members,
            templates: &[],
            declaration,
            classes: &BTreeMap::from([
                ("Order".to_string(), own.to_string()),
                ("Foreign".to_string(), foreign.to_string()),
            ]),
            refused: &refused.iter().map(|class| (*class).to_string()).collect(),
        })
    }

    fn values(triples: &[Triple], subject: &str, predicate: &str) -> Vec<String> {
        let of = |triple: &&Triple| triple.subject == subject && triple.predicate == predicate;
        let value = |triple: &Triple| match &triple.object {
            Object::Iri(text) | Object::Literal(text) => text.clone(),
            Object::Integer(number) => number.to_string(),
        };
        triples.iter().filter(of).map(value).collect()
    }

    // spec: MEDULLA-TYPED-PACKS-R106.8
    #[test]
    fn the_strictest_statement_counts_and_no_statement_is_a_write() {
        use ToolAction::{Destroy, Read, Write};
        for (read_only, destructive, writes, expected) in [
            (Some(true), Some(false), Some(false), Read),
            (Some(true), None, None, Read),
            (Some(true), Some(false), Some(true), Write),
            (Some(true), Some(true), Some(false), Destroy),
            (Some(false), Some(false), None, Write),
            (None, None, Some(false), Write),
            (None, None, None, Write),
        ] {
            assert_eq!(ToolAction::stated(read_only, destructive, writes), expected);
        }
        // spec: MEDULLA-TYPED-PACKS-R106.10
        assert_eq!(Write.stricter(Some(Read)), Write);
        assert_eq!(Read.stricter(Some(Destroy)), Destroy);
        assert_eq!(Read.stricter(None), Read);
    }

    /// A name that may not be stored is judged as the connector gave it, not as the id encodes it,
    /// and two such resources stay two.
    // spec: MEDULLA-TYPED-PACKS-R106.8
    #[test]
    fn an_address_with_a_secret_reaches_no_node_and_no_label() {
        let resource = |name: &str, title: &str| Member {
            kind: MemberKind::Resource,
            name: name.into(),
            title: Some(title.into()),
            digest: "r".into(),
            description: None,
        };
        let members = [
            resource("https://ann:secret-hidden@host/a", "Orders"),
            resource("https://ann:secret-hidden2@host/a", "Refunds"),
            resource("https://host/b?token=hidden", "https://host/b?token=hidden"),
            resource("file:///hidden/c", "Notes"),
            resource("data://demo/%2Fhome%2Fhidden", "Home"),
        ];
        let triples = catalog(&members, &Value::Null, &[]);
        let document = crate::emit::to_ntriples(&triples);
        assert!(!document.contains("hidden"), "{document}");
        assert!(!document.contains("ann"), "{document}");
        let mut labels = Vec::new();
        for member in &members {
            let title = member.title.as_deref().unwrap();
            let node = asset_node("demo", "mcp-resource", &asset_name(&member.name, title));
            assert!(node.contains(":sha256-"), "{node}");
            labels.extend(values(&triples, &node, RDFS_LABEL));
        }
        let shown = [
            "Orders",
            "Refunds",
            "https://host/b?token=",
            "Notes",
            "Home",
        ];
        assert_eq!(labels, shown);
        let tool = asset_node("demo", "tool", "/home/user/hidden/run");
        assert!(tool.contains(":tool:sha256-"), "{tool}");
        assert!(asset_node("demo", "tool", "list orders").ends_with(":tool:list%20orders"));
    }

    // spec: MEDULLA-TYPED-PACKS-R106.8
    #[test]
    fn every_asset_names_its_connector_its_body_and_its_pack() {
        let members = [
            tool("list orders", ToolAction::Read),
            Member {
                kind: MemberKind::Prompt(vec!["Order".into(), "Triage a case".into()]),
                name: "triage".into(),
                title: None,
                digest: "p".into(),
                description: None,
            },
            Member {
                kind: MemberKind::Skill,
                name: "refund".into(),
                title: None,
                digest: "s".into(),
                description: None,
            },
            Member {
                kind: MemberKind::Resource,
                name: "data://demo/orders".into(),
                title: None,
                digest: "r".into(),
                description: None,
            },
        ];
        let triples = catalog(&members, &Value::Null, &[]);
        for (kind, name, digest) in [
            ("tool", "list orders", "digest-of-list orders"),
            ("prompt", "triage", "p"),
            ("skill", "refund", "s"),
            ("mcp-resource", "data://demo/orders", "r"),
        ] {
            let node = asset_node("demo", kind, name);
            let one = |local: &str| values(&triples, &node, &format!("{CP}{local}"));
            assert_eq!(one("ofConnector"), [connector_node("demo")]);
            assert_eq!(one("digest"), [digest]);
            assert_eq!(one("packVersion"), [""; 0]);
            assert_eq!(
                values(&triples, &node, &format!("{CAT}flag")),
                [OWNER_MISSING_FLAG]
            );
        }
        let version = format!("{CP}packVersion");
        assert_eq!(values(&triples, &connector_node("demo"), &version), [PACK]);
        let shown = values(
            &triples,
            "urn:arbora:asset:demo:tool:list%20orders",
            RDFS_COMMENT,
        );
        assert_eq!(shown[0].chars().count(), COMMENT_CHARS);
        let tasks = values(
            &triples,
            &asset_node("demo", "prompt", "triage"),
            &format!("{CORE}systemPromptFor"),
        );
        assert_eq!(
            tasks,
            ["urn:arbora:task:order", "urn:arbora:task:triage-a-case"]
        );
    }

    fn declaration() -> Value {
        json!({
            "owner": "orders-team",
            "sources": [
                {"source_id": "orders", "record_type": "order", "key_field": "id", "tools": ["list", "gone"]},
                {"source_id": "other", "record_type": "Foreign"},
                {"source_id": "mixed", "record_type": "many kinds"}
            ],
            "schema_mappings": {"order": {"ontology_class": "Order", "fields": {"id": "identifier", "x": "no property"}}}
        })
    }

    // spec: MEDULLA-TYPED-PACKS-R106.8
    #[test]
    fn a_declared_source_has_its_fields_key_reader_and_owner() {
        let members = [tool("list", ToolAction::Read)];
        let triples = catalog(&members, &declaration(), &[]);
        let orders = asset_node("demo", "resource", "orders");
        let field = asset_node("demo", "field", "orders.id");
        let tool = asset_node("demo", "tool", "list");
        assert_eq!(
            values(&triples, &orders, &format!("{CAT}hasField")),
            [field.clone()]
        );
        assert_eq!(
            values(&triples, &orders, &format!("{CAT}flag")),
            ["field_unmapped"]
        );
        assert_eq!(
            values(&triples, &tool, &format!("{CAT}lineageTo")),
            [orders.clone()]
        );
        let key = asset_node("demo", "key", "orders.id");
        assert_eq!(values(&triples, &key, &format!("{CAT}keyField")), [field]);
        let steward = orders.replace("asset:", "steward:");
        assert_eq!(
            values(&triples, &steward, &format!("{CAT}principal")),
            ["urn:arbora:principal:orders-team"]
        );
        for hidden in [
            "ann@vendor.net",
            "mailto:ann@vendor.net",
            "https://ann:secret@host/a",
        ] {
            let mut declared = declaration();
            declared["owner"] = hidden.into();
            let triples = catalog(&members, &declared, &[]);
            assert_eq!(
                values(&triples, &steward, &format!("{CAT}principal")),
                ["urn:arbora:principal:owner-of:demo"]
            );
            assert!(!crate::emit::to_ntriples(&triples).contains("ann"));
        }
        // Records of no single class are no resource, and a tool the pack lacks reads nothing.
        let named = |part: &str| triples.iter().any(|triple| triple.subject.contains(part));
        assert!(!named(":mixed") && !named("gone"));
    }

    // spec: MEDULLA-TYPED-PACKS-R106.8
    #[test]
    fn a_connector_owns_its_nodes_and_no_other() {
        let triples = catalog(&[tool("list", ToolAction::Read)], &declaration(), &[]);
        let shared = [connector_node("demo"), format!("{CP}none")];
        for triple in &triples {
            let node = triple.subject.as_str();
            let expected = !shared.contains(&triple.subject) && !node.starts_with("http");
            assert_eq!(owns_node("demo", node), expected, "{node}");
            assert!(
                !owns_node("dem", node) && !owns_node("demo-api", node),
                "{node}"
            );
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R106.8
    #[test]
    fn a_prompt_names_its_targets_or_its_title_when_it_is_tagged() {
        let named = json!({"_meta": {"team.knuckles/prompt": {"systemPromptFor": ["A", " "], "useCase": "B"}}});
        assert_eq!(prompt_targets(&named), ["A", "B"]);
        let tagged = json!({"name": "n", "meta": {"fastmcp": {"tags": ["system"]}}});
        assert_eq!(prompt_targets(&tagged), ["n"]);
        assert!(prompt_targets(&json!({"name": "n"})).is_empty());
    }

    // spec: MEDULLA-TYPED-PACKS-R106.8
    #[test]
    fn a_pack_declares_only_classes_of_its_own() {
        let own = "https://knuckles-team.github.io/ontology/connector/demo#Order";
        let foreign = "https://example.org/orders#Order";
        let free = catalog(&[], &declaration(), &["https://example.org/other#Thing"]);
        assert_eq!(values(&free, own, RDF_TYPE), [OWL_CLASS]);
        assert_eq!(values(&free, foreign, RDF_TYPE), [OWL_CLASS]);
        let taken = catalog(&[], &declaration(), &["https://example.org/orders#Order"]);
        assert_eq!(values(&taken, own, RDF_TYPE), [OWL_CLASS]);
        assert!(values(&taken, foreign, RDF_TYPE).is_empty());
        let names_it = |all: &[Triple]| all.iter().any(|t| t.object == Object::Iri(foreign.into()));
        assert!(names_it(&free) && !names_it(&taken));
    }

    // spec: MEDULLA-TYPED-PACKS-R106.14
    #[test]
    fn a_template_leads_to_its_prompt_and_the_prompt_to_its_tools() {
        let template = Template {
            prompt: "triage".into(),
            digest: "t".into(),
            describes: "urn:library:template".into(),
            goal: None,
            blocked: Some("no_skill"),
            uses: vec![(AssetKind::Tool, "list orders".into())],
        };
        let triples = connector_catalog(&ConnectorSurface {
            connector: "demo",
            pack_digest: PACK,
            owner: None,
            members: &[],
            templates: std::slice::from_ref(&template),
            declaration: &Value::Null,
            classes: &BTreeMap::new(),
            refused: &BTreeSet::new(),
        });
        let node = asset_node("demo", "template", "triage");
        let prompt = asset_node("demo", "prompt", "triage");
        let tool = asset_node("demo", "tool", "list orders");
        let of = |node: &str, local: &str| values(&triples, node, &format!("{CAT}{local}"));
        assert_eq!(
            values(&triples, &node, RDF_TYPE),
            [format!("{CAT}AgentTemplateAsset"), format!("{CAT}Asset")]
        );
        assert_eq!(of(&node, "usesAsset"), [prompt.clone()]);
        assert_eq!(of(&prompt, "usesAsset"), [tool]);
        assert_eq!(of(&node, "describes"), ["urn:library:template"]);
        assert_eq!(of(&node, "notStartable"), ["no_skill"]);
        assert!(owns_node("demo", &node));
    }

    // spec: MEDULLA-TYPED-PACKS-R106.8
    #[test]
    fn a_prompt_may_name_its_targets_beside_its_metadata() {
        assert_eq!(
            prompt_targets(&json!({"systemPromptFor": "Order"})),
            ["Order"]
        );
    }
}
