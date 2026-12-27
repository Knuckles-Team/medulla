//! A dataset graph read from the store in parts (MEDULLA-FEDERATED-QUERY-R768.5).
//!
//! The view of a reader is a copy of the graph with the rows removed that the reader does not
//! see. [`StoredSource`] makes the same view of one part of the graph at a time: it reads the rows
//! of the part and every row that a rule may ask about them, and gives them to the filter that
//! makes the whole view. There is no second set of rules. All rows come from one read of the store.
//!
//! One thing that the rules ask for is in memory alone: which nodes are schema now. It is taken
//! once, when the serving graph has the version of the read.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex};

use medulla_graph_core::graph::{GraphCore, GraphView};
use medulla_rdf::sparql::{merge_into, PartSink, RowSource};
use medulla_store::stored_graph::{StoredGraph, StoredNode, StoredPair};
use medulla_types_contract::contract::ServerErrorCode;

/// About how many bytes of rows one part has.
const PART_BYTES: usize = 4 << 20;
/// How many nodes of a graph in memory one part has.
const PART_NODES: usize = 8_192;

/// Who reads, and the one filter of what the reader sees.
#[derive(Clone)]
pub(super) struct Reader {
    #[cfg(feature = "security")]
    pub(super) caller: String,
    #[cfg(feature = "security")]
    pub(super) rls: Arc<medulla_isolation::isolation::IsolationLayer>,
    #[cfg(feature = "security")]
    pub(super) authority: Option<medulla_server_api_knob_config::carrier::GraphReadAuthority>,
}

impl Reader {
    /// The filter that makes the view of this reader.
    fn narrow(&self, view: &mut GraphView) {
        #[cfg(feature = "security")]
        super::sparql::rls_filter(&self.rls, self.authority.as_ref(), &self.caller, view);
        #[cfg(not(feature = "security"))]
        let _ = view;
    }

    /// The view of `core` for this reader, with the version it stands for.
    pub(super) fn view_of(&self, core: &Arc<GraphCore>) -> (Arc<GraphView>, u64) {
        super::sparql::versioned_view(
            core,
            #[cfg(feature = "security")]
            &self.caller,
            #[cfg(feature = "security")]
            &self.rls,
            #[cfg(feature = "security")]
            self.authority.as_ref(),
        )
    }

    /// Whether the view of `core` for this reader is kept.
    fn has_view_of(&self, core: &GraphCore) -> bool {
        #[cfg(feature = "security")]
        return core
            .cached_filtered_view(&self.rights(), core.version())
            .is_some();
        #[cfg(not(feature = "security"))]
        {
            let _ = core;
            false
        }
    }

    /// Who the places of store reads count for: the person, also when an agent asks for him.
    fn person(&self) -> String {
        #[cfg(feature = "security")]
        return self
            .authority
            .as_ref()
            .map_or(&self.caller, |authority| authority.principal())
            .clone();
        #[cfg(not(feature = "security"))]
        String::new()
    }

    /// The reader with the tenants it reaches as the rows say now.
    fn reaching_anew(&self) -> Self {
        Self {
            #[cfg(feature = "security")]
            authority: self.authority.as_ref().map(|of| of.reaching_anew()),
            ..self.clone()
        }
    }

    /// Everything the rules decide by that is not a row of the graph.
    pub(super) fn rights(&self) -> String {
        #[cfg(feature = "security")]
        return super::sparql::read_view_key(&self.rls, self.authority.as_ref(), &self.caller);
        #[cfg(not(feature = "security"))]
        String::new()
    }
}

/// The rows of a graph that a rule may ask about any other row: the members of the source groups,
/// the tree of the tenants and the stewards of the assets.
type RightRows = Arc<Vec<StoredNode>>;

/// The right rows of the graphs read last, each with the version it stands for.
static RIGHT_ROWS: Mutex<Vec<(String, u64, RightRows)>> = Mutex::new(Vec::new());
const RIGHT_ROWS_KEPT: usize = 8;

