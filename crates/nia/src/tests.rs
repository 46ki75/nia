use crate::{
    Block, BlockKind, ChildBlock, ChildrenPage, Color, FetchError, FetchLimits, FileSource, Icon,
    ListFormat, Mention, RichTextKind, fetch_tree_blocking,
};
use serde_json::{from_value, json};

#[tokio::test]
async fn http_client_sends_authenticated_requests_with_opaque_ids_and_cursors() {
    use crate::{Client, HttpRequest, HttpResponse};

    let send = async |request: HttpRequest| {
        assert_eq!(request.method(), "GET");
        assert!(request.body().is_empty());
        assert_eq!(request.headers()["notion-version"], "2026-12-01");
        let auth = &request.headers()["authorization"];
        assert_eq!(auth, "Bearer private-token");
        assert!(auth.is_sensitive());
        assert!(!format!("{request:?}").contains("private-token"));
        let uri = request.uri();
        assert_eq!(uri.scheme_str(), Some("https"));
        assert_eq!(uri.authority().map(|a| a.as_str()), Some("api.notion.com"));
        assert_eq!(uri.path(), "/v1/blocks/a-b%2F%3F%23%20%25/children");
        let body = match uri.query() {
            Some("page_size=100") => json!({
                "results": [], "has_more": true, "next_cursor": "a+/%=& #雪"
            }),
            Some("page_size=100&start_cursor=a%2B%2F%25%3D%26%20%23%E9%9B%AA") => json!({
                "results": [{"object":"block", "id":"b"}], "has_more": false
            }),
            other => panic!("unexpected query: {other:?}"),
        };
        Ok::<_, ()>(HttpResponse::new(body.to_string().into_bytes()))
    };
    let client = Client::new(send, "private-token");
    let tree = client.fetch_tree("a-b/?# %").await.expect("two pages");
    assert_eq!(tree.descendants(), [ChildBlock::Partial("b".into())]);
}

#[test]
fn invalid_http_requests_never_reach_the_transport() {
    use crate::{Client, HttpError, HttpRequest, HttpResponse};

    let send = |_: HttpRequest| -> Result<HttpResponse, ()> { panic!("unexpected request") };
    for token in [
        "",
        " ",
        "secret\r\nother: header",
        "a=b",
        "===",
        "not,a,token",
        "é",
    ] {
        let result = Client::new(send, token).fetch_tree_blocking("root");
        assert_eq!(result, Err(FetchError::Source(HttpError::InvalidToken)));
    }
    for parent in ["", ".", "..", &"x".repeat(65_536)] {
        let result = Client::new(send, "token").fetch_tree_blocking(parent);
        assert_eq!(result, Err(FetchError::Source(HttpError::InvalidRequest)));
    }
}

#[test]
fn bearer_tokens_preserve_all_allowed_symbols_and_trailing_padding() {
    use crate::{Client, HttpRequest, HttpResponse};
    let send = |request: HttpRequest| {
        assert_eq!(request.headers()["authorization"], "Bearer Az09-._~+/==");
        Ok::<_, ()>(HttpResponse::new(
            br#"{"results":[],"has_more":false}"#.to_vec(),
        ))
    };
    Client::new(send, "Az09-._~+/==")
        .fetch_tree_blocking("root")
        .expect("valid token");
}

#[test]
fn transport_errors_are_inspectable_but_not_logged() {
    use crate::{Client, HttpError, HttpRequest, HttpResponse};
    use std::{error::Error, io};

    let send =
        |_: HttpRequest| -> io::Result<HttpResponse> { Err(io::Error::other("private URL")) };
    let error = Client::new(send, "token")
        .fetch_tree_blocking("root")
        .expect_err("send failed");
    assert!(!format!("{error:?}").contains("private URL"));
    assert!(error.source().is_none());
    let FetchError::Source(http) = error else {
        panic!("missing HTTP error")
    };
    assert!(!format!("{http:?} {http}").contains("private URL"));
    assert!(http.source().is_none());
    let HttpError::Transport(cause) = http else {
        panic!("missing transport error")
    };
    assert_eq!(cause.to_string(), "private URL");
}

