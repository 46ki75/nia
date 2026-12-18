//! Client-independent traversal of the Notion block children endpoint.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet, VecDeque},
    fmt,
    ops::Range,
};

use crate::{ChildBlock, wire};

/// One [list block children](https://developers.notion.com/reference/get-block-children)
/// response. Deserialize the response body directly into this type. If present,
/// `object` and `type` must be `"list"` and `"block"` respectively.
#[derive(Clone, PartialEq)]
pub struct ChildrenPage {
    /// Children in the order returned by Notion, including partial responses.
    pub results: Vec<ChildBlock>,
    /// Whether another page of this parent's children is available.
    pub has_more: bool,
    /// Opaque cursor to pass as `start_cursor` when `has_more` is true.
    pub next_cursor: Option<String>,
}

#[derive(serde::Deserialize)]
struct PageFields {
    #[serde(default, deserialize_with = "page_tag")]
    object: Option<String>,
    #[serde(rename = "type", default, deserialize_with = "page_tag")]
    kind: Option<String>,
    results: Vec<ChildBlock>,
    has_more: bool,
    next_cursor: Option<String>,
}

// `default` handles omitted tags. An explicit null is not a string.
fn page_tag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    serde::Deserialize::deserialize(d).map(Some)
}

wire::object_decoder!(ChildrenPage, &[], #[serde(try_from = "PageFields")] struct {});

impl TryFrom<PageFields> for ChildrenPage {
    type Error = &'static str;

    fn try_from(page: PageFields) -> Result<Self, Self::Error> {
        if page.object.is_some_and(|value| value != "list")
            || page.kind.is_some_and(|value| value != "block")
        {
            return Err("expected a Notion block list");
        }
        Ok(Self {
            results: page.results,
            has_more: page.has_more,
            next_cursor: page.next_cursor,
        })
    }
}

impl fmt::Debug for ChildrenPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChildrenPage")
            .field("count", &self.results.len())
            .field("has_more", &self.has_more)
            .finish_non_exhaustive()
    }
}

/// Supplies one page at a time to [`fetch_tree`]. Implement this on an existing
/// Notion SDK wrapper or pass an async closure. For a general HTTP client,
/// implement [`crate::HttpClient`] instead and let [`crate::Client`] supply pages.
/// For a `Send` guarantee in generic code, use [`SendBlockSource`] instead.
pub trait BlockSource {
    /// A failure to retrieve or decode one page.
    type Error;

    /// Request direct children of `parent`. Omit `start_cursor` for `None`.
    fn list_children(
        &self,
        parent: &str,
        cursor: Option<&str>,
    ) -> impl Future<Output = Result<ChildrenPage, Self::Error>>;
}

impl<F, E> BlockSource for F
where
    F: AsyncFn(&str, Option<&str>) -> Result<ChildrenPage, E>,
{
    type Error = E;

    fn list_children(
        &self,
        parent: &str,
        cursor: Option<&str>,
    ) -> impl Future<Output = Result<ChildrenPage, E>> {
        self(parent, cursor)
    }
}

/// A [`BlockSource`] alternative for generic callers that require `Send` futures.
/// Implement this instead of `BlockSource` and call [`fetch_tree_send`].
pub trait SendBlockSource: Sync {
    /// A failure to retrieve or decode one page.
    type Error: Send;

    /// Request one page, with the same contract as [`BlockSource::list_children`].
    fn list_children(
        &self,
        parent: &str,
        cursor: Option<&str>,
    ) -> impl Future<Output = Result<ChildrenPage, Self::Error>> + Send;
}

/// Failure to fetch a complete tree. Formatting and the error source chain
/// omit caller errors because they can include credentials or private content.
#[derive(PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FetchError<E> {
    /// The source failed to return a page. Match this variant to inspect the error.
    #[error("could not retrieve Notion block children")]
    Source(E),
    /// `has_more` was true without a nonempty `next_cursor`.
    #[error("has_more requires a nonempty next_cursor")]
    MissingCursor,
    /// A cursor appeared twice for the same parent.
    #[error("Notion repeated a pagination cursor")]
    RepeatedCursor,
    /// An ID appeared more than once, including a cycle back to the root.
    #[error("Notion repeated a block ID")]
    RepeatedBlock,
    /// Another page was needed after exhausting the request budget.
    #[error("Notion page request limit exceeded")]
    RequestLimit,
    /// A page would put the tree over the descendant budget.
    #[error("Notion block limit exceeded")]
    BlockLimit,
}

impl<E> fmt::Debug for FetchError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