/// Whether other rows may be judged by this one. Such a row only ever GRANTS: a rule that finds
/// none of them hides more. A rule that hides because of another row must not rest on this
/// search; its row has to be put beside each part by [`StoredSource::seen`].
fn holds_rights(id: &str, row: &[u8]) -> bool {
    use medulla_catalog_source_types::stewardship::ASSIGNMENT_LABEL;
    use medulla_row_guards::authority_guard::TENANT_PARENT_LABEL;
    id.starts_with(medulla_graph_core::rls::SOURCE_GROUP_NODE_PREFIX)
        || [ASSIGNMENT_LABEL, TENANT_PARENT_LABEL]
            .iter()
            .any(|label| memchr::memmem::find(row, label.as_bytes()).is_some())
}

/// One graph of a dataset in the store.
struct Stored<'r> {
    rows: &'r dyn StoredGraph,
    rights: RightRows,
    schema: BTreeSet<String>,
}

/// Where the rows of one graph of the dataset are.
enum Place<'r> {
    Stored(Stored<'r>),
    /// The view of the reader, which is in memory already.
    View(Arc<GraphView>),
}

/// See the module documentation. The graphs are joined as `merge_views` joins their views.
pub(super) struct StoredSource<'r> {
    places: Vec<Place<'r>>,
    reader: Reader,
    /// The rights the read began with.
    rights: String,
    /// The first millisecond at which time alone would hide a row that was shown.
    until_ms: Cell<Option<u64>>,
    rows: u64,
    /// About how many bytes of rows one part has.
    part_bytes: usize,
}

/// A graph of the dataset before it is read.
enum Wanted<'r> {
    /// The rows in one read of the store, its right rows, the nodes that are schema at the
    /// version of the read, and about how many rows there are.
    Stored(&'r dyn StoredGraph, RightRows, BTreeSet<String>, u64),
    View(Arc<GraphView>),
}

/// A graph that a query reads.
#[derive(Clone)]
pub(super) struct Asked {
    pub(super) name: String,
    /// The version of the graph when it was asked for; that of its view when it has one.
    pub(super) version: u64,
    /// What the view takes from the budget of the read.
    cost: u64,
    /// Whether the view is not there and does not fit the budget of the read.
    over: bool,
    /// The serving graph; `None` for a view that stands for no graph.
    core: Option<Arc<GraphCore>>,
    /// `None` for a graph that is read from the store.
    view: Option<Arc<GraphView>>,
}

impl Asked {
    /// A view that stands for no graph of the server.
    pub(super) fn of_view(view: Arc<GraphView>) -> Self {
        Self {
            name: String::new(),
            version: 0,
            cost: 0,
            over: false,
            core: None,
            view: Some(view),
        }
    }

    /// What the view took from the budget of the read.
    pub(super) fn taken(&self) -> u64 {
        if self.over {
            0
        } else {
            self.cost
        }
    }

    pub(super) fn stored(&self) -> bool {
        self.view.is_none()
    }

    /// The view of the reader, made now for a graph that has none yet.
    pub(super) fn into_view(self, reader: &Reader) -> (Arc<GraphView>, u64) {
        match (self.view, self.core) {
            (Some(view), _) => (view, self.version),
            (None, Some(core)) => reader.view_of(&core),
            (None, None) => (Arc::default(), self.version),
        }
    }

    /// Whether the graph is still at the version it was asked for.
    fn unmoved(&self) -> bool {
        let core = self.core.as_ref();
        core.is_none_or(|core| core.version() == self.version)
    }
}

/// About how many bytes the view of a graph takes for each node and for each edge, with the index
/// of its statements.
const VIEW_NODE_BYTES: u64 = 1_200;
const VIEW_EDGE_BYTES: u64 = 800;

/// Decides for each graph of a query whether its view or the store is read: the view when it is
/// there already or when it fits what is left of the budget of the read.
pub(super) struct Choice {
    left: u64,
    /// `None` when there is no store to read.
    persistence: Option<Persistence>,
    /// Whether the query needs the view of every graph, whatever its size.
    views_only: bool,
}

/// The store of the server.
pub(super) type Persistence = Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>;

impl Choice {
    pub(super) fn new(left: u64, persistence: Option<Persistence>, views_only: bool) -> Self {
        Self {
            left,
            persistence,
            views_only,
        }
    }

