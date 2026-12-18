//! The Notion wire protocol, independent of transport and executor.

use std::fmt;

use http::{HeaderValue, Request, Response, StatusCode, header::AUTHORIZATION};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

use crate::{BlockSource, BlockTree, ChildrenPage, FetchError, FetchLimits, SendBlockSource};

/// A fully formed `http` 1.x request. Do not log it: the bearer header is
/// marked sensitive, but the URL contains block IDs and pagination cursors.
pub type HttpRequest = Request<Vec<u8>>;
/// A buffered `http` 1.x response. The body can contain private content;
/// limit its size while reading it and do not log the raw response.
pub type HttpResponse = Response<Vec<u8>>;

/// Sends HTTP requests asynchronously. Implement this on a wrapper around
/// your HTTP library or pass an async closure. For generic callers requiring
/// `Send` futures, implement [`SendHttpClient`] instead.
///
/// Disable redirects to avoid forwarding credentials. Return non-2xx responses
/// as responses, not transport failures. The transport controls timeouts,
/// retries and response size limits. Enforce byte limits while reading, not
/// just by checking `Content-Length`, which may be absent or compressed.
///
/// For example, with Reqwest 0.13:
///
/// ```no_run
/// use nia::{Client, HttpClient, HttpRequest, HttpResponse};
///
/// struct Transport(reqwest::Client);
///
/// impl HttpClient for Transport {
///     type Error = Box<dyn std::error::Error + Send + Sync>;
///
///     async fn send(&self, request: HttpRequest) -> Result<HttpResponse, Self::Error> {
///         let mut response = self.0.execute(request.try_into()?).await?;
///         let mut result = HttpResponse::default();
///         *result.status_mut() = response.status();
///         if response.status().is_success() {
///             while let Some(chunk) = response.chunk().await? {
///                 if chunk.len() > 10 * 1024 * 1024 - result.body().len() {
///                     return Err("response exceeds 10 MiB".into());
///                 }
///                 result.body_mut().extend_from_slice(&chunk);
///             }
///         }
///         Ok(result)
///     }
/// }
///
/// # async fn example(token: &str, root: &str) -> Result<(), Box<dyn std::error::Error>> {
/// let http = reqwest::Client::builder()
///     .redirect(reqwest::redirect::Policy::none())
///     .timeout(std::time::Duration::from_secs(15))
///     .build()?;
/// let client = Client::new(Transport(http), token);
/// let tree = client.fetch_tree(root).await?;
/// for child in tree.children(root) {
///     println!("{} children", tree.children(child.id()).len());
/// }
/// # Ok(())
/// # }
/// ```
pub trait HttpClient {
    /// A failure to send the request or read the response.
    type Error;

    /// Send one request and buffer the response body.
    fn send(&self, req: HttpRequest) -> impl Future<Output = Result<HttpResponse, Self::Error>>;
}

impl<F, E> HttpClient for F
where
    F: AsyncFn(HttpRequest) -> Result<HttpResponse, E>,
{
    type Error = E;

    fn send(&self, request: HttpRequest) -> impl Future<Output = Result<HttpResponse, E>> {
        self(request)
    }
}

/// An [`HttpClient`] alternative that guarantees `Send` futures in generic code.
/// Implement this instead of `HttpClient` and use [`Client::fetch_tree_send`].
pub trait SendHttpClient: Sync {
    /// A failure to send the request or read the response.
    type Error: Send;

    /// Send one request, following the same contract as [`HttpClient::send`].
    fn send(
        &self,
        req: HttpRequest,
    ) -> impl Future<Output = Result<HttpResponse, Self::Error>> + Send;
}

/// Blocking counterpart of [`HttpClient`], with the same redirect, status,
/// and retry contract. Regular closures also implement this trait.
pub trait BlockingHttpClient {
    /// A failure to send the request or read the response.
    type Error;

    /// Send one request and buffer the response body.
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, Self::Error>;
}

impl<F, E> BlockingHttpClient for F
where
    F: Fn(HttpRequest) -> Result<HttpResponse, E>,
{
    type Error = E;

    fn send(&self, request: HttpRequest) -> Result<HttpResponse, E> {
        self(request)
    }
}

/// Failure to retrieve a page through [`Client`].
#[derive(PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HttpError<E> {
    /// The token did not match the [bearer credential syntax](https://www.rfc-editor.org/rfc/rfc6750#section-2.1).
    #[error("invalid Notion bearer token")]
    InvalidToken,
    /// The block ID or cursor could not form a valid request URI.
    #[error("invalid Notion block children request")]
    InvalidRequest,
    /// The transport failed. Inspect the wrapped error explicitly: it may
    /// contain private data and is omitted from formatting and the source chain.
    #[error("Notion HTTP transport failed")]
    Transport(E),
    /// Notion did not return a 2xx status.
    #[error("Notion returned HTTP {0}")]
    Status(StatusCode),
    /// The response was not a valid [`ChildrenPage`].
    #[error("could not decode Notion block children")]
    Decode,
}