// Normalize only the two UUID spellings accepted by Notion. Keep original
// IDs for requests and returned data; non-UUID identifiers are opaque.
fn block_key(id: &str) -> Cow<'_, str> {
    if !matches!(id.len(), 32 | 36)
        || !id.bytes().enumerate().all(|(i, byte)| {
            if id.len() == 36 && matches!(i, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
    {
        return Cow::Borrowed(id);
    }
    let mut key = id.replace('-', "");
    key.make_ascii_lowercase();
    Cow::Owned(key)
}

/// Descendants of a page or block, indexed by parent without recursive storage.
/// Each ID must be unique across the entire tree, including partial responses
/// and leaves under different parents. UUIDs compare case-insensitively, with
/// or without standard hyphens, for both duplicate detection and lookup.
#[derive(Clone, PartialEq)]
pub struct BlockTree {
    root: String,
    descendants: Vec<ChildBlock>,
    by_parent: HashMap<String, Range<usize>>,
}

impl fmt::Debug for BlockTree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BlockTree")
            .field("count", &self.descendants.len())
            .finish_non_exhaustive()
    }
}

impl BlockTree {
    /// The requested page or block ID. The root itself was not fetched.
    pub fn root_id(&self) -> &str {
        &self.root
    }

    /// Direct children in sibling order, or an empty slice for a leaf or unknown ID.
    pub fn children(&self, parent: &str) -> &[ChildBlock] {
        self.by_parent
            .get(block_key(parent).as_ref())
            .map_or(&[], |range| &self.descendants[range.clone()])
    }

    /// All responses in breadth-first order, excluding the root.
    pub fn descendants(&self) -> &[ChildBlock] {
        &self.descendants
    }
}

/// Fetch every page of children below `root`, including nested blocks.
///
/// Requests are sequential. Each full block with `has_children` is followed,
/// even if its type is unknown. Partial responses retain their position but
/// are not expanded. Invalid pagination, duplicate IDs, source errors and
/// exceeding the default [`FetchLimits`] fail without returning a partial tree.
///
/// ```
/// # async fn example() -> Result<(), nia::FetchError<serde_json::Error>> {
/// let source = async |parent: &str, cursor: Option<&str>| {
///     assert_eq!((parent, cursor), ("root", None));
///     serde_json::from_str::<nia::ChildrenPage>(r#"{"results":[],"has_more":false}"#)
/// };
/// let tree = nia::fetch_tree(&source, "root").await?;
/// assert!(tree.children("root").is_empty());
/// # Ok(())
/// # }
/// ```
pub async fn fetch_tree<S: BlockSource>(
    source: &S,
    root: &str,
) -> Result<BlockTree, FetchError<S::Error>> {
    FetchLimits::default().fetch_tree(source, root).await
}

/// Like [`fetch_tree`], but the returned future is `Send` even for a generic source.
pub async fn fetch_tree_send<S: SendBlockSource>(
    source: &S,
    root: &str,
) -> Result<BlockTree, FetchError<S::Error>> {
    FetchLimits::default().fetch_tree_send(source, root).await
}

/// Blocking counterpart of [`fetch_tree`] for synchronous clients. The callback
/// receives the parent ID and optional `start_cursor`. No executor is needed.
pub fn fetch_tree_blocking<E>(
    source: impl FnMut(&str, Option<&str>) -> Result<ChildrenPage, E>,
    root: &str,
) -> Result<BlockTree, FetchError<E>> {
    FetchLimits::default().fetch_tree_blocking(source, root)
}

/// Per-tree budgets. Defaults to 10,000 page requests and 100,000 descendants.
/// Each fetch starts with fresh budgets. The transport must separately limit
/// retries, response bytes and time spent on each request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct FetchLimits {
    requests: usize,
    blocks: usize,
}

impl Default for FetchLimits {
    fn default() -> Self {
        Self {
            requests: 10_000,
            blocks: 100_000,
        }
    }
}

impl FetchLimits {
    /// Opt out of both limits. Only use this for trusted, finite sources.
    pub const fn unlimited() -> Self {
        Self {
            requests: usize::MAX,
            blocks: usize::MAX,
        }
    }

    /// Allow at most `count` calls to the page source across all parents,
    /// including empty pages. Zero prevents even the first request.
    pub const fn max_requests(mut self, count: usize) -> Self {
        self.requests = count;
        self
    }

    /// Allow at most `count` full and partial descendants, excluding the root.
    pub const fn max_blocks(mut self, count: usize) -> Self {
        self.blocks = count;
        self
    }

