//! Read the content of [Notion blocks](https://developers.notion.com/reference/block)
//! without an API client. These types model response data used for rendering,
//! not write requests or the entire Notion API. The separate [`elmethis`]
//! module models resolved JSON Render components, not Notion responses.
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
pub mod elmethis;
mod media;
mod rich_text;
mod wire;

#[cfg(test)]
mod tests;

pub use block::*;
pub use media::*;
pub use rich_text::*;
