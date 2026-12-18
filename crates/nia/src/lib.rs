//! Read the content of [Notion blocks](https://developers.notion.com/reference/block)
//! with any HTTP client. Use [`Client`] to fetch a tree over HTTP, [`fetch_tree`]
//! with an existing source of pages, or deserialize individual responses.
//! These types model rendering data, not write requests. Use [`convert_rich_texts`]
//! to turn inline content into resolved [`elmethis`] JSON Render components.
//!
//! ```
//! use nia::{Block, BlockKind};
//!
//! let block: Block = serde_json::from_str(r#"{
//!     "object": "block", "id": "intro", "has_children": false,
//!     "type": "heading_2",
//!     "heading_2": { "rich_text": [], "color": "default", "is_toggleable": true }
//! }"#)?;
//! let BlockKind::Heading2 { heading_2 } = block.kind else { panic!() };
//! assert!(heading_2.is_toggleable);
//! # Ok::<(), serde_json::Error>(())
//! ```

mod block;
mod client;
mod convert;
pub mod elmethis;
mod media;
mod rich_text;
mod tree;
mod wire;

#[cfg(test)]
mod tests;

pub use block::*;
pub use client::*;
pub use convert::{
    ColorPreset, convert_rich_texts, convert_rich_texts_with_elmethis_colors,
    convert_rich_texts_with_preset,
};
pub use media::*;
pub use rich_text::*;
pub use tree::*;