#[test]
fn custom_source_diagnostics_hide_private_json_but_retain_the_error() {
    use std::error::Error;
    let invalid = r#"{"results":[{
        "object":"block", "id":"a", "has_children":false, "type":"meeting_notes",
        "meeting_notes":{"title":"private meeting title"}
    }],"has_more":false}"#;
    let err = fetch_tree_blocking(|_, _| serde_json::from_str(invalid), "root")
        .expect_err("title must not be a string");
    assert!(!format!("{err} {err:?} {err:#?}").contains("private meeting title"));
    assert!(err.source().is_none());
    let FetchError::Source(cause) = err else {
        panic!("missing JSON error")
    };
    assert!(cause.to_string().contains("private meeting title"));
}

#[test]
fn retrieval_debug_hides_ids_content_and_cursors() -> serde_json::Result<()> {
    let page: ChildrenPage = from_value(json!({
        "results":[
            {"object":"block","id":"private-id","type":"child_page","has_children":false,
             "child_page":{"title":"private-title"}},
            {"object":"block","id":"private-partial"}
        ],
        "has_more":false, "next_cursor":"private-cursor"
    }))?;
    let tree = fetch_tree_blocking(|_, _| Ok::<_, ()>(page.clone()), "private-root")
        .expect("two children");
    assert!(!format!("{tree:#?} {page:?} {:?}", tree.descendants()).contains("private"));
    Ok(())
}

#[test]
fn full_children_require_traversal_metadata_but_standalone_blocks_do_not() {
    let child = json!({"object":"block","id":"a","type":"child_page","child_page":{"title":"A"}});
    assert!(
        !from_value::<Block>(child.clone())
            .expect("standalone block")
            .has_children
    );
    assert!(from_value::<ChildBlock>(child).is_err());
}

#[test]
fn children_pages_distinguish_partial_blocks_from_malformed_responses() -> serde_json::Result<()> {
    let page: ChildrenPage = serde_json::from_str(
        r#"{
        "results":[{"object":"block","id":"restricted"}],
        "has_more":true,"next_cursor":"opaque"
    }"#,
    )?;
    assert_eq!(page.results, [ChildBlock::Partial("restricted".into())]);
    assert_eq!(page.next_cursor.as_deref(), Some("opaque"));
    assert!(page.has_more);
    for invalid in [
        r#"{"object":"block","id":""}"#,
        r#"{"object":"block","id":" ","has_children":false,"type":"divider","divider":{}}"#,
        r#"{"object":"block","id":"a","extra":null}"#,
        r#"{"object":"block","id":"a","has_children":false}"#,
        r#"{"object":"block","id":"a","paragraph":{}}"#,
        r#"{"object":"block","id":"a","id":"b"}"#,
        r#"{"object":"block","id":"a","type":"paragraph"}"#,
        r#"{"object":"page","id":"a"}"#,
        r#"["block","a"]"#,
    ] {
        assert!(
            serde_json::from_str::<ChildBlock>(invalid).is_err(),
            "{invalid}"
        );
    }
    assert!(serde_json::from_str::<ChildrenPage>("[[],false,null]").is_err());
    Ok(())
}

