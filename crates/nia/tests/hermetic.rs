//! Public block fixtures and an isolated Notion HTTP double for each traversal.
mod common;
mod fixtures;

use common::{FetchError, HttpError, RequestFailed, set_origin};
use http::StatusCode;
use nia::{
    BlockKind, BlockTree, BlockingHttpClient, ChildBlock, Client, Color, FetchLimits, HttpRequest,
    HttpResponse, RichTextKind, SendHttpClient,
};
use serde_json::{Value, json};
use wiremock::matchers::{bearer_token, header, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockBuilder, MockServer, ResponseTemplate};

const TOKEN: &str = "test-only";

async fn fetch_descendants(server: &MockServer, root: &str) -> Result<BlockTree, FetchError> {
    common::fetch_descendants(Some(&server.uri()), TOKEN, root).await
}

fn children(parent: &str, cursor: Option<&str>) -> MockBuilder {
    let request = Mock::given(method("GET"))
        .and(path(format!("/v1/blocks/{parent}/children")))
        .and(header("Notion-Version", "2026-12-01"))
        .and(bearer_token(TOKEN))
        .and(query_param("page_size", "100"));
    match cursor {
        Some(value) => request.and(query_param("start_cursor", value)),
        None => request.and(query_param_is_missing("start_cursor")),
    }
}

fn page(results: Value, next_cursor: Option<&str>) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "object": "list", "type": "block", "block": {},
        "results": results, "has_more": next_cursor.is_some(), "next_cursor": next_cursor
    }))
}

#[tokio::test]
async fn reads_a_full_block_with_metadata() -> Result<(), FetchError> {
    let server = MockServer::start().await;
    let heading: Value = serde_json::from_str(include_str!("fixtures/blocks/heading_2.json"))
        .expect("heading response fixture");
    children("page", None)
        .respond_with(page(json!([heading]), None))
        .expect(1)
        .mount(&server)
        .await;

    let result = fetch_descendants(&server, "page").await?;
    assert_eq!(result.descendants().len(), 1);
    let block = result.children("page")[0].block().expect("full heading");
    assert_eq!(block.id, "c02fc1d3-db8b-45c5-a222-27595b15aea7");
    assert!(!block.has_children);
    let BlockKind::Heading2 { heading_2 } = &block.kind else {
        panic!("expected heading_2")
    };
    assert!(!heading_2.is_toggleable);
    let run = &heading_2.rich_text[0];
    assert_eq!(run.plain_text, "Lacinato kale");
    assert_eq!(run.annotations.color, Color::Green);
    assert!(matches!(&run.kind, RichTextKind::Text { text } if text.content == run.plain_text));
    Ok(())
}

// All adapters must encode an opaque cursor, reset pagination for each parent,
// and skip leaves. The same cursor is valid under two different parents.
async fn paginated_server() -> MockServer {
    let server = MockServer::start().await;
    let block = |id, has_children| {
        json!({
            "object": "block", "type": "paragraph", "id": id, "has_children": has_children,
            "paragraph": {"rich_text": [], "color": "default"}
        })
    };
    let next = Some("cursor+/=&");
    for (parent, cursor, response) in [
        ("root", None, page(json!([block("a", true)]), next)),
        ("root", next, page(json!([block("b", true)]), None)),
        ("a", None, page(json!([block("c", false)]), next)),
        ("a", next, page(json!([block("d", true)]), None)),
        ("b", None, page(json!([]), None)),
        ("d", None, page(json!([block("e", false)]), None)),
    ] {
        children(parent, cursor)
            .respond_with(response)
            .expect(1)
            .mount(&server)
            .await;
    }

    server
}

async fn mount_oversized_error(server: &MockServer) {
    children("limited", None)
        .respond_with(
            ResponseTemplate::new(429).set_body_bytes(vec![b' '; common::MAX_BODY_BYTES + 1]),
        )
        .expect(1)
        .mount(server)
        .await;
}

