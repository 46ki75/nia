use std::num::NonZeroU32;

use serde::Deserialize;

use crate::{Color, Equation, Icon, Link, Media, RichText};

/// The renderable fields of a full Notion block response. Audit metadata
/// and parent objects are ignored. Descendants are separate block responses.
///
/// An ID-only response lacks a `type` and cannot deserialize as a full block.
/// An unfamiliar `type` becomes [`BlockKind::Unknown`].
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Block {
    /// Block identifier as returned by Notion.
    pub id: String,
    /// Whether the children endpoint has nested content for this block.
    #[serde(default)]
    pub has_children: bool,
    /// Whether the block is in the trash.
    #[serde(default)]
    pub in_trash: bool,
    /// Content selected by the response's `type` field.
    #[serde(flatten, deserialize_with = "block_kind")]
    pub kind: BlockKind,
}

// Check the outer object before accepting an unfamiliar block type.
fn block_kind<'de, D: serde::Deserializer<'de>>(input: D) -> Result<BlockKind, D::Error> {
    #[derive(Deserialize)]
    #[serde(tag = "object", rename_all = "snake_case")]
    enum Object {
        Block(BlockKind),
    }

    let Object::Block(kind) = Object::deserialize(input)?;
    Ok(kind)
}

/// Notion puts the payload under a key matching `type`. This enum can also
/// be deserialized on its own when the block ID is stored separately.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BlockKind {
    /// A paragraph, also used as a label inside a tab.
    Paragraph {
        /// Body text or tab label and optional icon.
        paragraph: TextWithIcon,
    },
    /// A level-one heading.
    #[serde(rename = "heading_1")]
    Heading1 {
        /// Heading text, color, and toggle behavior.
        heading_1: Heading,
    },
    /// A level-two heading.
    #[serde(rename = "heading_2")]
    Heading2 {
        /// Heading text, color, and toggle behavior.
        heading_2: Heading,
    },
    /// A level-three heading.
    #[serde(rename = "heading_3")]
    Heading3 {
        /// Heading text, color, and toggle behavior.
        heading_3: Heading,
    },
    /// A level-four heading.
    #[serde(rename = "heading_4")]
    Heading4 {
        /// Heading text, color, and toggle behavior.
        heading_4: Heading,
    },
    /// One entry in an unordered list.
    BulletedListItem {
        /// Item text and color.
        bulleted_list_item: TextBlock,
    },
    /// One entry in an ordered list.
    NumberedListItem {
        /// Item text, color, and numbering settings.
        numbered_list_item: NumberedListItem,
    },
    /// A block quotation.
    Quote {
        /// Quoted text and color.
        quote: TextBlock,
    },
    /// A task with a checkbox.
    ToDo {
        /// Task label and completion state.
        to_do: ToDo,
    },
    /// A label that expands to reveal its children.
    Toggle {
        /// Summary shown when collapsed.
        toggle: TextBlock,
    },
    /// A legacy template button.
    Template {
        /// Button label.
        template: Template,
    },
    /// An original or mirrored subtree.
    SyncedBlock {
        /// Source of the shared content.
        synced_block: SyncedBlock,
    },
    /// A page nested under the current page.
    ChildPage {
        /// Nested page title.
        child_page: Child,
    },
    /// A database nested under the current page.
    ChildDatabase {
        /// Nested database title.
        child_database: Child,
    },
    /// A standalone mathematical expression.
    Equation {
        /// Expression to typeset in display mode.
        equation: Equation,
    },
    /// A source code listing.
    Code {
        /// Source, language, and caption.
        code: Code,
    },
    /// A highlighted message with an optional icon.
    Callout {
        /// Message, color, and optional icon.
        callout: TextWithIcon,
    },
    /// A horizontal separator.
    Divider,
    /// A trail of ancestor pages.
    Breadcrumb,
    /// An index derived from page headings.
    TableOfContents {
        /// Index display color.
        table_of_contents: TableOfContents,
    },
    /// A tabbed container whose paragraph children label individual tabs.
    Tab,
    /// A horizontal group of columns.
    ColumnList,
    /// One column of a multi-column layout.
    Column {
        /// Relative column width.
        column: Column,
    },
    /// A reference to another Notion resource.
    LinkToPage {
        /// Destination of the link.
        link_to_page: LinkTarget,
    },
    /// A simple table with separate row blocks.
    Table {
        /// Dimensions, headers, and merged regions.
        table: Table,
    },
    /// A row within a simple table.
    TableRow {
        /// Cell contents for this row.
        table_row: TableRow,
    },
    /// Meeting notes, also returned as `transcription` by older API versions.
    #[serde(alias = "transcription")]
    MeetingNotes {
        /// Title, processing status, and related block IDs.
        #[serde(alias = "transcription")]
        meeting_notes: MeetingNotes,
    },
    /// A custom component embedded in the document.
    CustomBlock {
        /// Component title and definition reference.
        custom_block: CustomBlock,
    },
    /// A page backed by a custom component.
    CustomPage {
        /// Page title and definition reference.
        custom_page: CustomBlock,
    },
    /// An embedded web resource.
    Embed {
        /// Embedded URL and caption.
        embed: Bookmark,
    },
    /// A saved web link with an optional caption.
    Bookmark {
        /// Destination URL and caption.
        bookmark: Bookmark,
    },
    /// An image with an optional caption.
    Image {
        /// Image source and caption.
        image: Media,
    },
    /// A video player.
    Video {
        /// Video source and caption.
        video: Media,
    },
    /// A PDF viewer.
    Pdf {
        /// Document source and caption.
        pdf: Media,
    },
    /// A downloadable attachment.
    File {
        /// Attachment source, display name, and caption.
        file: Media,
    },
    /// An audio player.
    Audio {
        /// Audio source and caption.
        audio: Media,
    },
    /// A preview generated from a URL.
    LinkPreview {
        /// URL used to generate the preview.
        link_preview: Link,
    },
    /// Notion explicitly reported a block it cannot expose.
    Unsupported {
        /// Original type information, when available.
        unsupported: Unsupported,
    },
    /// A new discriminator should not prevent reading the rest of a page.
    #[serde(other)]
    Unknown,
}