#[test]
fn children_page_discriminators_must_identify_a_block_list_when_supplied() {
    for invalid in [
        r#"{"object":"page","results":[],"has_more":false}"#,
        r#"{"object":null,"results":[],"has_more":false}"#,
        r#"{"type":"user","results":[],"has_more":false}"#,
        r#"{"type":null,"results":[],"has_more":false}"#,
        r#"{"type":{"block":null},"results":[],"has_more":false}"#,
        r#"{"type":"block","type":"block","results":[],"has_more":false}"#,
        r#"{"object":"list","object":"list","results":[],"has_more":false}"#,
        r#"["list","block",[],false,null]"#,
    ] {
        assert!(
            serde_json::from_str::<ChildrenPage>(invalid).is_err(),
            "{invalid}"
        );
    }
    for valid in [
        json!({"results":[],"has_more":false}),
        json!({"type":"block","results":[],"has_more":false}),
        json!({"object":"list","results":[],"has_more":false}),
        json!({"type":"block","object":"list","results":[],"has_more":false}),
    ] {
        from_value::<ChildrenPage>(valid).expect("valid list or minimal block page");
    }
}

#[tokio::test]
async fn async_page_source_can_borrow_local_state_without_http() {
    let calls = std::cell::Cell::new(0);
    let source = async |parent: &str, cursor: Option<&str>| {
        assert_eq!(parent, "root");
        calls.set(calls.get() + 1);
        let next_cursor = match cursor {
            None => Some("second".to_owned()),
            Some("second") => None,
            Some(_) => panic!("unexpected cursor"),
        };
        Ok::<_, ()>(ChildrenPage {
            results: Vec::new(),
            has_more: next_cursor.is_some(),
            next_cursor,
        })
    };
    let tree = crate::fetch_tree(&source, "root").await.expect("two pages");
    assert!(tree.descendants().is_empty());
    assert_eq!(calls.get(), 2);
}

#[test]
fn rejects_cycles_before_fetching_a_parent_twice() {
    let mut calls = 0;
    let result = fetch_tree_blocking(
        |parent, cursor| {
            calls += 1;
            assert!(calls <= 2);
            assert!(cursor.is_none());
            let id = if parent == "root" { "nested" } else { "root" };
            from_value(json!({
                "results": [{"object":"block", "type":"future", "id":id, "has_children":true}],
                "has_more":false
            }))
        },
        "root",
    );
    assert!(matches!(result, Err(FetchError::RepeatedBlock)));
    assert_eq!(calls, 2);
}

#[test]
fn uuid_aliases_cannot_revisit_the_root() {
    for root in [
        "ABCDEF00-0000-4000-8000-000000000001",
        "abcdef00000040008000000000000001",
    ] {
        let mut calls = 0;
        let result = fetch_tree_blocking(
            |_, _| {
                calls += 1;
                let results = if calls == 1 {
                    json!([{"object":"block","id":"abcdef00-0000-4000-8000-000000000001","type":"future","has_children":true}])
                } else {
                    json!([])
                };
                from_value(json!({"results":results,"has_more":false}))
            },
            root,
        );
        assert!(matches!(result, Err(FetchError::RepeatedBlock)));
        assert_eq!(calls, 1);
    }
}

#[test]
fn uuid_lookups_preserve_wire_ids_and_leave_opaque_ids_distinct() {
    let root = "ABCDEF00000040008000000000000001";
    let nested = "abcdef00-0000-4000-8000-000000000002";
    let tree = fetch_tree_blocking(
        |parent, _| {
            let results = if parent == root {
                json!([{"object":"block","id":nested,"type":"future","has_children":true}])
            } else {
                assert_eq!(parent, nested);
                json!([{"object":"block","id":"A"}, {"object":"block","id":"a"},
                {"object":"block","id":"abcdef000-000-4000-8000-000000000002"}])
            };
            from_value(json!({"results":results,"has_more":false}))
        },
        root,
    )
    .expect("opaque IDs are not UUID aliases");
    assert_eq!(tree.root_id(), root);
    assert_eq!(
        tree.children("abcdef00-0000-4000-8000-000000000001")[0].id(),
        nested
    );
    assert_eq!(tree.children("ABCDEF00000040008000000000000002").len(), 3);
    assert_eq!(tree.children(nested).len(), 3);
}