fn assert_tree(tree: &BlockTree) {
    fn ids(children: &[ChildBlock]) -> Vec<&str> {
        children.iter().map(ChildBlock::id).collect()
    }
    assert_eq!(tree.root_id(), "root");
    assert_eq!(ids(tree.descendants()), ["a", "b", "c", "d", "e"]);
    assert_eq!(ids(tree.children("root")), ["a", "b"]);
    assert_eq!(ids(tree.children("a")), ["c", "d"]);
    assert_eq!(ids(tree.children("d")), ["e"]);
    for id in ["b", "c", "e", "missing"] {
        assert!(tree.children(id).is_empty());
    }
}

#[tokio::test]
async fn traverses_with_reqwest() -> Result<(), FetchError> {
    let server = paginated_server().await;
    assert_tree(&fetch_descendants(&server, "root").await?);
    Ok(())
}

#[tokio::test]
async fn traverses_with_hyper() -> Result<(), FetchError> {
    use http_body_util::{BodyExt, Full, Limited};
    use hyper::body::Bytes;
    use hyper_util::{
        client::legacy::{self, connect::HttpConnector},
        rt::TokioExecutor,
    };

    struct Hyper {
        client: legacy::Client<HttpConnector, Full<Bytes>>,
        base: String,
    }

    impl SendHttpClient for Hyper {
        type Error = RequestFailed;

        async fn send(&self, mut request: HttpRequest) -> Result<HttpResponse, RequestFailed> {
            set_origin(&mut request, &self.base);
            let response = self
                .client
                .request(request.map(Full::from))
                .await
                .map_err(|_| RequestFailed)?;
            let (parts, body) = response.into_parts();
            if !parts.status.is_success() {
                return Ok(HttpResponse::from_parts(parts, Vec::new()));
            }
            let bytes = Limited::new(body, common::MAX_BODY_BYTES)
                .collect()
                .await
                .map_err(|_| RequestFailed)?
                .to_bytes();
            Ok(HttpResponse::from_parts(parts, bytes.to_vec()))
        }
    }

    fn generic<T: SendHttpClient<Error = RequestFailed>>(
        client: &Client<T>,
    ) -> impl Future<Output = Result<BlockTree, FetchError>> + Send {
        client.fetch_tree_send("root")
    }

    let server = paginated_server().await;
    let transport = Hyper {
        client: legacy::Client::builder(TokioExecutor::new()).build_http(),
        base: server.uri(),
    };
    let client = Client::new(transport, TOKEN);
    assert_tree(&generic(&client).await?);
    mount_oversized_error(&server).await;
    assert!(matches!(
        client.fetch_tree_send("limited").await,
        Err(FetchError::Source(HttpError::Status(
            StatusCode::TOO_MANY_REQUESTS
        )))
    ));
    let client = client.with_limits(FetchLimits::default().max_requests(0));
    assert!(matches!(
        generic(&client).await,
        Err(FetchError::RequestLimit)
    ));
    Ok(())
}

#[tokio::test]
async fn traverses_with_blocking_ureq() -> Result<(), Box<dyn std::error::Error>> {
    struct Ureq {
        agent: ureq::Agent,
        base: String,
    }

    impl BlockingHttpClient for Ureq {
        type Error = ureq::Error;

        fn send(&self, mut request: HttpRequest) -> Result<HttpResponse, Self::Error> {
            set_origin(&mut request, &self.base);
            let (parts, mut body) = self.agent.run(request)?.into_parts();
            if !parts.status.is_success() {
                return Ok(HttpResponse::from_parts(parts, Vec::new()));
            }
            let bytes = body
                .with_config()
                .limit(common::MAX_BODY_BYTES as u64)
                .read_to_vec()?;
            Ok(HttpResponse::from_parts(parts, bytes))
        }
    }

    let server = paginated_server().await;
    mount_oversized_error(&server).await;
    let base = server.uri();
    let tree = tokio::task::spawn_blocking(move || {
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(std::time::Duration::from_secs(15)))
            .build()
            .into();
        let client = Client::new(Ureq { agent, base }, TOKEN);
        assert!(matches!(
            client.fetch_tree_blocking("limited"),
            Err(nia::FetchError::Source(nia::HttpError::Status(
                StatusCode::TOO_MANY_REQUESTS
            )))
        ));
        client.fetch_tree_blocking("root")
    })
    .await??;
    assert_tree(&tree);
    Ok(())
}

