//! Reqwest transport shared by local HTTP stubs and the opt-in Notion test.

use std::time::Duration;

use http::{StatusCode, header::RETRY_AFTER};
use nia::{BlockTree, Client, HttpClient, HttpRequest, HttpResponse};
use reqwest::redirect::Policy;

pub const MAX_BODY_BYTES: usize = 10 * 1024 * 1024;

pub type HttpError = nia::HttpError<RequestFailed>;
pub type FetchError = nia::FetchError<HttpError>;

// Only unwrap the test adapter's redacted HTTP error, never a raw transport error.
pub fn live_error(error: FetchError) -> Box<dyn std::error::Error> {
    match error {
        FetchError::Source(http) => http.into(),
        other => other.into(),
    }
}

// Do not retain private URLs or nested response data in the live test.
#[derive(Debug)]
pub struct RequestFailed;

impl From<reqwest::Error> for RequestFailed {
    fn from(_: reqwest::Error) -> Self {
        Self
    }
}

// Change only the origin for Wiremock, never the path, headers, or query.
pub fn set_origin(request: &mut HttpRequest, base: &str) {
    let path = request.uri().path_and_query().expect("children endpoint");
    *request.uri_mut() = format!("{base}{path}").parse().expect("test server URI");
}

struct Reqwest<'a> {
    client: reqwest::Client,
    mock_origin: Option<&'a str>,
}

impl HttpClient for Reqwest<'_> {
    type Error = RequestFailed;

    async fn send(&self, mut request: HttpRequest) -> Result<HttpResponse, RequestFailed> {
        if let Some(origin) = self.mock_origin {
            set_origin(&mut request, origin);
        }
        let started = std::time::Instant::now();
        let mut retries = 0;
        let mut response = loop {
            let response = self.client.execute(request.clone().try_into()?).await?;
            let status = response.status();
            if retries == 3
                || !(status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error())
            {
                break response;
            }
            let seconds = response
                .headers()
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(1 << retries);
            let delay = Duration::from_secs(seconds);
            if started.elapsed().saturating_add(delay) > Duration::from_secs(60) {
                break response;
            }
            retries += 1;
            tokio::time::sleep(delay).await;
        };
        let mut result = HttpResponse::default();
        *result.status_mut() = response.status();
        if response.status().is_success() {
            while let Some(chunk) = response.chunk().await? {
                if chunk.len() > MAX_BODY_BYTES - result.body().len() {
                    return Err(RequestFailed);
                }
                result.body_mut().extend_from_slice(&chunk);
            }
        }
        Ok(result)
    }
}

pub async fn fetch_descendants(
    mock_origin: Option<&str>,
    token: &str,
    root: &str,
) -> Result<BlockTree, FetchError> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(Policy::none())
        .no_proxy()
        .build()
        .map_err(|error| FetchError::Source(HttpError::Transport(error.into())))?;
    Client::new(
        Reqwest {
            client,
            mock_origin,
        },
        token,
    )
    .fetch_tree(root)
    .await
}