#[test]
fn rejects_a_leaf_shared_by_different_parents() {
    let result = fetch_tree_blocking(
        |parent, _| {
            let results = if parent == "root" {
                json!([
                    {"object":"block","id":"a","type":"future","has_children":true},
                    {"object":"block","id":"b","type":"future","has_children":true}
                ])
            } else {
                json!([{"object":"block","id":"shared","type":"divider","divider":{},"has_children":false}])
            };
            from_value(json!({"results":results,"has_more":false}))
        },
        "root",
    );
    assert!(matches!(result, Err(FetchError::RepeatedBlock)));
}

#[test]
fn propagates_a_source_error_after_an_empty_page() {
    use std::{error::Error, io};
    let error = fetch_tree_blocking(
        |_, cursor| match cursor {
            None => Ok(ChildrenPage {
                results: Vec::new(),
                has_more: true,
                next_cursor: Some("next".into()),
            }),
            Some("next") => Err(io::Error::from(io::ErrorKind::TimedOut)),
            Some(_) => panic!("unexpected cursor"),
        },
        "root",
    )
    .expect_err("the second request failed");
    assert!(error.source().is_none());
    let FetchError::Source(cause) = error else {
        panic!("missing source error")
    };
    assert_eq!(cause.kind(), io::ErrorKind::TimedOut);
}

#[test]
fn default_limits_stop_an_unending_sequence_of_distinct_empty_pages() {
    let mut calls = 0;
    let result = fetch_tree_blocking(
        |_, _| {
            calls += 1;
            assert!(
                calls <= 10_000,
                "requested a page beyond the default budget"
            );
            Ok::<_, ()>(ChildrenPage {
                results: vec![],
                has_more: true,
                next_cursor: Some(calls.to_string()),
            })
        },
        "root",
    );
    assert_eq!(result, Err(FetchError::RequestLimit));
    assert_eq!(calls, 10_000);
}

#[test]
fn blocking_limits_count_partial_results_across_parents_and_reset_per_tree() {
    use crate::{Client, HttpRequest, HttpResponse};
    let send = |request: HttpRequest| {
        let results = match request.uri().path() {
            "/v1/blocks/root/children" => json!([
                {"object":"block","type":"future","id":"parent","has_children":true}
            ]),
            "/v1/blocks/parent/children" => json!([{"object":"block","id":"partial"}]),
            _ => panic!("unexpected request"),
        };
        let page = json!({"results":results,"has_more":false});
        Ok::<_, ()>(HttpResponse::new(page.to_string().into_bytes()))
    };
    let limits = FetchLimits::default().max_requests(2).max_blocks(2);
    let client = Client::new(send, "token").with_limits(limits);
    for _ in 0..2 {
        let tree = client.fetch_tree_blocking("root").expect("exact limits");
        assert_eq!(tree.descendants().len(), 2);
    }
    let client = client.with_limits(limits.max_requests(1));
    assert_eq!(
        client.fetch_tree_blocking("root"),
        Err(FetchError::RequestLimit)
    );
    let client = client.with_limits(limits.max_blocks(1));
    assert_eq!(
        client.fetch_tree_blocking("root"),
        Err(FetchError::BlockLimit)
    );
}

#[tokio::test]
async fn local_async_limits_count_empty_pages_and_stop_before_another_request() {
    use crate::{Client, HttpRequest, HttpResponse};
    let calls = std::cell::Cell::new(0);
    let send = async |_: HttpRequest| {
        calls.set(calls.get() + 1);
        assert_eq!(calls.get(), 1);
        Ok::<_, ()>(HttpResponse::new(
            br#"{"results":[],"has_more":true,"next_cursor":"next"}"#.to_vec(),
        ))
    };
    let limits = FetchLimits::unlimited().max_blocks(0).max_requests(1);
    let client = Client::new(send, "token").with_limits(limits);
    assert_eq!(
        client.fetch_tree("root").await,
        Err(FetchError::RequestLimit)
    );
    assert_eq!(calls.get(), 1);
    let client = client.with_limits(limits.max_requests(0));
    assert_eq!(
        client.fetch_tree("root").await,
        Err(FetchError::RequestLimit)
    );
    assert_eq!(calls.get(), 1);
}