    /// The graphs for `reader`, with the views of those that are not read from the store.
    pub(super) async fn of(
        mut self,
        req_id: u64,
        graphs: Vec<(String, Arc<GraphCore>)>,
        reader: &Reader,
    ) -> Result<Vec<Asked>, medulla_protocol_types_result_contract::support_04::Response> {
        let mut asked: Vec<Asked> = graphs
            .into_iter()
            .map(|(name, core)| Asked {
                name,
                version: core.version(),
                cost: self.cost(&core, reader),
                over: false,
                core: Some(core),
                view: None,
            })
            .collect();
        let (mut at, mut cores) = (Vec::new(), Vec::new());
        for (index, graph) in asked.iter_mut().enumerate() {
            graph.over = graph.cost > self.left && self.persistence.is_some();
            if graph.over {
                // The estimate counts rows the reader may not see, so no answer names it.
                tracing::debug!(
                    bytes = graph.cost,
                    left = self.left,
                    "a view is over the budget"
                );
                if !self.views_only {
                    continue;
                }
            } else {
                self.left = self.left.saturating_sub(graph.cost);
            }
            at.push(index);
            cores.extend(graph.core.clone());
        }
        let views = super::sparql::views_of_reader(req_id, cores, reader).await?;
        for (index, (view, version)) in at.into_iter().zip(views) {
            (asked[index].view, asked[index].version) = (Some(view), version);
        }
        Ok(asked)
    }

    fn cost(&self, core: &GraphCore, reader: &Reader) -> u64 {
        if reader.has_view_of(core) {
            return 0;
        }
        let (nodes, edges) = (core.node_count() as u64, core.edge_count() as u64);
        nodes * VIEW_NODE_BYTES + edges * VIEW_EDGE_BYTES
    }
}

/// The graphs of one query, and where they are read.
pub(super) struct Sources {
    pub(super) default: Vec<Asked>,
    pub(super) named: Vec<(String, Asked)>,
    pub(super) joined: Arc<medulla_server_api::joined_views::JoinedViews>,
    pub(super) persistence: Option<Persistence>,
    /// Whether every graph has to be read at one state of all of them.
    pub(super) together: bool,
}

/// Where a query over `graphs` reads, and why.
pub(super) fn read_from<'g>(
    graphs: impl Iterator<Item = &'g Asked>,
) -> medulla_query_types::rdf_report::SparqlReadFrom {
    use medulla_query_types::rdf_report::{SparqlReadFrom, SparqlReadSource};
    let budget = medulla_server_api_knob_config::knob_config::sparql_read_max_bytes();
    // No count, no size and no name: they would tell of rows the reader may not see.
    let (source, reason) = match graphs.into_iter().any(|graph| graph.over) {
        false => (
            SparqlReadSource::View,
            format!("the views are kept or fit sparql.read_max_bytes ({budget} bytes)"),
        ),
        true => (
            SparqlReadSource::Store,
            format!("a view is over the budget, sparql.read_max_bytes ({budget} bytes)"),
        ),
    };
    SparqlReadFrom { source, reason }
}

/// The default graph and the named graphs, as the evaluator reads them.
pub(super) type Read<'w, T> =
    &'w mut dyn FnMut(&dyn RowSource, Vec<(String, &dyn RowSource)>) -> Result<T, String>;

/// An answer, with the time it may be kept until when it may be kept at all.
pub(super) struct Answer<T> {
    pub(super) answer: T,
    /// The version of the first graph.
    pub(super) version: u64,
    /// `None` when an answer must not be kept; otherwise the first millisecond it is not true.
    pub(super) keep: Option<Option<u64>>,
}

/// How often a read of the store is opened again when the serving graph has another version. With
/// the pauses between them this is about half a minute: a large import that was just committed is
/// taken into memory in that time.
const OPENINGS: u32 = 20;

/// How long a query waits for a place among those that read the store.
const STORE_READ_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// The places of the queries that read the store. Each such query has a blocking thread and holds
/// a state of the store open, whose pages can not be used again until it ends. One person has at
/// most half of the places.
struct StorePlaces {
    all: Arc<tokio::sync::Semaphore>,
    each: usize,
    wait: std::time::Duration,
    persons: Mutex<std::collections::HashMap<String, Arc<tokio::sync::Semaphore>>>,
}

/// A place among the queries that read the store, held until the thread of the query ends.
pub(super) type StorePlace = [tokio::sync::OwnedSemaphorePermit; 2];

