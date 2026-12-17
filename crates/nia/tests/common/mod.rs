//! Test-only client shared by local HTTP stubs and the opt-in Notion test.

use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use nia::Block;
use reqwest::{Client, StatusCode, header::RETRY_AFTER, redirect::Policy};
use serde::Deserialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum FetchError {
    #[error("could not request Notion block children")]
    Request,
    #[error("could not decode Notion block children")]
    Decode,
    #[error("Notion returned HTTP {0}")]
    Status(StatusCode),
    #[error("has_more requires a nonempty next_cursor")]
    MissingCursor,
    #[error("Notion repeated a pagination cursor")]
    RepeatedCursor,
}

// The test harness prints Debug on failure. Even without the request URL,
// reqwest's error source can include values from a private Notion response.
impl From<reqwest::Error> for FetchError {
    fn from(error: reqwest::Error) -> Self {
        if error.is_decode() {
            Self::Decode
        } else {
            Self::Request
        }
    }
}

#[derive(Deserialize)]
struct ChildrenPage {
    results: Vec<Child>,
    has_more: bool,
    next_cursor: Option<String>,
}

// Parse full blocks directly: untagged buffering can erase the distinction
// between objects and arbitrary-precision decimals. Only ID-only objects
// may fall back to the partial case.
#[derive(Deserialize)]
#[serde(try_from = "Box<serde_json::value::RawValue>")]
enum Child {
    Full(Box<Block>),
    Partial(String),
}

impl TryFrom<Box<serde_json::value::RawValue>> for Child {
    type Error = serde_json::Error;

    fn try_from(raw: Box<serde_json::value::RawValue>) -> Result<Self, Self::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Partial {
            object: String,
            id: String,
        }

        match serde_json::from_str(raw.get()) {
            Ok(block) => Ok(Self::Full(block)),
            Err(error) => {
                if raw.get().starts_with('{')
                    && let Ok(partial) = serde_json::from_str::<Partial>(raw.get())
                    && partial.object == "block"
                {
                    return Ok(Self::Partial(partial.id));
                }
                Err(error)
            }
        }
    }
}

#[derive(Default)]
pub struct Descendants {
    pub blocks: Vec<Block>,
    pub partial_ids: Vec<String>,
}

async fn children_page(
    client: &Client,
    url: &str,
    token: &str,
    cursor: Option<&str>,
) -> Result<ChildrenPage, FetchError> {
    let started = std::time::Instant::now();
    let mut retries = 0;
    loop {
        let mut request = client
            .get(url)
            .bearer_auth(token)
            .header("Notion-Version", "2026-12-01")
            .query(&[("page_size", "100")]);
        if let Some(cursor) = cursor {
            request = request.query(&[("start_cursor", cursor)]);
        }
        let response = request.send().await?;
        let status = response.status();
        if status.is_success() {
            return Ok(response.json().await?);
        }
        if retries == 3 || !(status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()) {
            return Err(FetchError::Status(status));
        }
        let seconds = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(1 << retries);
        let delay = Duration::from_secs(seconds);
        if started.elapsed().saturating_add(delay) > Duration::from_secs(60) {
            return Err(FetchError::Status(status));
        }
        retries += 1;
        tokio::time::sleep(delay).await;
    }
}

/// Traverse descendants breadth-first, with independent cursor chains for
/// each parent. Do not follow links to other pages or download media.
pub async fn fetch_descendants(
    base: &str,
    token: &str,
    root: &str,
) -> Result<Descendants, FetchError> {
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(Policy::none())
        .no_proxy()
        .build()?;
    let mut result = Descendants::default();
    let mut pending = VecDeque::from([root.to_owned()]);
    let mut visited = HashSet::new();

    while let Some(parent) = pending.pop_front() {
        let url = format!("{base}/v1/blocks/{parent}/children");
        if !visited.insert(parent) {
            continue;
        }

        let mut cursor: Option<String> = None;
        let mut seen_cursors = HashSet::new();
        loop {
            let page = children_page(&client, &url, token, cursor.as_deref()).await?;
            for child in page.results {
                match child {
                    Child::Full(block) => {
                        if block.has_children {
                            pending.push_back(block.id.clone());
                        }
                        result.blocks.push(*block);
                    }
                    Child::Partial(id) => result.partial_ids.push(id),
                }
            }

            if !page.has_more {
                break;
            }
            let next = page
                .next_cursor
                .filter(|value| !value.is_empty())
                .ok_or(FetchError::MissingCursor)?;
            if !seen_cursors.insert(next.clone()) {
                return Err(FetchError::RepeatedCursor);
            }
            cursor = Some(next);
        }
    }
    Ok(result)
}