#[tokio::test]
async fn generic_page_sources_can_guarantee_send_futures() {
    use crate::{SendBlockSource, fetch_tree_send};
    struct Pages;
    impl SendBlockSource for Pages {
        type Error = ();
        async fn list_children(&self, _: &str, _: Option<&str>) -> Result<ChildrenPage, ()> {
            Ok(ChildrenPage {
                results: vec![ChildBlock::Partial("child".into())],
                has_more: false,
                next_cursor: None,
            })
        }
    }
    fn generic<S: SendBlockSource>(
        source: &S,
    ) -> impl Future<Output = Result<crate::BlockTree, FetchError<S::Error>>> + Send {
        fetch_tree_send(source, "root")
    }
    assert_eq!(
        generic(&Pages).await.expect("one page").descendants().len(),
        1
    );
    let limits = FetchLimits::default().max_blocks(0);
    assert_eq!(
        limits.fetch_tree_send(&Pages, "root").await,
        Err(FetchError::BlockLimit)
    );
}

#[test]
fn traverses_and_drops_a_deep_tree_without_recursion()
-> Result<(), FetchError<std::num::ParseIntError>> {
    let tree = FetchLimits::unlimited().fetch_tree_blocking(
        |parent, _| {
            let depth = parent.parse::<usize>()? + 1;
            Ok(ChildrenPage {
                results: vec![ChildBlock::Full(Box::new(Block {
                    id: depth.to_string(),
                    has_children: depth < 10_001,
                    in_trash: false,
                    kind: BlockKind::Unknown,
                }))],
                has_more: false,
                next_cursor: None,
            })
        },
        "0",
    )?;
    assert_eq!(tree.descendants().len(), 10_001);
    assert_eq!(tree.children("10000")[0].id(), "10001");
    Ok(())
}

#[test]
fn keeps_rich_text_in_order_and_distinguishes_emoji_from_mentions() -> serde_json::Result<()> {
    let block: Block = from_value(json!({
        "object": "block", "id": "c", "type": "callout", "has_children": true,
        "callout": {
            "icon": { "type": "emoji", "emoji": "🌱" },
            "color": "green_background",
            "rich_text": [
                { "type": "text", "plain_text": "See ", "text": { "content": "See ", "link": null },
                  "annotations": { "italic": true } },
                { "type": "mention", "plain_text": "Notes", "href": "/notes",
                  "mention": { "type": "page", "page": { "id": "notes" } } },
                { "type": "mention", "plain_text": ":leaf:", "mention": {
                    "type": "custom_emoji",
                    "custom_emoji": { "id": "e", "name": "leaf", "url": "https://example.org/leaf.png" }
                }},
                { "type": "equation", "plain_text": "x", "equation": { "expression": "x" } }
            ]
        }
    }))?;
    assert!(block.has_children);
    let BlockKind::Callout { callout } = block.kind else {
        panic!()
    };
    assert_eq!(callout.color, Color::GreenBackground);
    assert!(matches!(callout.icon, Some(Icon::Emoji { emoji }) if emoji == "🌱"));
    let runs = callout.rich_text;
    assert_eq!(runs[0].plain_text, "See ");
    assert!(runs[0].annotations.italic);
    assert_eq!(runs[1].href.as_deref(), Some("/notes"));
    assert!(matches!(
        runs[1].kind,
        RichTextKind::Mention {
            mention: Mention::Page
        }
    ));
    assert!(matches!(&runs[2].kind, RichTextKind::Mention {
        mention: Mention::CustomEmoji { custom_emoji }
    } if custom_emoji.name == "leaf"));
    assert!(
        matches!(&runs[3].kind, RichTextKind::Equation { equation } if equation.expression == "x")
    );
    Ok(())
}