/// Text and block color shared by bullets, quotes, and toggles.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct TextBlock {
    /// Inline content in reading order.
    pub rich_text: Vec<RichText>,
    /// Foreground or background color of the block.
    #[serde(default)]
    pub color: Color,
}

/// A paragraph or callout, including the optional icon of a tab label.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct TextWithIcon {
    /// Inline content in reading order.
    pub rich_text: Vec<RichText>,
    /// Foreground or background color of the block.
    #[serde(default)]
    pub color: Color,
    /// Leading icon, if present.
    pub icon: Option<Icon>,
}

/// Heading content. The enclosing [`BlockKind`] determines its level.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Heading {
    /// Inline content in reading order.
    pub rich_text: Vec<RichText>,
    /// Foreground or background color of the block.
    #[serde(default)]
    pub color: Color,
    /// Whether the heading can collapse its children.
    #[serde(default)]
    pub is_toggleable: bool,
}

/// One ordered list item, with optional numbering overrides.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct NumberedListItem {
    /// Inline content in reading order.
    pub rich_text: Vec<RichText>,
    /// Foreground or background color of the block.
    #[serde(default)]
    pub color: Color,
    /// First number for a list that starts at a custom index.
    pub list_start_index: Option<NonZeroU32>,
    /// Numbering style when specified by Notion.
    pub list_format: Option<ListFormat>,
}

/// The style of an ordered list marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListFormat {
    /// Decimal numerals.
    Numbers,
    /// Alphabetic markers.
    Letters,
    /// Roman numerals.
    Roman,
    /// A numbering scheme not yet recognized by this crate.
    #[serde(other)]
    Unknown,
}

