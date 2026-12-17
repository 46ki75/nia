use serde::Deserialize;

use crate::{CustomEmoji, Link};

/// A [rich text run](https://developers.notion.com/reference/rich-text).
/// Even mentions and equations have a plain-text representation in responses.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct RichText {
    /// Display text, including the fallback for non-text runs.
    pub plain_text: String,
    /// Resolved link destination supplied by Notion, if any.
    pub href: Option<String>,
    /// Formatting applied to this run.
    #[serde(default)]
    pub annotations: Annotations,
    /// Source content of the run.
    #[serde(flatten)]
    pub kind: RichTextKind,
}

/// The inline payload associated with a [`RichText`] run.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RichTextKind {
    /// Literal text with optional link metadata.
    Text {
        /// Text content and its original link.
        text: Text,
    },
    /// An inline reference, date, or custom emoji.
    Mention {
        /// Kind of reference embedded in the run.
        mention: Mention,
    },
    /// An inline mathematical expression.
    Equation {
        /// Expression to typeset inline.
        equation: Equation,
    },
    /// An unfamiliar run; [`RichText::plain_text`] remains available.
    #[serde(other)]
    Unknown,
}

/// Literal text, optionally linked to a URL.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Text {
    /// Text before applying annotations.
    pub content: String,
    /// Link explicitly attached to this text.
    pub link: Option<Link>,
}

/// A mathematical expression used inline or as a standalone block.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Equation {
    /// LaTeX source without math delimiters.
    pub expression: String,
}

/// Most mentions render through the run's `plain_text` and `href`. Custom
/// emoji additionally supply the image to show in place of the text.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Mention {
    /// A workspace user.
    User,
    /// A Notion page.
    Page,
    /// A Notion database.
    Database,
    /// A date or date range.
    Date,
    /// A reference to a link preview.
    LinkPreview,
    /// A URL displayed as a mention.
    LinkMention,
    /// A placeholder resolved when a template is used.
    TemplateMention,
    /// An emoji defined by the workspace.
    CustomEmoji {
        /// Workspace emoji to display instead of the fallback text.
        custom_emoji: CustomEmoji,
    },
    /// An unrecognized mention kind.
    #[serde(other)]
    Unknown,
}

/// Inline formatting. Omitted flags default to `false`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Annotations {
    /// Apply bold weight.
    pub bold: bool,
    /// Apply italic styling.
    pub italic: bool,
    /// Draw a line through the text.
    pub strikethrough: bool,
    /// Draw a line below the text.
    pub underline: bool,
    /// Use inline code styling.
    pub code: bool,
    /// Foreground or background override for this run.
    pub color: Color,
}

/// A Notion color token for a block or inline run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Color {
    /// Inherit the default foreground color.
    #[default]
    Default,
    /// Gray text.
    Gray,
    /// Brown text.
    Brown,
    /// Orange text.
    Orange,
    /// Yellow text.
    Yellow,
    /// Green text.
    Green,
    /// Blue text.
    Blue,
    /// Purple text.
    Purple,
    /// Pink text.
    Pink,
    /// Red text.
    Red,
    /// Use the default background color.
    DefaultBackground,
    /// Gray background.
    GrayBackground,
    /// Brown background.
    BrownBackground,
    /// Orange background.
    OrangeBackground,
    /// Yellow background.
    YellowBackground,
    /// Green background.
    GreenBackground,
    /// Blue background.
    BlueBackground,
    /// Purple background.
    PurpleBackground,
    /// Pink background.
    PinkBackground,
    /// Red background.
    RedBackground,
    /// An unrecognized foreground or background token.
    #[serde(other)]
    Unknown,
}