#[test]
fn reads_table_headers_merges_and_empty_cells() -> serde_json::Result<()> {
    let table = from_value::<BlockKind>(json!({
        "type": "table", "table": {
            "table_width": 2, "has_column_header": true, "has_row_header": false,
            "merged_cells": [{"row_index": 0, "column_index": 0, "row_span": 1, "column_span": 2}]
        }
    }))?;
    let BlockKind::Table { table } = table else {
        panic!()
    };
    assert!(table.has_column_header);
    assert!(!table.has_row_header);
    assert_eq!(table.merged_cells[0].column_span.get(), 2);

    let row = from_value::<BlockKind>(json!({
        "type": "table_row", "table_row": { "cells": [
            [{ "type": "text", "plain_text": "A", "text": { "content": "A" } }], []
        ] }
    }))?;
    let BlockKind::TableRow { table_row } = row else {
        panic!()
    };
    assert_eq!(table_row.cells[0][0].plain_text, "A");
    assert!(table_row.cells[1].is_empty());
    Ok(())
}

#[test]
fn distinguishes_file_sources_without_requiring_a_url_for_uploads() -> serde_json::Result<()> {
    let media = from_value::<Vec<BlockKind>>(json!([
        {"type":"image","image":{"type":"external","external":{"url":"https://example.org/img"}}},
        {"type":"file","file":{"type":"file","name":"Report","file":{
            "url":"https://example.org/file","expiry_time":"2026-03-11T19:00:00Z"
        }}},
        {"type":"pdf","pdf":{"type":"file_upload","file_upload":{"id":"upload"}}}
    ]))?;
    assert!(
        matches!(&media[0], BlockKind::Image { image } if matches!(image.source, FileSource::External { .. }))
    );
    let BlockKind::File { file } = &media[1] else {
        panic!()
    };
    assert_eq!(file.name.as_deref(), Some("Report"));
    assert!(
        matches!(&file.source, FileSource::File { file } if file.expiry_time == "2026-03-11T19:00:00Z")
    );
    assert!(
        matches!(&media[2], BlockKind::Pdf { pdf } if matches!(pdf.source, FileSource::FileUpload { .. }))
    );
    Ok(())
}

#[test]
fn accepts_optional_layout_and_list_fields_and_custom_blocks() -> serde_json::Result<()> {
    let kinds: Vec<BlockKind> = from_value(json!([
        {"type":"column", "column":{}},
        {"type":"numbered_list_item", "numbered_list_item":{
            "rich_text":[], "list_format":"roman", "list_start_index":3
        }},
        {"type":"custom_block","custom_block":{"title":"Map","data_sources":[]}},
        {"type":"to_do","to_do":{"rich_text":[],"checked":true}}
    ]))?;
    assert!(matches!(&kinds[0], BlockKind::Column { column } if column.width_ratio.is_none()));
    let BlockKind::NumberedListItem { numbered_list_item } = &kinds[1] else {
        panic!()
    };
    assert_eq!(numbered_list_item.list_format, Some(ListFormat::Roman));
    assert_eq!(
        numbered_list_item.list_start_index.map(|index| index.get()),
        Some(3)
    );
    assert!(
        matches!(&kinds[2], BlockKind::CustomBlock { custom_block } if custom_block.title == "Map")
    );
    assert!(matches!(&kinds[3], BlockKind::ToDo { to_do } if to_do.checked));
    Ok(())
}

