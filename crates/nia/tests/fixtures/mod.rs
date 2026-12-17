//! One full Notion response per known block discriminator.

use nia::{Block, BlockKind, Color, FileSource, Icon, LinkTarget, ListFormat};
use serde_json::Value;

#[derive(serde::Deserialize)]
struct Buffered {
    #[serde(flatten)]
    block: Block,
}

// The exhaustive match requires a case for every new variant. Each case also
// names its fixture at compile time, so removing a file cannot reduce coverage.
macro_rules! block_fixtures {
    ($($name:ident => $pattern:pat $(=> $check:expr)?,)+) => {
        const FIXTURE_FILES: &[&str] = &[$(concat!(stringify!($name), ".json"),)+];

        fn check_payload(kind: BlockKind) -> &'static str {
            match kind {
                $($pattern => {
                    $($check;)?
                    stringify!($name)
                },)+
                BlockKind::Unknown => panic!("known fixture fell back to Unknown"),
            }
        }

        $(
            #[test]
            fn $name() -> serde_json::Result<()> {
                let json = include_str!(concat!("blocks/", stringify!($name), ".json"));
                let raw: Value = serde_json::from_str(json)?;
                let block: Block = serde_json::from_str(json)?;
                assert_eq!(block, serde_json::from_str::<Buffered>(json)?.block);
                assert_eq!(raw["type"], stringify!($name));
                assert!(raw[stringify!($name)].is_object());
                assert_eq!(raw["id"], block.id);
                assert_eq!(raw["has_children"], block.has_children);
                assert_eq!(raw["in_trash"], block.in_trash);
                assert_eq!(check_payload(block.kind), stringify!($name));
                Ok(())
            }
        )+
    };
}

#[test]
fn every_fixture_has_a_test_case() -> std::io::Result<()> {
    use std::{collections::BTreeSet, ffi::OsString, fs};

    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/blocks");
    let mut files = BTreeSet::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.path().extension().is_some_and(|ext| ext == "json") {
            files.insert(entry.file_name());
        }
    }
    let expected = FIXTURE_FILES.iter().map(OsString::from).collect();
    assert_eq!(files, expected);
    Ok(())
}

fn external_url(source: &FileSource) -> &str {
    let FileSource::External { external } = source else {
        panic!("expected external media");
    };
    &external.url
}