    /// Run [`fetch_tree`] with these limits instead of the defaults.
    pub async fn fetch_tree<S: BlockSource>(
        self,
        source: &S,
        root: &str,
    ) -> Result<BlockTree, FetchError<S::Error>> {
        let mut traversal = Traversal::new(root, self);
        while let Some((parent, cursor)) = traversal.request()? {
            let page = source
                .list_children(parent, cursor)
                .await
                .map_err(FetchError::Source)?;
            traversal.append(page)?;
        }
        Ok(traversal.tree)
    }

    /// Run [`fetch_tree_send`] with these limits instead of the defaults.
    pub async fn fetch_tree_send<S: SendBlockSource>(
        self,
        source: &S,
        root: &str,
    ) -> Result<BlockTree, FetchError<S::Error>> {
        // A borrowing AsyncFn adapter loses the higher-ranked Send guarantee
        // on the MSRV. Forward the concrete future without boxing it instead.
        struct Pages<'a, S>(&'a S);
        impl<S: SendBlockSource> BlockSource for Pages<'_, S> {
            type Error = S::Error;

            fn list_children(
                &self,
                parent: &str,
                cursor: Option<&str>,
            ) -> impl Future<Output = Result<ChildrenPage, Self::Error>> {
                self.0.list_children(parent, cursor)
            }
        }
        self.fetch_tree(&Pages(source), root).await
    }

    /// Run [`fetch_tree_blocking`] with these limits instead of the defaults.
    pub fn fetch_tree_blocking<E>(
        self,
        mut source: impl FnMut(&str, Option<&str>) -> Result<ChildrenPage, E>,
        root: &str,
    ) -> Result<BlockTree, FetchError<E>> {
        let mut traversal = Traversal::new(root, self);
        while let Some((parent, cursor)) = traversal.request()? {
            let page = source(parent, cursor).map_err(FetchError::Source)?;
            traversal.append(page)?;
        }
        Ok(traversal.tree)
    }
}

// Finish all pages for one parent before visiting the next, so each sibling
// group is a single contiguous range in the breadth-first list.
struct Traversal {
    remaining: FetchLimits,
    tree: BlockTree,
    pending: VecDeque<String>,
    start: usize,
    cursor: Option<String>,
    seen_cursors: HashSet<String>,
}

impl Traversal {
    fn new(root: &str, remaining: FetchLimits) -> Self {
        Self {
            remaining,
            tree: BlockTree {
                root: root.to_owned(),
                descendants: Vec::new(),
                by_parent: HashMap::from([(block_key(root).into_owned(), 0..0)]),
            },
            pending: VecDeque::from([root.to_owned()]),
            start: 0,
            cursor: None,
            seen_cursors: HashSet::new(),
        }
    }

    fn request<E>(&mut self) -> Result<Option<(&str, Option<&str>)>, FetchError<E>> {
        let Some(parent) = self.pending.front() else {
            return Ok(None);
        };
        self.remaining.requests = self
            .remaining
            .requests
            .checked_sub(1)
            .ok_or(FetchError::RequestLimit)?;
        Ok(Some((parent, self.cursor.as_deref())))
    }

    fn append<E>(&mut self, page: ChildrenPage) -> Result<(), FetchError<E>> {
        self.remaining.blocks = self
            .remaining
            .blocks
            .checked_sub(page.results.len())
            .ok_or(FetchError::BlockLimit)?;
        let tree = &mut self.tree;
        for child in page.results {
            // Reserve every ID immediately, including leaves and pending parents.
            let key = block_key(child.id()).into_owned();
            if tree.by_parent.insert(key, 0..0).is_some() {
                return Err(FetchError::RepeatedBlock);
            }
            if let Some(block) = child.block().filter(|block| block.has_children) {
                self.pending.push_back(block.id.clone());
            }
            tree.descendants.push(child);
        }
        if page.has_more {
            let next = page
                .next_cursor
                .filter(|s| !s.is_empty())
                .ok_or(FetchError::MissingCursor)?;
            if !self.seen_cursors.insert(next.clone()) {
                return Err(FetchError::RepeatedCursor);
            }
            self.cursor = Some(next);
        } else {
            let parent = self
                .pending
                .pop_front()
                .expect("a page has a pending parent");
            let end = tree.descendants.len();
            *tree
                .by_parent
                .get_mut(block_key(&parent).as_ref())
                .expect("pending parents are indexed") = self.start..end;
            self.start = end;
            self.cursor = None;
            self.seen_cursors.clear();
        }
        Ok(())
    }
}
