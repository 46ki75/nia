use std::{collections::BTreeMap, fmt, marker::PhantomData, num::NonZeroU32};

use serde::de::{DeserializeOwned, Error as _, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::{Color, Equation, Icon, Link, Media, RichText, wire};

/// The renderable fields of a full Notion block response. Audit metadata
/// and parent objects are ignored. Descendants are separate block responses.
///
/// An ID-only response lacks a `type` and cannot deserialize as a full block.
/// An unfamiliar `type` becomes [`BlockKind::Unknown`].
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// Block identifier as returned by Notion.
    pub id: String,
    /// Whether the children endpoint has nested content for this block.
    pub has_children: bool,
    /// Whether the block is in the trash.
    pub in_trash: bool,
    /// Content selected by the response's `type` field.
    pub kind: BlockKind,
}

/// One item from the Notion block children endpoint. Deserialization requires
/// a nonblank ID and, for full responses, an explicit `has_children` flag.
#[derive(Clone, PartialEq)]
pub enum ChildBlock {
    /// A full block, including unfamiliar block types.
    Full(Box<Block>),
    /// An ID-only response. The API supplied no content or child information.
    Partial(String),
}

impl fmt::Debug for ChildBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Full(_) => "Full(..)",
            Self::Partial(_) => "Partial(..)",
        })
    }
}

impl ChildBlock {
    /// The identifier, available even for a partial response.
    pub fn id(&self) -> &str {
        match self {
            Self::Full(block) => &block.id,
            Self::Partial(id) => id,
        }
    }

    /// The full block, if Notion returned one.
    pub fn block(&self) -> Option<&Block> {
        match self {
            Self::Full(block) => Some(block),
            Self::Partial(_) => None,
        }
    }
}

// Read metadata directly for accurate error locations. Only payloads need
// buffering: their matching type may appear later in the response.
#[derive(Default)]
struct Fields {
    object: Option<String>,
    id: Option<String>,
    has_children: Option<bool>,
    in_trash: Option<bool>,
    tag: Option<String>,
    payloads: BTreeMap<String, wire::Json>,
    has_content: bool,
}

impl Fields {
    fn into_block(self) -> serde_json::Result<Block> {
        if self.object.as_deref() != Some("block") {
            return Err(serde_json::Error::custom("expected a block object"));
        }
        let kind = BlockKind::decode(&self)?;
        Ok(Block {
            id: self
                .id
                .ok_or_else(|| serde_json::Error::missing_field("id"))?,
            has_children: self.has_children.unwrap_or_default(),
            in_trash: self.in_trash.unwrap_or_default(),
            kind,
        })
    }

    fn payload<T: DeserializeOwned>(&self, key: &'static str) -> serde_json::Result<T> {
        let raw = self
            .payloads
            .get(key)
            .ok_or_else(|| serde_json::Error::missing_field(key))?;
        raw.decode(key, PhantomData::<T>)
    }
}

struct BlockVisitor<T> {
    full: bool,
    finish: fn(Fields) -> serde_json::Result<T>,
}

impl<'de, T> Visitor<'de> for BlockVisitor<T> {
    type Value = T;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a Notion block object")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<T, M::Error> {
        fn read<'de, M: MapAccess<'de>, T: Deserialize<'de>>(
            map: &mut M,
            slot: &mut Option<T>,
            key: &'static str,
        ) -> Result<(), M::Error> {
            if slot.is_some() {
                return Err(M::Error::duplicate_field(key));
            }
            *slot = Some(map.next_value()?);
            Ok(())
        }

        let mut fields = Fields::default();
        while let Some(key) = map.next_key::<String>()? {
            // Even an ignored extra field rules out an ID-only response.
            fields.has_content |= !matches!(key.as_str(), "object" | "id");
            match key.as_str() {
                "type" => read(&mut map, &mut fields.tag, "type")?,
                "object" if self.full => read(&mut map, &mut fields.object, "object")?,
                "id" if self.full => read(&mut map, &mut fields.id, "id")?,
                "has_children" if self.full => {
                    read(&mut map, &mut fields.has_children, "has_children")?
                }
                "in_trash" if self.full => read(&mut map, &mut fields.in_trash, "in_trash")?,
                name if BlockKind::is_payload(name) => {
                    if fields.payloads.insert(key, map.next_value()?).is_some() {
                        return Err(M::Error::custom("duplicate block payload"));
                    }
                }
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        (self.finish)(fields).map_err(M::Error::custom)
    }
}

impl<'de> Deserialize<'de> for Block {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_map(BlockVisitor {
            full: true,
            finish: Fields::into_block,
        })
    }
}

impl<'de> Deserialize<'de> for ChildBlock {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_map(BlockVisitor {
            full: true,
            finish: |fields| {
                if fields.id.as_ref().is_some_and(|id| id.trim().is_empty()) {
                    return Err(serde_json::Error::custom("empty child block ID"));
                }
                if !fields.has_content
                    && fields.object.as_deref() == Some("block")
                    && let Some(id) = fields.id
                {
                    return Ok(Self::Partial(id));
                }
                // A missing flag must not silently prune an entire subtree.
                if fields.has_children.is_none() {
                    return Err(serde_json::Error::missing_field("has_children"));
                }
                fields.into_block().map(|block| Self::Full(Box::new(block)))
            },
        })
    }
}

impl<'de> Deserialize<'de> for BlockKind {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_map(BlockVisitor {
            full: false,
            finish: |fields| Self::decode(&fields),
        })
    }
}