block_fixtures! {
    paragraph => BlockKind::Paragraph { paragraph } => {
        assert_eq!(paragraph.color, Color::YellowBackground);
        assert!(paragraph.rich_text[0].annotations.bold);
        assert_eq!(paragraph.rich_text[1].href.as_deref(), Some("https://example.org/notes"));
    },
    heading_1 => BlockKind::Heading1 { heading_1 } =>
        assert_eq!(heading_1.rich_text[0].plain_text, "Field notes"),
    heading_2 => BlockKind::Heading2 { heading_2 } =>
        assert_eq!(heading_2.rich_text[0].annotations.color, Color::Green),
    heading_3 => BlockKind::Heading3 { heading_3 } => assert!(heading_3.is_toggleable),
    heading_4 => BlockKind::Heading4 { heading_4 } =>
        assert_eq!(heading_4.rich_text[0].plain_text, "Methods"),
    bulleted_list_item => BlockKind::BulletedListItem { bulleted_list_item } =>
        assert_eq!(bulleted_list_item.color, Color::Green),
    numbered_list_item => BlockKind::NumberedListItem { numbered_list_item } => {
        assert_eq!(numbered_list_item.list_format, Some(ListFormat::Roman));
        assert_eq!(numbered_list_item.list_start_index.map(|n| n.get()), Some(4));
    },
    quote => BlockKind::Quote { quote } =>
        assert_eq!(quote.rich_text[0].plain_text, "Start with seeds."),
    to_do => BlockKind::ToDo { to_do } => assert!(to_do.checked),
    toggle => BlockKind::Toggle { toggle } =>
        assert_eq!(toggle.rich_text[0].plain_text, "Open log"),
    template => BlockKind::Template { template } =>
        assert_eq!(template.rich_text[0].plain_text, "New entry"),
    synced_block => BlockKind::SyncedBlock { synced_block } =>
        assert_eq!(
            synced_block.synced_from.expect("fixture mirrors a block").block_id,
            "00000000-0000-4000-8000-000000000050"
        ),
    child_page => BlockKind::ChildPage { child_page } => assert_eq!(child_page.title, "Greenhouse"),
    child_database => BlockKind::ChildDatabase { child_database } =>
        assert_eq!(child_database.title, "Seed bank"),
    equation => BlockKind::Equation { equation } =>
        assert_eq!(equation.expression, "x^2 + y^2 = z^2"),
    code => BlockKind::Code { code } => {
        assert_eq!(code.language, "rust");
        assert_eq!(code.rich_text[0].plain_text, "let n = 3;\n");
        assert_eq!(code.caption[0].plain_text, "Seed count");
    },
    callout => BlockKind::Callout { callout } =>
        assert!(matches!(callout.icon, Some(Icon::Emoji { emoji }) if emoji == "❄️")),
    divider => BlockKind::Divider,
    breadcrumb => BlockKind::Breadcrumb,
    table_of_contents => BlockKind::TableOfContents { table_of_contents } =>
        assert_eq!(table_of_contents.color, Color::Purple),
    tab => BlockKind::Tab,
    column_list => BlockKind::ColumnList,
    column => BlockKind::Column { column } => assert_eq!(column.width_ratio, Some(0.35)),
    link_to_page => BlockKind::LinkToPage { link_to_page } =>
        assert!(matches!(link_to_page, LinkTarget::PageId { page_id }
            if page_id == "00000000-0000-4000-8000-000000000051")),
    table => BlockKind::Table { table } => {
        assert_eq!(table.table_width.get(), 3);
        assert!(table.has_column_header && !table.has_row_header);
        assert_eq!(table.merged_cells[0].column_span.get(), 2);
    },
    table_row => BlockKind::TableRow { table_row } => {
        assert!(table_row.cells[1].is_empty());
        assert!(table_row.cells[2][0].annotations.bold);
    },
    meeting_notes => BlockKind::MeetingNotes { meeting_notes } => {
        assert_eq!(meeting_notes.status.as_deref(), Some("notes_ready"));
        assert_eq!(
            meeting_notes.children.expect("summary reference").summary_block_id.as_deref(),
            Some("00000000-0000-4000-8000-000000000052")
        );
    },
    custom_block => BlockKind::CustomBlock { custom_block } =>
        assert_eq!(custom_block.definition_id.as_deref(), Some("00000000-0000-4000-8000-000000000053")),
    custom_page => BlockKind::CustomPage { custom_page } => assert_eq!(custom_page.title, "Weather"),
    embed => BlockKind::Embed { embed } => assert_eq!(embed.caption[0].plain_text, "Garden plan"),
    bookmark => BlockKind::Bookmark { bookmark } => assert_eq!(bookmark.url, "https://example.org/guide"),
    image => BlockKind::Image { image } => {
        assert_eq!(external_url(&image.source), "https://example.org/fern.png");
        assert_eq!(image.caption[0].plain_text, "Fern");
    },
    video => BlockKind::Video { video } =>
        assert_eq!(external_url(&video.source), "https://example.org/growth.mp4"),
    pdf => BlockKind::Pdf { pdf } =>
        assert!(matches!(pdf.source, FileSource::File { file }
            if file.expiry_time == "2026-12-01T11:00:00.000Z")),
    file => BlockKind::File { file } => assert_eq!(file.name.as_deref(), Some("data.csv")),
    audio => BlockKind::Audio { audio } =>
        assert_eq!(external_url(&audio.source), "https://example.org/birds.mp3"),
    link_preview => BlockKind::LinkPreview { link_preview } =>
        assert_eq!(link_preview.url, "https://example.org/news"),
    unsupported => BlockKind::Unsupported { unsupported } =>
        assert_eq!(unsupported.block_type.as_deref(), Some("form")),
}