impl StorePlaces {
    fn new(places: usize, wait: std::time::Duration) -> Self {
        Self {
            all: Arc::new(tokio::sync::Semaphore::new(places)),
            each: (places / 2).max(1),
            wait,
            persons: Mutex::default(),
        }
    }

    /// Wait for a place of `person`, without a thread. A person who has all of his own does not
    /// wait among the others.
    async fn take(&self, person: String) -> Result<StorePlace, String> {
        use medulla_kernel::lock_recovery::LockRecovery as _;
        let own = {
            let mut persons = self.persons.lock_or_panic("the places of store reads");
            persons.retain(|_, places| Arc::strong_count(places) > 1);
            let places = persons
                .entry(person)
                .or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(self.each)));
            Arc::clone(places)
        };
        let places = async {
            let own = own.acquire_owned().await?;
            Ok::<_, tokio::sync::AcquireError>([own, Arc::clone(&self.all).acquire_owned().await?])
        };
        match tokio::time::timeout(self.wait, places).await {
            Ok(Ok(place)) => Ok(place),
            _ => Err(format!(
                "{}: the places for queries on graphs over sparql.read_max_bytes are taken \
                 (setting sparql.store_reads, half of them for one person); try again",
                ServerErrorCode::Busy
            )),
        }
    }
}

impl Sources {
    /// Wait for a place when a graph is read from the store.
    pub(super) async fn place(&self, reader: &Reader) -> Result<Option<StorePlace>, String> {
        static PLACES: std::sync::LazyLock<StorePlaces> = std::sync::LazyLock::new(|| {
            StorePlaces::new(
                medulla_server_api_knob_config::knob_config::sparql_store_reads(),
                STORE_READ_WAIT,
            )
        });
        let named = self.named.iter().map(|(_, graph)| graph);
        if self.persistence.is_none() || !self.default.iter().chain(named).any(Asked::stored) {
            return Ok(None);
        }
        PLACES.take(reader.person()).await.map(Some)
    }

    /// Evaluate `read` over the graphs. It blocks.
    pub(super) fn read<T>(self, reader: &Reader, read: Read<'_, T>) -> Result<Answer<T>, String> {
        let graphs = || {
            self.default
                .iter()
                .chain(self.named.iter().map(|(_, of)| of))
        };
        let mut names: Vec<String> = graphs()
            .filter(|graph| graph.stored())
            .map(|graph| graph.name.clone())
            .collect();
        names.sort_unstable();
        names.dedup();
        let persistence = match &self.persistence {
            Some(persistence) if !names.is_empty() => Arc::clone(persistence),
            _ => return self.read_views(reader, read),
        };
        for opening in 0..OPENINGS {
            end_if_cancelled()?;
            if self.together && graphs().any(|graph| !graph.stored() && !graph.unmoved()) {
                return Err(unstable());
            }
            let mut answer = None;
            let there = with_reads(&*persistence, &names, Vec::new(), &mut |reads| {
                answer = self.read_stored(reader, &names, reads, read)?;
                Ok(())
            })?;
            if !there {
                // The store does not have the graph, so there is only the view of it.
                return self.read_views(reader, read);
            }
            if let Some(answer) = answer {
                return Ok(answer);
            }
            let pause = 10_u64 << opening.min(8);
            std::thread::sleep(std::time::Duration::from_millis(pause.min(2_000)));
        }
        Err(unavailable())
    }

    /// Evaluate over views alone, as they are and for the graphs that have none yet.
    fn read_views<T>(self, reader: &Reader, read: Read<'_, T>) -> Result<Answer<T>, String> {
        let mut version = None;
        let default = self.default.into_iter().map(|graph| {
            let (view, at) = graph.into_view(reader);
            version.get_or_insert(at);
            view
        });
        let default: Vec<Arc<GraphView>> = default.collect();
        let until_ms = default.iter().filter_map(|view| view.kept_until_ms).min();
        let named: Vec<(String, Arc<GraphView>)> = self
            .named
            .into_iter()
            .map(|(name, graph)| (name, graph.into_view(reader).0))
            .collect();
        let default = self.joined.of(default);
        let named = named.iter().map(|(name, view)| {
            let view: &dyn RowSource = &**view;
            (name.clone(), view)
        });
        Ok(Answer {
            answer: read(&*default, named.collect())?,
            version: version.unwrap_or_default(),
            keep: Some(until_ms),
        })
    }