impl<E> fmt::Debug for HttpError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Retrieves Notion block trees using your [`HttpClient`], [`SendHttpClient`]
/// or [`BlockingHttpClient`].
/// Handles authentication, request encoding, status checks, and JSON decoding.
pub struct Client<T> {
    transport: T,
    token: String,
    limits: FetchLimits,
}

impl<T> Client<T> {
    /// Use `transport` for authenticated requests to `https://api.notion.com`.
    /// Pass the raw integration token without the `Bearer ` prefix. Malformed
    /// tokens fail with [`HttpError::InvalidToken`] before sending a request.
    /// Only Notion can verify whether a well-formed token is authorized.
    pub fn new(transport: T, token: impl Into<String>) -> Self {
        Self {
            transport,
            token: token.into(),
            limits: FetchLimits::default(),
        }
    }

    /// Set the budgets for each tree fetched through this client's methods.
    /// When used as a single-page source, the calling traversal sets its own limits.
    #[must_use]
    pub fn with_limits(mut self, limits: FetchLimits) -> Self {
        self.limits = limits;
        self
    }

    fn request<E>(&self, parent: &str, cursor: Option<&str>) -> Result<HttpRequest, HttpError<E>> {
        // Encode both inputs as single URI components. Some clients normalize
        // dot segments even when the dots are percent-encoded.
        const ESCAPE: &AsciiSet = &NON_ALPHANUMERIC
            .remove(b'-')
            .remove(b'_')
            .remove(b'.')
            .remove(b'~');
        if matches!(parent, "" | "." | "..") {
            return Err(HttpError::InvalidRequest);
        }
        let parent = utf8_percent_encode(parent, ESCAPE);
        let mut uri = format!("https://api.notion.com/v1/blocks/{parent}/children?page_size=100");
        if let Some(cursor) = cursor {
            uri.push_str("&start_cursor=");
            uri.extend(utf8_percent_encode(cursor, ESCAPE));
        }
        // RFC 6750 §2.1 permits '=' only as trailing padding.
        let unpadded = self.token.trim_end_matches('=');
        if unpadded.is_empty()
            || !unpadded
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~+/".contains(&b))
        {
            return Err(HttpError::InvalidToken);
        }
        let mut auth = HeaderValue::from_str(&format!("Bearer {}", self.token))
            .map_err(|_| HttpError::InvalidToken)?;
        auth.set_sensitive(true);
        Request::get(uri)
            .header(AUTHORIZATION, auth)
            .header("Notion-Version", "2026-12-01")
            .body(Vec::new())
            .map_err(|_| HttpError::InvalidRequest)
    }
}

fn decode<E>(response: Result<HttpResponse, E>) -> Result<ChildrenPage, HttpError<E>> {
    let response = response.map_err(HttpError::Transport)?;
    if !response.status().is_success() {
        return Err(HttpError::Status(response.status()));
    }
    // Serde errors can include private text from the response.
    serde_json::from_slice(response.body()).map_err(|_| HttpError::Decode)
}

impl<T: HttpClient> BlockSource for Client<T> {
    type Error = HttpError<T::Error>;

    async fn list_children(
        &self,
        parent: &str,
        cursor: Option<&str>,
    ) -> Result<ChildrenPage, Self::Error> {
        let request = self.request(parent, cursor)?;
        decode(self.transport.send(request).await)
    }
}

impl<T: HttpClient> Client<T> {
    /// Fetch all descendants of `root` as described by [`crate::fetch_tree`].
    pub async fn fetch_tree(
        &self,
        root: &str,
    ) -> Result<BlockTree, FetchError<HttpError<T::Error>>> {
        self.limits.fetch_tree(self, root).await
    }
}

impl<T: SendHttpClient> SendBlockSource for Client<T> {
    type Error = HttpError<T::Error>;

    async fn list_children(
        &self,
        parent: &str,
        cursor: Option<&str>,
    ) -> Result<ChildrenPage, Self::Error> {
        let request = self.request(parent, cursor)?;
        decode(self.transport.send(request).await)
    }
}

impl<T: SendHttpClient> Client<T> {
    /// Fetch all descendants of `root` with a `Send` future.
    pub async fn fetch_tree_send(
        &self,
        root: &str,
    ) -> Result<BlockTree, FetchError<HttpError<T::Error>>> {
        self.limits.fetch_tree_send(self, root).await
    }
}

impl<T: BlockingHttpClient> Client<T> {
    /// Fetch all descendants of `root` without an async executor.
    pub fn fetch_tree_blocking(
        &self,
        root: &str,
    ) -> Result<BlockTree, FetchError<HttpError<T::Error>>> {
        self.limits.fetch_tree_blocking(
            |parent, cursor| {
                let request = self.request(parent, cursor)?;
                decode(self.transport.send(request))
            },
            root,
        )
    }
}