/// A task with a checkbox and a rich text label.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ToDo {
    /// Inline content in reading order.
    pub rich_text: Vec<RichText>,
    /// Foreground or background color of the block.
    #[serde(default)]
    pub color: Color,
    /// Whether the task is complete.
    #[serde(default)]
    pub checked: bool,
}

/// The label of a legacy template button.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Template {
    /// Inline content in reading order.
    pub rich_text: Vec<RichText>,
}

/// A shared subtree or a reference to its source.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct SyncedBlock {
    /// `None` for the original block, otherwise a pointer to the original.
    pub synced_from: Option<BlockReference>,
}

/// A reference to another block without its contents.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct BlockReference {
    /// ID of the referenced block.
    pub block_id: String,
}

/// The visible title of a nested page or database.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Child {
    /// Title shown for the linked child.
    pub title: String,
}

/// Source text and display options for a code block.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Code {
    /// Inline content in reading order.
    pub rich_text: Vec<RichText>,
    /// Syntax highlighting language as named by Notion.
    pub language: String,
    /// Caption runs in reading order.
    #[serde(default)]
    pub caption: Vec<RichText>,
}

/// Styling for a generated list of headings.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct TableOfContents {
    /// Foreground or background color of the block.
    pub color: Color,
}

/// Layout of one child of a column list.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Column {
    /// Absent for an equally sized column.
    pub width_ratio: Option<f64>,
}

/// The resource referenced by a link-to-page block.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LinkTarget {
    /// A page link.
    PageId {
        /// ID of the destination page.
        page_id: String,
    },
    /// A database link.
    DatabaseId {
        /// ID of the destination database.
        database_id: String,
    },
    /// A comment link.
    CommentId {
        /// ID of the destination comment.
        comment_id: String,
    },
    /// A destination type not yet recognized by this crate.
    #[serde(other)]
    Unknown,
}

/// Table layout. Cell contents live in separate [`TableRow`] blocks.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Table {
    /// Number of columns in each row.
    pub table_width: NonZeroU32,
    /// The first row contains column headings.
    pub has_column_header: bool,
    /// The first column contains row headings.
    pub has_row_header: bool,
    /// Ranges that span multiple rows or columns.
    #[serde(default)]
    pub merged_cells: Vec<MergedCell>,
}

/// A rectangular range anchored at its top-left cell.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct MergedCell {
    /// Zero-based row of the anchor cell.
    pub row_index: u32,
    /// Zero-based column of the anchor cell.
    pub column_index: u32,
    /// Number of rows covered, including the anchor.
    pub row_span: NonZeroU32,
    /// Number of columns covered, including the anchor.
    pub column_span: NonZeroU32,
}

/// Cells of a single row, in column order.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct TableRow {
    /// Each cell is a sequence of runs. Empty cells retain their position.
    pub cells: Vec<Vec<RichText>>,
}

/// Meeting metadata and links to generated content.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct MeetingNotes {
    /// Meeting title in reading order.
    #[serde(default)]
    pub title: Vec<RichText>,
    /// Transcription or summary processing state reported by Notion.
    pub status: Option<String>,
    /// References to meeting content, if available.
    pub children: Option<MeetingBlocks>,
}

/// Meeting notes reference related blocks by ID rather than embedding them.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct MeetingBlocks {
    /// Block containing the generated summary.
    pub summary_block_id: Option<String>,
    /// Block containing meeting notes.
    pub notes_block_id: Option<String>,
    /// Block containing the transcript.
    pub transcript_block_id: Option<String>,
}

/// Display information for a custom block or custom page.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct CustomBlock {
    /// Display title of the custom block or page.
    pub title: String,
    /// ID of the custom definition when supplied.
    pub definition_id: Option<String>,
}

/// An embedded or bookmarked resource and its caption.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Bookmark {
    /// Destination of the bookmark or embed.
    pub url: String,
    /// Caption runs in reading order.
    #[serde(default)]
    pub caption: Vec<RichText>,
}

/// Details Notion supplies in place of a block it cannot expose.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Unsupported {
    /// Original block type, if disclosed by Notion.
    pub block_type: Option<String>,
}
