use crate::{Block, BlockKind, Color, FileSource, Icon, ListFormat, Mention, RichTextKind};
use serde_json::{from_value, json};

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
fn rejects_non_block_objects() {
    assert!(from_value::<Block>(json!({"object":"page","id":"p","type":"page"})).is_err());
}