#[tokio::test]
async fn partial_and_future_blocks_do_not_hide_other_content() -> Result<(), FetchError> {
    let server = MockServer::start().await;
    let mixed = json!([
        {"object":"block", "id":"restricted"},
        {"object":"block", "id":"future", "type":"new_widget", "new_widget":{}, "has_children":true},
        {"object":"block", "id":"sibling", "has_children":false, "type":"divider", "divider":{}}
    ]);
    children("root", None)
        .respond_with(page(mixed, None))
        .expect(1)
        .mount(&server)
        .await;
    children("future", None)
        .respond_with(page(
            json!([{"object":"block","id":"child","has_children":false,"type":"breadcrumb","breadcrumb":{}}]),
            None,
        ))
        .expect(1)
        .mount(&server)
        .await;

    let result = fetch_descendants(&server, "root").await?;
    let siblings = result.children("root");
    assert_eq!(siblings.len(), 3);
    assert_eq!(siblings[0], ChildBlock::Partial("restricted".into()));
    assert_eq!(
        siblings[1].block().expect("future").kind,
        BlockKind::Unknown
    );
    assert_eq!(
        siblings[2].block().expect("sibling").kind,
        BlockKind::Divider
    );
    let nested = result.children("future");
    assert_eq!(
        nested[0].block().expect("child").kind,
        BlockKind::Breadcrumb
    );
    Ok(())
}

#[tokio::test]
async fn an_empty_list_of_another_type_is_not_an_empty_subtree() {
    let server = MockServer::start().await;
    children("root", None)
        .respond_with(page(
            json!([{"object":"block", "id":"nested", "type":"future", "has_children":true}]),
            None,
        ))
        .expect(1)
        .mount(&server)
        .await;
    children("nested", None)
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "object":"list", "type":"user", "user":{}, "results":[], "has_more":false
        })))
        .expect(1)
        .mount(&server)
        .await;
    assert!(matches!(
        fetch_descendants(&server, "root").await,
        Err(FetchError::Source(HttpError::Decode))
    ));
}

#[tokio::test]
async fn malformed_full_blocks_are_not_treated_as_partial() {
    let server = MockServer::start().await;
    for mut child in [
        json!({"object":{"block":null},"id":"bad"}),
        json!(["block", "bad"]),
        json!({"object":"block","id":"bad","type":"meeting_notes","transcription":{}}),
        json!({"object":"block","id":"bad","type":"paragraph","paragraph":{}}),
        json!({"object":"block","id":"bad","type":"divider","divider":42}),
        json!({"object":"block","id":"bad","type":"column","column":0.5}),
        json!({"object":"block","id":"bad","type":"column","column":{
            "width_ratio":{"$serde_json::private::Number":"0.35"}
        }}),
        json!({"object":"block","id":"bad","type":"equation","equation":["x"]}),
        json!({"object":"block","id":"bad","type":17,"divider":{}}),
        json!({"object":0,"id":"bad","type":"divider","divider":{}}),
    ] {
        if child.get("type").is_some() {
            child["has_children"] = json!(false);
        }
        let _mock = children("root", None)
            .respond_with(page(json!([child]), None))
            .expect(1)
            .mount_as_scoped(&server)
            .await;
        let result = fetch_descendants(&server, "root").await;
        assert!(
            matches!(result, Err(FetchError::Source(HttpError::Decode))),
            "{child}"
        );
    }
}

