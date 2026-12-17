//! Resolved `{type, props}` pairs from the [Elmethis block catalog](https://github.com/46ki75/elmethis/tree/main/packages/json-render#static-json-schema).
//!
//! These are literal component props, not a full spec with children, slots,
//! or expressions. The schema does not capture runtime checks such as URL
//! protocols or the choice between `Html.html` and `Html.src`.
//!
//! Heading levels and dimensions accept whole JSON numbers such as `2.0`
//! or `1e2` within their respective ranges and serialize as integers. To check
//! fractional digits and token types exactly, deserialize directly from JSON.
//! A pre-parsed [`serde_json::Value`] or an enclosing Serde `flatten` or
//! `untagged` decoder may already have rounded numbers or replaced them with
//! special single-key objects under `serde_json`'s `arbitrary_precision` feature.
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

use serde::de::{DeserializeSeed, Error as _, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

pub use scalar::{CssColor, Dimension, NonEmptyString, PositiveNumber};

// Optional properties may be absent, but the schema doesn't allow explicit null.
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

macro_rules! object {
    ($(tag = $tag:literal,)? $(#[$attr:meta])* pub $kind:ident $name:ident { $($fields:tt)* }) => {
        #[derive(Clone, Debug, PartialEq, Serialize)]
        $(#[serde(tag = $tag)])?
        $(#[$attr])*
        pub $kind $name { $($fields)* }

        crate::wire::object_decoder! {
            $name, &[$($tag)?],
            $(#[serde(tag = $tag)])?
            $(#[$attr])*
            $kind { $($fields)* }
        }
    };
}

// Stream props when the type is known so errors retain document positions.
// Only defer props that precede the type, preserving their numeric tokens.
struct Props<'a>(&'a str);

impl<'de> Deserialize<'de> for Component {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct ComponentVisitor;
        impl<'de> Visitor<'de> for ComponentVisitor {
            type Value = Component;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an Elmethis component object")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Component, M::Error> {
                let mut name = None;
                let mut pending: Option<crate::wire::Json> = None;
                let mut component = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "type" if name.is_some() => return Err(M::Error::duplicate_field("type")),
                        "type" => name = Some(map.next_value::<String>()?),
                        "props" if pending.is_some() || component.is_some() => {
                            return Err(M::Error::duplicate_field("props"));
                        }
                        "props" => match name.as_deref() {
                            Some(tag) => component = Some(map.next_value_seed(Props(tag))?),
                            None => pending = Some(map.next_value()?),
                        },
                        _ => return Err(M::Error::unknown_field(&key, &["type", "props"])),
                    }
                }
                let name = name.ok_or_else(|| M::Error::missing_field("type"))?;
                if let Some(props) = pending {
                    return props
                        .decode("props", Props(&name))
                        .map_err(M::Error::custom);
                }
                component.ok_or_else(|| M::Error::missing_field("props"))
            }
        }
        d.deserialize_map(ComponentVisitor)
    }
}

macro_rules! string_enum {
    ($name:ident { $($variant:ident = $wire:literal,)* }) => {
        #[doc = concat!("Allowed values for `", stringify!($name), "`.")]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
        pub enum $name { $(#[doc = $wire] #[serde(rename = $wire)] $variant,)* }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                match String::deserialize(d)?.as_str() {
                    $($wire => Ok(Self::$variant),)*
                    other => Err(serde::de::Error::unknown_variant(other, &[$($wire,)*])),
                }
            }
        }
    };
}

macro_rules! numeric_enum {
    ($name:ident { $($variant:ident = $n:literal,)* }) => {
        /// Heading levels supported by the catalog.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(try_from = "scalar::Integer", into = "u8")]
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
                Self::try_from(scalar::Integer::try_from(value)?)
            }
        }

        impl TryFrom<scalar::Integer> for $name {
            type Error = &'static str;
            fn try_from(value: scalar::Integer) -> Result<Self, Self::Error> {
                match u8::try_from(value.0) {
                    $(Ok($n) => Ok(Self::$variant),)*
                    _ => Err(concat!("invalid ", stringify!($name))),
                }
            }
        }
    };
}

include!(concat!(env!("OUT_DIR"), "/elmethis.rs"));