// Share one list of variants between the public API and its map-only decoder.
// The legacy transcription wire format has its own tag/payload pair, not two
// independent aliases that also accept mismatched keys.
macro_rules! block_kinds {
    ($(
        #[doc = $doc:literal]
        $variant:ident $(($marker:ident))? $({ #[doc = $field_doc:literal] $key:ident: $payload:ty, })?,
    )*) => {
        /// Notion puts the payload under a key matching `type`. This enum can also
        /// be deserialized on its own when the block ID is stored separately.
        #[derive(Clone, Debug, PartialEq)]
        pub enum BlockKind {
            $(#[doc = $doc] $variant $({ #[doc = $field_doc] $key: $payload })?,)*
            /// A new discriminator should not prevent reading the rest of a page.
            Unknown,
        }

        impl BlockKind {
            fn is_payload(key: &str) -> bool {
                matches!(key, "transcription" $( $(| stringify!($key))? $(| stringify!($marker))? )*)
            }

            fn decode(fields: &Fields) -> serde_json::Result<Self> {
                let tag = fields.tag.as_deref().ok_or_else(|| serde_json::Error::missing_field("type"))?;
                Ok(match tag {
                    $(
                        $(stringify!($key) => Self::$variant { $key: fields.payload(stringify!($key))? },)?
                        $(stringify!($marker) => {
                            fields.payload::<BTreeMap<String, IgnoredAny>>(stringify!($marker))?;
                            Self::$variant
                        },)?
                    )*
                    "transcription" => Self::MeetingNotes {
                        meeting_notes: fields.payload("transcription")?,
                    },
                    _ => Self::Unknown,
                })
            }
        }
    };
}

block_kinds! {
    /// A paragraph, also used as a label inside a tab.
    Paragraph {
        /// Body text or tab label and optional icon.
        paragraph: TextWithIcon,
    },
    /// A level-one heading.
    Heading1 {
        /// Heading text, color, and toggle behavior.
        heading_1: Heading,
    },
    /// A level-two heading.
    Heading2 {
        /// Heading text, color, and toggle behavior.
        heading_2: Heading,
    },
    /// A level-three heading.
    Heading3 {
        /// Heading text, color, and toggle behavior.
        heading_3: Heading,
    },
    /// A level-four heading.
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
    Divider(divider),
    /// A trail of ancestor pages.
    Breadcrumb(breadcrumb),
    /// An index derived from page headings.
    TableOfContents {
        /// Index display color.
        table_of_contents: TableOfContents,
    },
    /// A tabbed container whose paragraph children label individual tabs.
    Tab(tab),
    /// A horizontal group of columns.
    ColumnList(column_list),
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
    MeetingNotes {
        /// Title, processing status, and related block IDs.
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
}

wire::payloads! {
    /// Text and block color shared by bullets, quotes, and toggles.
    pub struct TextBlock {
        /// Inline content in reading order.
        pub rich_text: Vec<RichText>,
        /// Foreground or background color of the block.
        #[serde(default)]
        pub color: Color,
    }

    /// A paragraph or callout, including the optional icon of a tab label.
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

    /// A task with a checkbox and a rich text label.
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
    pub struct Template {
        /// Inline content in reading order.
        pub rich_text: Vec<RichText>,
    }

    /// A shared subtree or a reference to its source.
    pub struct SyncedBlock {
        /// `None` for the original block, otherwise a pointer to the original.
        pub synced_from: Option<BlockReference>,
    }

    /// A reference to another block without its contents.
    pub struct BlockReference {
        /// ID of the referenced block.
        pub block_id: String,
    }

    /// The visible title of a nested page or database.
    pub struct Child {
        /// Title shown for the linked child.
        pub title: String,
    }

    /// Source text and display options for a code block.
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
    pub struct TableOfContents {
        /// Foreground or background color of the block.
        pub color: Color,
    }

    /// Layout of one child of a column list.
    pub struct Column {
        /// Absent for an equally sized column.
        #[serde(default, deserialize_with = "width_ratio")]
        pub width_ratio: Option<f64>,
    }
}

wire::tokens! {
    /// The style of an ordered list marker.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ListFormat {
        /// Decimal numerals.
        Numbers,
        /// Alphabetic markers.
        Letters,
        /// Roman numerals.
        Roman,
    }
}

fn width_ratio<'de, D: Deserializer<'de>>(input: D) -> Result<Option<f64>, D::Error> {
    Ok(Option::<wire::Real>::deserialize(input)?.map(|n| n.0))
}

wire::payloads! {
    /// The resource referenced by a link-to-page block.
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
    pub struct TableRow {
        /// Each cell is a sequence of runs. Empty cells retain their position.
        pub cells: Vec<Vec<RichText>>,
    }

    /// Meeting metadata and links to generated content.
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
    pub struct MeetingBlocks {
        /// Block containing the generated summary.
        pub summary_block_id: Option<String>,
        /// Block containing meeting notes.
        pub notes_block_id: Option<String>,
        /// Block containing the transcript.
        pub transcript_block_id: Option<String>,
    }

    /// Display information for a custom block or custom page.
    pub struct CustomBlock {
        /// Display title of the custom block or page.
        pub title: String,
        /// ID of the custom definition when supplied.
        pub definition_id: Option<String>,
    }

    /// An embedded or bookmarked resource and its caption.
    pub struct Bookmark {
        /// Destination of the bookmark or embed.
        pub url: String,
        /// Caption runs in reading order.
        #[serde(default)]
        pub caption: Vec<RichText>,
    }

    /// Details Notion supplies in place of a block it cannot expose.
    pub struct Unsupported {
        /// Original block type, if disclosed by Notion.
        pub block_type: Option<String>,
    }
}