#[tokio::test]
async fn decode_failures_do_not_log_private_content() {
    let server = MockServer::start().await;
    let title = "synthetic private meeting title";
    children("root", None)
        .respond_with(page(
            json!([{
                "object":"block", "id":"a", "has_children":false, "type":"meeting_notes",
                "meeting_notes": {"title":title}
            }]),
            None,
        ))
        .expect(1)
        .mount(&server)
        .await;

    let Err(error) = fetch_descendants(&server, "root").await else {
        panic!("expected a decoding error");
    };
    assert!(matches!(error, FetchError::Source(HttpError::Decode)));
    let logged = common::live_error(error);
    assert!(!format!("{logged:?}").contains(title));
    assert!(!logged.to_string().contains(title));
    assert!(format!("{logged:?}").contains("decode"));
}

#[tokio::test]
async fn reqwest_transport_stops_at_the_response_byte_limit() {
    let server = MockServer::start().await;
    children("root", None)
        .respond_with(
            ResponseTemplate::new(200).set_body_bytes(vec![b' '; common::MAX_BODY_BYTES + 1]),
        )
        .expect(1)
        .mount(&server)
        .await;
    assert!(matches!(
        fetch_descendants(&server, "root").await,
        Err(FetchError::Source(HttpError::Transport(_)))
    ));
}

#[tokio::test]
async fn rejects_incomplete_pagination() {
    let server = MockServer::start().await;
    children("root", None)
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results":[], "has_more":true, "next_cursor":null
        })))
        .expect(1)
        .mount(&server)
        .await;
    assert!(matches!(
        fetch_descendants(&server, "root").await,
        Err(FetchError::MissingCursor)
    ));
}

#[tokio::test]
async fn rejects_a_cursor_loop() {
    let server = MockServer::start().await;
    for cursor in [None, Some("same")] {
        children("root", cursor)
            .respond_with(page(json!([]), Some("same")))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
    }
    assert!(matches!(
        fetch_descendants(&server, "root").await,
        Err(FetchError::RepeatedCursor)
    ));
}

#[tokio::test]
async fn retries_rate_limited_requests() -> Result<(), FetchError> {
    let server = MockServer::start().await;
    children("root", None)
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "0"))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    children("root", None)
        .respond_with(page(json!([]), None))
        .expect(1)
        .mount(&server)
        .await;
    assert!(
        fetch_descendants(&server, "root")
            .await?
            .descendants()
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn stops_after_three_retries_on_server_errors() {
    let server = MockServer::start().await;
    children("root", None)
        .respond_with(ResponseTemplate::new(503).insert_header("Retry-After", "0"))
        .up_to_n_times(4)
        .expect(4)
        .mount(&server)
        .await;
    assert!(matches!(
        fetch_descendants(&server, "root").await,
        Err(FetchError::Source(HttpError::Status(
            StatusCode::SERVICE_UNAVAILABLE
        )))
    ));
}

#[tokio::test]
async fn does_not_follow_redirects_with_credentials() {
    let server = MockServer::start().await;
    children("root", None)
        .respond_with(ResponseTemplate::new(302).insert_header("Location", "/redirected"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/redirected"))
        .respond_with(page(json!([]), None))
        .expect(0)
        .mount(&server)
        .await;
    assert!(matches!(
        fetch_descendants(&server, "root").await,
        Err(FetchError::Source(HttpError::Status(StatusCode::FOUND)))
    ));
}

#[tokio::test]
async fn reports_unauthorized_without_retrying() {
    let server = MockServer::start().await;
    children("root", None)
        .respond_with(ResponseTemplate::new(401))
        .expect(1)
        .mount(&server)
        .await;
    let error = fetch_descendants(&server, "root")
        .await
        .expect_err("HTTP 401");
    assert!(matches!(
        error,
        FetchError::Source(HttpError::Status(StatusCode::UNAUTHORIZED))
    ));
    let logged = common::live_error(error);
    assert!(format!("{logged:?}").contains("401"));
}