    /// Evaluate over the open reads of the store; `None` when a serving graph has another version
    /// than its read.
    fn read_stored<T>(
        &self,
        reader: &Reader,
        names: &[String],
        reads: &[&dyn StoredGraph],
        read: Read<'_, T>,
    ) -> Result<Option<Answer<T>>, String> {
        let read_of = |graph: &Asked| {
            let at = names.binary_search(&graph.name).ok()?;
            reads.get(at).copied()
        };
        let graphs = || {
            self.default
                .iter()
                .chain(self.named.iter().map(|(_, of)| of))
        };
        // Before and after what is taken from memory: a version only grows, so between two equal
        // looks every graph had the version of its read.
        let as_read = || {
            graphs().all(
                |graph| match (graph.stored(), read_of(graph), &graph.core) {
                    (true, Some(stored), Some(core)) => core.version() == stored.version(),
                    (true, ..) => false,
                    (false, ..) => !self.together || graph.unmoved(),
                },
            )
        };
        if !as_read() {
            return Ok(None);
        }
        let reader = reader.reaching_anew();
        let wanted = |graphs: &[&Asked]| -> Result<Vec<Wanted<'_>>, String> {
            let mut wanted = Vec::new();
            for run in graphs.chunk_by(|one, next| !one.stored() && !next.stored()) {
                let views: Vec<_> = run.iter().filter_map(|graph| graph.view.clone()).collect();
                if !views.is_empty() {
                    wanted.push(Wanted::View(self.joined.of(views)));
                }
                for graph in run.iter().filter(|graph| graph.stored()) {
                    if let (Some(stored), Some(core)) = (read_of(graph), &graph.core) {
                        let rows = (core.node_count() + core.edge_count()) as u64;
                        let schema = core.schema_node_ids();
                        let rights = right_rows(&graph.name, stored, || right_ids(core))?;
                        wanted.push(Wanted::Stored(stored, rights, schema, rows));
                    }
                }
            }
            Ok(wanted)
        };
        let default = wanted(&self.default.iter().collect::<Vec<_>>())?;
        let named = self.named.iter();
        let named: Vec<_> = named
            .map(|(name, graph)| Ok((name.clone(), wanted(&[graph])?)))
            .collect::<Result<_, String>>()?;
        if !as_read() {
            return Ok(None);
        }
        let default = StoredSource::open(default, reader.clone())?;
        let named = named
            .into_iter()
            .map(|(name, wanted)| Ok((name, StoredSource::open(wanted, reader.clone())?)))
            .collect::<Result<Vec<_>, String>>()?;
        let sources = named.iter().map(|(name, source)| {
            let source: &dyn RowSource = source;
            (name.clone(), source)
        });
        let answer = read(&default, sources.collect())?;
        let all = || std::iter::once(&default).chain(named.iter().map(|(_, source)| source));
        if !all().all(StoredSource::held_still) {
            return Err(unavailable());
        }
        let as_asked = |graph: &Asked| {
            !graph.stored() || read_of(graph).is_some_and(|read| read.version() == graph.version)
        };
        Ok(Some(Answer {
            answer,
            version: self.default.first().map_or(0, |graph| graph.version),
            keep: graphs()
                .all(as_asked)
                .then(|| all().filter_map(|source| source.until_ms.get()).min()),
        }))
    }
}

/// Open one read of the store for each of `names` and hand all of them to `work`; whether the
/// store has every graph.
fn with_reads(
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    names: &[String],
    open: Vec<&dyn StoredGraph>,
    work: &mut dyn FnMut(&[&dyn StoredGraph]) -> Result<(), String>,
) -> Result<bool, String> {
    let Some((name, rest)) = names.split_first() else {
        return work(&open).map(|()| true);
    };
    let mut there = false;
    let name = medulla_kernel::persist::sanitize(name);
    let found = persistence.with_stored_graph_blocking(&name, &mut |stored| {
        let mut open: Vec<&dyn StoredGraph> = open.iter().map(|read| &**read).collect();
        open.push(stored);
        there = with_reads(persistence, rest, open, work)?;
        Ok(())
    })?;
    Ok(found && there)
}