#[test]
fn unknown_types_do_not_hide_malformed_known_blocks() -> serde_json::Result<()> {
    let kinds: Vec<BlockKind> = from_value(json!([
        {"type":"unsupported","unsupported":{"block_type":"form"}},
        {"type":"future_widget","future_widget":{"version":1}},
        {"type":"divider","divider":{}}
    ]))?;
    assert!(
        matches!(&kinds[0], BlockKind::Unsupported { unsupported } if unsupported.block_type.as_deref() == Some("form"))
    );
    assert_eq!(kinds[1], BlockKind::Unknown);
    assert_eq!(kinds[2], BlockKind::Divider);
    assert!(from_value::<BlockKind>(json!({"type":"paragraph","quote":{"rich_text":[]}})).is_err());
    assert!(
        from_value::<BlockKind>(json!({"type":"paragraph","paragraph":{"rich_text":42}})).is_err()
    );
    Ok(())
}

#[test]
fn reads_legacy_transcription_as_meeting_notes() -> serde_json::Result<()> {
    let kind: BlockKind = from_value(json!({
        "type": "transcription",
        "transcription": {
            "status": "transcription_in_progress",
            "children": {"transcript_block_id": "transcript"}
        }
    }))?;
    let BlockKind::MeetingNotes { meeting_notes } = kind else {
        panic!("expected meeting notes for the legacy discriminator")
    };
    assert_eq!(
        meeting_notes.status.as_deref(),
        Some("transcription_in_progress")
    );
    assert_eq!(
        meeting_notes
            .children
            .and_then(|ids| ids.transcript_block_id)
            .as_deref(),
        Some("transcript")
    );
    Ok(())
}

#[test]
fn distinguishes_id_only_responses_from_unrecognized_full_blocks() -> serde_json::Result<()> {
    assert!(from_value::<Block>(json!({"object":"block", "id":"partial"})).is_err());
    let block: Block = from_value(json!({
        "object":"block", "id":"future", "type":"future_widget", "in_trash":true,
        "future_widget":{"color":"green"}
    }))?;
    assert_eq!(block.kind, BlockKind::Unknown);
    assert!(block.in_trash);
    Ok(())
}

#[test]
fn block_errors_use_document_coordinates() {
    let wire = r#"{
"id":123,"object":"block","type":"divider","divider":{}}"#;
    let error = serde_json::from_str::<Block>(wire).expect_err("invalid ID");
    assert_eq!((error.line(), error.column()), (2, 8));

    let wire = r#"{
"object":"block","id":"a",
"paragraph":{"rich_text":"bad"},
"type":"paragraph"
}"#;
    let error = serde_json::from_str::<Block>(wire).expect_err("invalid payload");
    assert_eq!((error.line(), error.column()), (5, 1));
}

#[test]
fn block_discriminators_must_be_strings() {
    for wire in [
        json!({"object":0,"id":"a","type":"divider","divider":{}}),
        json!({"object":"block","id":"a","type":17,"divider":{}}),
        json!({"object":"block","id":"a","type":0,"paragraph":{"rich_text":[]}}),
    ] {
        assert!(from_value::<Block>(wire.clone()).is_err(), "{wire}");
    }
}

