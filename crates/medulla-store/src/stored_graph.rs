//! One graph as one read of a store has it (MEDULLA-FEDERATED-QUERY-R768.5).

/// Rows in the order of their keys, and whether the graph has more of them behind the last one.
pub struct Run<R> {
    /// The rows.
    pub rows: Vec<R>,
    /// Whether the graph has more rows behind the last one.
    pub more: bool,
}

/// One node: its id and its content.
pub type StoredNode = (String, Vec<u8>);

/// The edges between two nodes: the source, the target and the content of each.
pub type StoredPair = (String, String, Vec<Vec<u8>>);

/// The rows of one graph at one version. The store can not reuse the space of a removed row while
/// an older read is open, so its holder ends it.
pub trait StoredGraph {
    /// The version of the graph every row belongs to.
    fn version(&self) -> u64;

    /// The incarnation of the graph: another one after it was deleted and made again.
    fn incarnation(&self) -> &str;

    /// The content of the node `id`.
    fn node(&self, id: &str) -> Result<Option<Vec<u8>>, String>;

    /// The content of every edge from `source` to `target`.
    fn pair(&self, source: &str, target: &str) -> Result<Vec<Vec<u8>>, String>;

    /// The nodes from `from` on, or behind it when `behind`, until `bytes` bytes are read.
    fn nodes(&self, from: &str, behind: bool, bytes: usize) -> Result<Run<StoredNode>, String>;

    /// The edges behind the pair of `from` and `after`, or from the first one of the node `from`
    /// on, until `bytes` bytes are read. The edges of one pair stay together. With `only`, the
    /// edges that leave the node `from` and no others.
    fn edges(
        &self,
        from: &str,
        after: Option<&str>,
        only: bool,
        bytes: usize,
    ) -> Result<Run<StoredPair>, String>;
}