fn unstable() -> String {
    format!(
        "{}: the graphs of the dataset kept committing while they were read; retry",
        ServerErrorCode::SparqlDatasetSnapshotUnstable
    )
}

/// The refusal of a read whose rows or rights did not hold still. Nothing was answered.
pub(super) fn unavailable() -> String {
    format!(
        "{}: the graph or the rights of the reader changed during the read; try again",
        ServerErrorCode::SnapshotUnavailable
    )
}

/// The read runs on a thread of its own, where the request is known by its probe alone.
fn end_if_cancelled() -> Result<(), String> {
    match medulla_semantic_index::interrupt::requested() {
        true => Err(medulla_server_api::request_scope::CANCELLED.to_string()),
        false => Ok(()),
    }
}

impl<'r> StoredSource<'r> {
    /// The source over `graphs` for `reader`.
    fn open(graphs: Vec<Wanted<'r>>, reader: Reader) -> Result<Self, String> {
        let (mut places, mut rows, mut until_ms) = (Vec::new(), 0, None::<u64>);
        for graph in graphs {
            places.push(match graph {
                Wanted::View(view) => {
                    rows += RowSource::rows(&*view);
                    until_ms = [until_ms, view.kept_until_ms].into_iter().flatten().min();
                    Place::View(view)
                }
                Wanted::Stored(stored, rights, schema, count) => {
                    rows += count;
                    Place::Stored(Stored {
                        rows: stored,
                        rights,
                        schema,
                    })
                }
            });
        }
        Ok(Self {
            places,
            rights: reader.rights(),
            reader,
            until_ms: Cell::new(until_ms),
            rows,
            part_bytes: PART_BYTES,
        })
    }

    /// Whether every row was judged by the same rights: they have not changed since the read was
    /// opened, and no right has ended with time.
    fn held_still(&self) -> bool {
        let now = medulla_isolation::isolation::access_clock_ms();
        self.until_ms.get().is_none_or(|until| now < until) && self.reader.rights() == self.rights
    }

    /// What the reader sees of `nodes` and `pairs`, rows of the graph `stored`.
    fn seen(
        &self,
        stored: &Stored<'_>,
        nodes: Vec<StoredNode>,
        pairs: Vec<StoredPair>,
    ) -> Result<GraphView, String> {
        end_if_cancelled()?;
        let mut view = GraphView::default();
        let mut own: BTreeSet<String> = BTreeSet::new();
        // The rows that are asked about: the ends of the edges and the records behind them.
        let mut asked: BTreeSet<String> = BTreeSet::new();
        for (id, row) in nodes {
            own.insert(id.clone());
            add_row(&mut view, id, Arc::new(row));
        }
        for (source, target, rows) in pairs {
            for row in &rows {
                asked.extend(
                    medulla_isolation::isolation::principal_rows::record_of_edge(
                        &source, &target, row,
                    ),
                );
            }
            asked.extend([source.clone(), target.clone()]);
            let rows = rows.into_iter().map(Arc::new).collect();
            view.edge_properties.insert((source, target), rows);
        }
        for (id, row) in stored.rights.iter() {
            if !view.node_properties.contains_key(id) {
                add_row(&mut view, id.clone(), Arc::new(row.clone()));
            }
        }
        // A text piece is shown with its document, which may be a piece itself.
        let document = |row: &[u8]| {
            medulla_graph_core::row_markings::piece_of(row)
                .and_then(|piece| piece.document_id().map(str::to_string))
        };
        asked.extend(
            view.node_properties
                .values()
                .filter_map(|row| document(row)),
        );
        while let Some(id) = asked.pop_first() {
            if view.node_properties.contains_key(&id) {
                continue;
            }
            if let Some(row) = stored.rows.node(&id)? {
                asked.extend(document(&row).filter(|next| *next != id));
                add_row(&mut view, id, Arc::new(row));
            }
        }
        let schema = view.node_properties.keys();
        view.schema_node_ids = schema
            .filter(|id| stored.schema.contains(*id))
            .cloned()
            .collect();
        #[cfg(test)]
        medulla_graph_core::graph::rows_beside::watch(&view);
        self.reader.narrow(&mut view);
        view.node_properties.retain(|id, _| own.contains(id));
        let ends = [self.until_ms.get(), view.kept_until_ms];
        self.until_ms.set(ends.into_iter().flatten().min());
        Ok(view)
    }

