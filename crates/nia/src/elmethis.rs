//! Resolved `{type, props}` pairs from the [Elmethis block catalog](https://github.com/46ki75/elmethis/tree/main/packages/json-render#static-json-schema).
//!
//! These are literal component props, not a full spec with children, slots,
//! or expressions. The schema does not capture runtime checks such as URL
//! protocols or the choice between `Html.html` and `Html.src`.
//!
//! Heading levels and dimensions accept whole JSON numbers such as `2.0`
//! or `1e2` within their respective ranges and serialize as integers.
//!
//! ```
//! use nia::elmethis::{Component, HeadingLevel, HeadingProps};
//!
//! let heading = Component::Heading(HeadingProps {
//!     level: HeadingLevel::Level2,
//!     text: Some("Field notes".into()),
//! });
//! assert_eq!(serde_json::to_value(heading)?, serde_json::json!({
//!     "type": "Heading", "props": {"level": 2, "text": "Field notes"}
//! }));
//! # Ok::<(), serde_json::Error>(())
//! ```

mod scalar;

use serde::{Deserialize, Deserializer, Serialize};

pub use scalar::{CssColor, Dimension, NonEmptyString, PositiveNumber};

// Optional properties may be absent, but the schema doesn't allow explicit null.
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

// Serde derives also accept positional arrays. Use the same fields for the
// public type and a map-only decoder so [] cannot stand in for DividerProps.
macro_rules! object {
    ($target:literal, $(#[$attr:meta])* pub $kind:ident $name:ident { $($fields:tt)* }) => {
        #[derive(Clone, Debug, PartialEq, Serialize)]
        $(#[$attr])*
        pub $kind $name { $($fields)* }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct Object;
                impl<'de> serde::de::Visitor<'de> for Object {
                    type Value = $name;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str(concat!("a ", $target, " object"))
                    }
                    fn visit_map<M: serde::de::MapAccess<'de>>(self, map: M) -> Result<$name, M::Error> {
                        #[derive(Deserialize)]
                        #[serde(remote = $target)]
                        $(#[$attr])*
                        $kind Wire { $($fields)* }
                        Wire::deserialize(serde::de::value::MapAccessDeserializer::new(map))
                    }
                }
                d.deserialize_map(Object)
            }
        }
    };
}

macro_rules! numeric_enum {
    ($name:ident { $($variant:ident = $n:literal,)* }) => {
        /// Heading levels supported by the catalog.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(try_from = "serde_json::Number", into = "u8")]
        #[repr(u8)]
        pub enum $name {
            $(#[doc = stringify!($n)] $variant = $n,)*
        }

        impl From<$name> for u8 {
            fn from(value: $name) -> u8 { value as u8 }
        }

        impl TryFrom<serde_json::Number> for $name {
            type Error = &'static str;
            fn try_from(value: serde_json::Number) -> Result<Self, Self::Error> {
                match u8::try_from(scalar::integer(value)?) {
                    $(Ok($n) => Ok(Self::$variant),)*
                    _ => Err(concat!("invalid ", stringify!($name))),
                }
            }
        }
    };
}

include!(concat!(env!("OUT_DIR"), "/elmethis.rs"));
