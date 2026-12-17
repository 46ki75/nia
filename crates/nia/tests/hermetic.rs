//! Public block fixtures and an isolated Notion HTTP double for each traversal.
mod common;
mod fixtures;

use common::{FetchError, fetch_descendants};
use nia::{BlockKind, Color, RichTextKind};
use reqwest::StatusCode;
use serde_json::{Value, json};
use wiremock::matchers::{bearer_token, header, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockBuilder, MockServer, ResponseTemplate};

const TOKEN: &str = "test-only";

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

    let result = fetch_descendants(&server.uri(), TOKEN, "page").await?;
    assert_eq!(result.blocks.len(), 1);
    let block = &result.blocks[0];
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

#[tokio::test]
async fn paginates_each_parent_and_follows_nested_blocks_but_not_leaves() -> Result<(), FetchError>
{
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

    let result = fetch_descendants(&server.uri(), TOKEN, "root").await?;
    let ids: Vec<_> = result.blocks.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["a", "b", "c", "d", "e"]);
    Ok(())
}

#[tokio::test]
async fn partial_and_future_blocks_do_not_hide_other_content() -> Result<(), FetchError> {
    let server = MockServer::start().await;
    let mixed = json!([
        {"object":"block", "id":"restricted"},
        {"object":"block", "id":"future", "type":"new_widget", "new_widget":{}, "has_children":true},
        {"object":"block", "id":"sibling", "type":"divider", "divider":{}}
    ]);
    children("root", None)
        .respond_with(page(mixed, None))
        .expect(1)
        .mount(&server)
        .await;
    children("future", None)
        .respond_with(page(
            json!([{"object":"block","id":"child","type":"breadcrumb","breadcrumb":{}}]),
            None,
        ))
        .expect(1)
        .mount(&server)
        .await;

    let result = fetch_descendants(&server.uri(), TOKEN, "root").await?;
    assert_eq!(result.partial_ids, ["restricted"]);
    assert_eq!(result.blocks.len(), 3);
    assert_eq!(result.blocks[0].kind, BlockKind::Unknown);
    assert_eq!(result.blocks[1].kind, BlockKind::Divider);
    assert_eq!(result.blocks[2].kind, BlockKind::Breadcrumb);
    Ok(())
}

#[tokio::test]
async fn malformed_full_blocks_are_not_treated_as_partial() {
    let server = MockServer::start().await;
    for child in [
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
        let _mock = children("root", None)
            .respond_with(page(json!([child]), None))
            .expect(1)
            .mount_as_scoped(&server)
            .await;
        let result = fetch_descendants(&server.uri(), TOKEN, "root").await;
        assert!(matches!(result, Err(FetchError::Decode)), "{child}");
    }
}

#[tokio::test]
async fn decode_failures_do_not_log_private_content() {
    let server = MockServer::start().await;
    let title = "synthetic private meeting title";
    children("root", None)
        .respond_with(page(
            json!([{
                "object":"block", "id":"a", "type":"meeting_notes",
                "meeting_notes": {"title":title}
            }]),
            None,
        ))
        .expect(1)
        .mount(&server)
        .await;

    let Err(error) = fetch_descendants(&server.uri(), TOKEN, "root").await else {
        panic!("expected a decoding error");
    };
    assert!(matches!(error, FetchError::Decode));
    let logged: Box<dyn std::error::Error> = error.into();
    assert!(!format!("{logged:?}").contains(title));
    assert!(!logged.to_string().contains(title));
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
        fetch_descendants(&server.uri(), TOKEN, "root").await,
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
        fetch_descendants(&server.uri(), TOKEN, "root").await,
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
        fetch_descendants(&server.uri(), TOKEN, "root")
            .await?
            .blocks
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
        fetch_descendants(&server.uri(), TOKEN, "root").await,
        Err(FetchError::Status(StatusCode::SERVICE_UNAVAILABLE))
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
        fetch_descendants(&server.uri(), TOKEN, "root").await,
        Err(FetchError::Status(StatusCode::FOUND))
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
    assert!(matches!(
        fetch_descendants(&server.uri(), TOKEN, "root").await,
        Err(FetchError::Status(StatusCode::UNAUTHORIZED))
    ));
}