    /// The rows of `place` for the same nodes and pairs as `part`.
    fn beside(&self, place: &Place<'_>, part: &GraphView) -> Result<GraphView, String> {
        match place {
            Place::View(view) => {
                let mut found = GraphView::default();
                for id in part.node_properties.keys() {
                    if let Some(row) = view.node_properties.get(id) {
                        found.node_properties.insert(id.clone(), Arc::clone(row));
                    }
                }
                for pair in part.edge_properties.keys() {
                    if let Some(rows) = view.edge_properties.get(pair) {
                        found.edge_properties.insert(pair.clone(), rows.clone());
                    }
                }
                Ok(found)
            }
            Place::Stored(stored) => {
                let (mut nodes, mut pairs) = (Vec::new(), Vec::new());
                for id in part.node_properties.keys().collect::<BTreeSet<_>>() {
                    if let Some(row) = stored.rows.node(id)? {
                        nodes.push((id.clone(), row));
                    }
                }
                for (source, target) in part.edge_properties.keys().collect::<BTreeSet<_>>() {
                    let rows = stored.rows.pair(source, target)?;
                    if !rows.is_empty() {
                        pairs.push((source.clone(), target.clone(), rows));
                    }
                }
                self.seen(stored, nodes, pairs)
            }
        }
    }

    /// Hand over a part of the graph at `at` as the joined graph has it: a row that an earlier
    /// graph has came with that one, and the later ones add what they state.
    fn hand_over(
        &self,
        at: usize,
        mut part: GraphView,
        take: PartSink<'_>,
    ) -> Result<ControlFlow<()>, String> {
        for earlier in &self.places[..at] {
            let known = self.beside(earlier, &part)?;
            part.node_properties
                .retain(|id, _| !known.node_properties.contains_key(id));
            part.edge_properties
                .retain(|pair, _| !known.edge_properties.contains_key(pair));
        }
        for later in &self.places[at + 1..] {
            let more = self.beside(later, &part)?;
            merge_into(&mut part, &more);
        }
        if part.node_properties.is_empty() && part.edge_properties.is_empty() {
            return Ok(ControlFlow::Continue(()));
        }
        Ok(take(&part))
    }

