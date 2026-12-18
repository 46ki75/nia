use std::sync::LazyLock;

use parsec_url::Url;

use crate::elmethis::{
    Component, CssColor, IconProps, KatexProps, LinkTextProps, NonEmptyString, RichTextDecoration,
    RichTextProps,
};
use crate::{Color, Mention, RichText, RichTextKind};

/// Converts a Notion `rich_text` array into one resolved Elmethis component per
/// run, in source order. The caller supplies element IDs and tree structure.
///
/// Text and mentions use [`RichText::plain_text`] and link to [`RichText::href`]
/// when available. Equations use their LaTeX source and custom emoji use their
/// image and name. Links and images accept HTTP(S) URLs and relative references.
/// Accepted references are trimmed but not resolved or rewritten.
/// Invalid destinations and unknown runs fall back to `plain_text`.
/// Only `RichText` components carry decorations and colors. Colors use CSS
/// names such as `blue`. For themeable text and highlights, use
/// [`convert_rich_texts_with_elmethis_colors`].
///
/// ```
/// use nia::{RichText, convert_rich_texts};
///
/// let items: Vec<RichText> = serde_json::from_str(r#"[
///     {"type":"text", "text":{"content":"See "}, "plain_text":"See "},
///     {"type":"mention", "mention":{"type":"page"}, "plain_text":"Notes", "href":"/notes"}
/// ]"#)?;
/// assert_eq!(serde_json::to_value(convert_rich_texts(&items))?, serde_json::json!([
///     {"type":"RichText", "props":{"text":"See "}},
///     {"type":"LinkText", "props":{"text":"Notes", "href":"/notes"}}
/// ]));
/// # Ok::<(), serde_json::Error>(())
/// ```
pub fn convert_rich_texts(items: &[RichText]) -> Vec<Component> {
    items
        .iter()
        .map(|item| convert_run(item, ColorStyle::Named))
        .collect()
}

/// Like [`convert_rich_texts`], but uses Notion color variables from
/// `@elmethis/core/tokens.css` instead of CSS color names.
///
/// For example, `blue` sets `color` to `var(--elmethis-color-notion-blue)` and
/// `blue_background` sets `backgroundColor` to `var(--elmethis-color-notion-blue-surface)`.
/// Default and unknown colors leave both properties unset.
pub fn convert_rich_texts_with_elmethis_colors(items: &[RichText]) -> Vec<Component> {
    items
        .iter()
        .map(|item| convert_run(item, ColorStyle::Elmethis))
        .collect()
}

#[derive(Clone, Copy)]
enum ColorStyle {
    Named,
    Elmethis,
}

fn convert_run(item: &RichText, style: ColorStyle) -> Component {
    let fallback = || rich_text(item, style);
    match &item.kind {
        RichTextKind::Equation { equation } => Component::Katex(KatexProps {
            expression: equation.expression.clone(),
        }),
        RichTextKind::Mention {
            mention: Mention::CustomEmoji { custom_emoji },
        } => component_url(&custom_emoji.url).map_or_else(fallback, |src| {
            Component::Icon(IconProps {
                src,
                alt: Some(custom_emoji.name.clone()),
            })
        }),
        RichTextKind::Text { .. } | RichTextKind::Mention { .. } => item
            .href
            .as_deref()
            .and_then(component_url)
            .map_or_else(fallback, |href| {
                Component::LinkText(LinkTextProps {
                    text: item.plain_text.clone(),
                    href,
                    favicon: None,
                })
            }),
        RichTextKind::Unknown => fallback(),
    }
}

fn component_url(value: &str) -> Option<NonEmptyString> {
    // Elmethis uses this HTTPS base only to validate relative references.
    static BASE: LazyLock<Url> =
        LazyLock::new(|| Url::parse("https://example.org/").expect("valid HTTPS base"));

    // JavaScript trim() includes U+FEFF but excludes U+0085, unlike Rust's trim().
    let value =
        value.trim_matches(|c: char| c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace()));
    // Follow the URL Standard, not a specific runtime's Unicode tables.
    // Keep the trimmed reference so the renderer resolves it in its own context.
    let url = Url::parse_with_base(value, &BASE).ok()?;
    if !matches!(url.protocol(), "http:" | "https:") {
        return None;
    }
    NonEmptyString::try_from(value.to_owned()).ok()
}

fn rich_text(item: &RichText, style: ColorStyle) -> Component {
    use RichTextDecoration::*;

    let annotations = item.annotations;
    let decoration: Vec<_> = [
        (annotations.bold, Bold),
        (annotations.italic, Italic),
        (annotations.underline, Underline),
        (annotations.strikethrough, Strikethrough),
        (annotations.code, Code),
    ]
    .into_iter()
    .filter_map(|(enabled, style)| enabled.then_some(style))
    .collect();
    let (color, background_color) = colors(annotations.color, style);
    Component::RichText(RichTextProps {
        text: item.plain_text.clone(),
        decoration: (!decoration.is_empty()).then_some(decoration),
        ruby: None,
        color,
        background_color,
    })
}

fn colors(color: Color, style: ColorStyle) -> (Option<CssColor>, Option<CssColor>) {
    use Color::*;

    let css = |name: &str, suffix: &str| {
        let value = match style {
            ColorStyle::Named => name.to_owned(),
            ColorStyle::Elmethis => format!("var(--elmethis-color-notion-{name}{suffix})"),
        };
        Some(CssColor::try_from(value).expect("built-in colors match the Elmethis schema"))
    };
    let text = |name| (css(name, ""), None);
    let background = |name| (None, css(name, "-surface"));
    match color {
        Default | DefaultBackground | Unknown => (None, None),
        Gray => text("gray"),
        Brown => text("brown"),
        Orange => text("orange"),
        Yellow => text("yellow"),
        Green => text("green"),
        Blue => text("blue"),
        Purple => text("purple"),
        Pink => text("pink"),
        Red => text("red"),
        GrayBackground => background("gray"),
        BrownBackground => background("brown"),
        OrangeBackground => background("orange"),
        YellowBackground => background("yellow"),
        GreenBackground => background("green"),
        BlueBackground => background("blue"),
        PurpleBackground => background("purple"),
        PinkBackground => background("pink"),
        RedBackground => background("red"),
    }
}