#[test]
fn standalone_notion_payloads_require_objects() {
    assert!(serde_json::from_str::<crate::Equation>(r#"["x"]"#).is_err());
    assert!(serde_json::from_str::<crate::LinkTarget>(r#"["page_id","page"]"#).is_err());
    assert!(serde_json::from_str::<crate::Link>(r#"["https://example.org"]"#).is_err());
    assert!(serde_json::from_str::<crate::Column>("[]").is_err());
    assert!(serde_json::from_str::<crate::MergedCell>("[0,0,1,1]").is_err());
    assert!(serde_json::from_str::<crate::Annotations>("[]").is_err());
    assert!(serde_json::from_str::<Icon>(r#"["emoji","x"]"#).is_err());
    assert!(serde_json::from_str::<Mention>(r#"["page"]"#).is_err());
}

#[test]
fn only_discriminator_fields_require_string_tags() -> serde_json::Result<()> {
    let equation = from_value::<crate::Equation>(json!({"expression":"x", "type":null}))?;
    assert_eq!(equation.expression, "x");
    assert!(from_value::<crate::LinkTarget>(json!({"type":0, "page_id":"p"})).is_err());
    Ok(())
}

#[test]
fn standalone_notion_tokens_require_strings() -> serde_json::Result<()> {
    assert!(serde_json::from_str::<Color>(r#"{"blue":null}"#).is_err());
    assert!(serde_json::from_str::<ListFormat>(r#"{"roman":null}"#).is_err());
    assert_eq!(serde_json::from_str::<Color>(r#""blue""#)?, Color::Blue);
    assert_eq!(
        serde_json::from_str::<ListFormat>(r#""roman""#)?,
        ListFormat::Roman
    );
    assert_eq!(
        serde_json::from_str::<Color>(r#""future""#)?,
        Color::Unknown
    );
    assert_eq!(
        serde_json::from_str::<ListFormat>(r#""future""#)?,
        ListFormat::Unknown
    );
    Ok(())
}

#[test]
fn standalone_block_kinds_require_matching_wire_keys() {
    for wire in [
        json!(["divider", {}]),
        json!(["paragraph", {"rich_text":[]}]),
        json!({"type":"transcription","meeting_notes":{}}),
        json!({"type":"meeting_notes","transcription":{}}),
    ] {
        assert!(from_value::<BlockKind>(wire.clone()).is_err(), "{wire}");
    }
}

#[test]
fn column_width_is_not_an_object() {
    let wire = r#"{"object":"block","id":"a","type":"column","column":{"width_ratio":{"$serde_json::private::Number":"0.35"}}}"#;
    assert!(serde_json::from_str::<BlockKind>(wire).is_err());
    assert!(serde_json::from_str::<Block>(wire).is_err());
}

#[test]
fn known_block_payloads_must_be_objects() {
    for kind in ["divider", "breadcrumb", "tab", "column_list"] {
        for wire in [
            json!({"type":kind}),
            json!({"type":kind, kind:42}),
            json!({"type":kind, kind:[]}),
        ] {
            assert!(from_value::<BlockKind>(wire.clone()).is_err(), "{wire}");
        }
    }
    for wire in [
        json!({"type":"column","column":0.5}),
        json!({"type":"equation","equation":["x"]}),
        json!({"type":"paragraph","paragraph":[[],"default",null]}),
        json!({"type":"link_to_page","link_to_page":["page_id","page"]}),
    ] {
        assert!(from_value::<BlockKind>(wire.clone()).is_err(), "{wire}");
    }
}

#[test]
fn buffered_payloads_reject_invalid_nested_types() {
    for wire in [
        json!({"type":"callout","callout":{"rich_text":[],"icon":{"type":0,"emoji":"x"}}}),
        json!({"type":"image","image":{"type":"external","external":["bad"]}}),
        json!({"type":"paragraph","paragraph":{"rich_text":[],"color":{"blue":null}}}),
        json!({"type":"meeting_notes","meeting_notes":{"children":[null,null,null]}}),
        json!({"type":"synced_block","synced_block":{"synced_from":["a"]}}),
        json!({"type":"table","table":{"table_width":1,"has_row_header":false,
            "has_column_header":false,"merged_cells":[[0,0,1,1]]}}),
    ] {
        assert!(from_value::<BlockKind>(wire.clone()).is_err(), "{wire}");
    }
    for run in [
        json!({"type":0,"plain_text":"x","text":{"content":"x"}}),
        json!({"type":"text","plain_text":"x","text":["x",null]}),
        json!({"type":"mention","plain_text":"x","mention":{"type":0}}),
        json!({"type":"equation","plain_text":"x","equation":["x"]}),
    ] {
        let wire = json!({"type":"paragraph","paragraph":{"rich_text":[run]}});
        assert!(from_value::<BlockKind>(wire).is_err(), "{run}");
    }
}

#[test]
fn rejects_non_block_objects() {
    assert!(from_value::<Block>(json!({"object":"page","id":"p","type":"page"})).is_err());
}