    /// All parts of the graph at `at`, or those with the rows of `nodes`.
    fn parts_of(
        &self,
        at: usize,
        nodes: Option<&[String]>,
        take: PartSink<'_>,
    ) -> Result<ControlFlow<()>, String> {
        let stored = match &self.places[at] {
            Place::View(view) => return self.parts_of_view(at, view, nodes, take),
            Place::Stored(stored) => stored,
        };
        if let Some(nodes) = nodes {
            let mut found = Vec::new();
            for id in nodes {
                found.extend(stored.rows.node(id)?.map(|row| (id.clone(), row)));
            }
            let part = self.seen(stored, found, Vec::new())?;
            if self.hand_over(at, part, take)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        } else {
            let mut from: Option<String> = None;
            loop {
                let after = from.as_deref().unwrap_or("");
                let run = stored.rows.nodes(after, from.is_some(), self.part_bytes)?;
                from = run.rows.last().map(|(id, _)| id.clone());
                let part = self.seen(stored, run.rows, Vec::new())?;
                if self.hand_over(at, part, take)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                if !run.more {
                    break;
                }
            }
        }
        let whole = [String::new()];
        for start in nodes.unwrap_or(&whole) {
            let (mut from, mut after) = (start.clone(), None);
            loop {
                let only = nodes.is_some();
                let run = stored
                    .rows
                    .edges(&from, after.as_deref(), only, self.part_bytes)?;
                if let Some((source, target, _)) = run.rows.last() {
                    (from, after) = (source.clone(), Some(target.clone()));
                }
                let part = self.seen(stored, Vec::new(), run.rows)?;
                if self.hand_over(at, part, take)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                if !run.more {
                    break;
                }
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    fn parts_of_view(
        &self,
        at: usize,
        view: &GraphView,
        nodes: Option<&[String]>,
        take: PartSink<'_>,
    ) -> Result<ControlFlow<()>, String> {
        let wanted = |id: &String| nodes.is_none_or(|nodes| nodes.contains(id));
        let rows: Vec<_> = view
            .node_properties
            .iter()
            .filter(|(id, _)| wanted(id))
            .collect();
        let pairs: Vec<_> = view
            .edge_properties
            .iter()
            .filter(|((source, _), _)| wanted(source))
            .collect();
        for rows in rows.chunks(PART_NODES) {
            end_if_cancelled()?;
            let mut part = GraphView::default();
            let rows = rows
                .iter()
                .map(|(id, row)| ((*id).clone(), Arc::clone(row)));
            part.node_properties.extend(rows);
            if self.hand_over(at, part, take)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        for pairs in pairs.chunks(PART_NODES) {
            end_if_cancelled()?;
            let mut part = GraphView::default();
            let pairs = pairs
                .iter()
                .map(|(pair, rows)| ((*pair).clone(), (*rows).clone()));
            part.edge_properties.extend(pairs);
            if self.hand_over(at, part, take)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        Ok(ControlFlow::Continue(()))
    }
}

impl RowSource for StoredSource<'_> {
    fn each(&self, nodes: Option<&[String]>, take: PartSink<'_>) -> Result<(), String> {
        for at in 0..self.places.len() {
            if self.parts_of(at, nodes, take)?.is_break() {
                break;
            }
        }
        Ok(())
    }

    fn rows(&self) -> u64 {
        self.rows
    }
}

fn add_row(view: &mut GraphView, id: String, row: Arc<Vec<u8>>) {
    let index = view.graph.add_node(id.clone());
    view.node_map.insert(id.clone(), index);
    view.node_properties.insert(id, row);
}

/// The ids of the right rows of the serving graph, found in memory and not by a scan of the
/// store; `None` when it does not hold every row itself. The caller holds the versions of the
/// graph and of its read against each other, before and after.
fn right_ids(core: &GraphCore) -> Option<Vec<String>> {
    // A row that was put out of memory is not there at all; there is no part of a row.
    let held = || core.node_properties.len() == core.node_count();
    if !held() {
        return None;
    }
    let mut ids: Vec<String> = core
        .node_properties
        .iter()
        .filter(|row| holds_rights(row.key(), row.value()))
        .map(|row| row.key().clone())
        .collect();
    ids.sort_unstable();
    held().then_some(ids)
}

/// The right rows of `stored`, kept for the version it has. `ids` names them; without it the
/// graph is searched.
fn right_rows(
    name: &str,
    stored: &dyn StoredGraph,
    ids: impl FnOnce() -> Option<Vec<String>>,
) -> Result<RightRows, String> {
    use medulla_kernel::lock_recovery::LockRecovery as _;
    let key = format!("{name}\0{}", stored.incarnation());
    let kept = |rows: &Vec<(String, u64, RightRows)>| {
        rows.iter()
            .position(|(of, version, _)| *of == key && *version == stored.version())
    };
    {
        let mut known = RIGHT_ROWS.lock_or_panic("the right rows of graphs");
        if let Some(at) = kept(&known) {
            let found = known.remove(at);
            let rows = Arc::clone(&found.2);
            known.push(found);
            return Ok(rows);
        }
    }
    let (mut from, mut found) = (None::<String>, Vec::new());
    let named = ids();
    for id in named.iter().flatten() {
        found.extend(stored.node(id)?.map(|row| (id.clone(), row)));
    }
    while named.is_none() {
        end_if_cancelled()?;
        let after = from.as_deref().unwrap_or("");
        let run = stored.nodes(after, from.is_some(), PART_BYTES)?;
        from = run.rows.last().map(|(id, _)| id.clone());
        found.extend(
            run.rows
                .into_iter()
                .filter(|(id, row)| holds_rights(id, row)),
        );
        if !run.more {
            break;
        }
    }
    let rows = Arc::new(found);
    let mut known = RIGHT_ROWS.lock_or_panic("the right rows of graphs");
    known.retain(|(of, _, _)| *of != key);
    if known.len() >= RIGHT_ROWS_KEPT {
        known.remove(0);
    }
    known.push((key, stored.version(), Arc::clone(&rows)));
    Ok(rows)
}

#[cfg(all(test, feature = "security"))]
#[path = "stored_source_tests.rs"]
mod tests;
