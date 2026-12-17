//! JSON shape checks shared by the Notion and Elmethis decoders.

use std::fmt;

use serde::de::{DeserializeSeed, Error as _, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{Number, Value, value::RawValue};

const RAW: &str = "$serde_json::private::RawValue";
const NUMBER: &str = "$serde_json::private::Number";

// Request the original JSON token, as RawValue does. Serde's flatten and
// untagged instead call visit_newtype_struct with an already buffered value.
pub(crate) struct Json(Box<RawValue>);

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Token;
        impl<'de> Visitor<'de> for Token {
            type Value = Json;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a JSON value")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Json, M::Error> {
                // Raw JSON and arbitrary-precision Number deserializers both
                // supply a single string entry containing the original token.
                let Some((key, token)) = map.next_entry::<String, String>()? else {
                    return Err(M::Error::custom("missing JSON token"));
                };
                if !matches!(key.as_str(), RAW | NUMBER) || map.next_key::<String>()?.is_some() {
                    return Err(M::Error::custom("invalid JSON token"));
                }
                RawValue::from_string(token)
                    .map(Json)
                    .map_err(M::Error::custom)
            }

            fn visit_newtype_struct<D: Deserializer<'de>>(self, d: D) -> Result<Json, D::Error> {
                let Buffered(value) = Buffered::deserialize(d)?;
                Json::from_value(value)
            }

            // Number forwards the newtype request to deserialize_any, which
            // uses primitive callbacks whenever they preserve the value.
            fn visit_u64<E: serde::de::Error>(self, n: u64) -> Result<Json, E> {
                Json::from_value(n)
            }
            fn visit_i64<E: serde::de::Error>(self, n: i64) -> Result<Json, E> {
                Json::from_value(n)
            }
            fn visit_u128<E: serde::de::Error>(self, n: u128) -> Result<Json, E> {
                Json::from_value(n)
            }
            fn visit_i128<E: serde::de::Error>(self, n: i128) -> Result<Json, E> {
                Json::from_value(n)
            }
            fn visit_f64<E: serde::de::Error>(self, n: f64) -> Result<Json, E> {
                Json::from_value(n)
            }
        }
        input.deserialize_newtype_struct(RAW, Token)
    }
}

impl Json {
    fn from_value<E: serde::de::Error>(value: impl serde::Serialize) -> Result<Self, E> {
        serde_json::value::to_raw_value(&value)
            .map(Self)
            .map_err(E::custom)
    }

    pub(crate) fn decode<'a, S: DeserializeSeed<'a>>(
        &'a self,
        field: &str,
        seed: S,
    ) -> serde_json::Result<S::Value> {
        // serde_json treats a trailing 'at line N column M' as a location in
        // the outer document. Label the nested location so the enclosing map
        // reports its own position instead.
        seed.deserialize(&mut serde_json::Deserializer::from_str(self.0.get()))
            .map_err(|e| serde_json::Error::custom(format_args!("{e} (within `{field}`)")))
    }

    pub(crate) fn number(&self) -> serde_json::Result<&str> {
        let token = self.0.get();
        if matches!(token.as_bytes().first(), Some(b'-' | b'0'..=b'9')) {
            Ok(token)
        } else {
            Err(serde_json::Error::custom("expected a JSON number"))
        }
    }
}

// Value::deserialize merges duplicate keys and interprets a user-provided
// RawValue key as JSON syntax. Build the tree explicitly on the buffered path.
struct Buffered(Value);

impl<'de> Deserialize<'de> for Buffered {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Tree;
        impl<'de> Visitor<'de> for Tree {
            type Value = Buffered;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a buffered JSON value")
            }
            fn visit_bool<E>(self, v: bool) -> Result<Buffered, E> {
                Ok(Buffered(v.into()))
            }
            fn visit_unit<E>(self) -> Result<Buffered, E> {
                Ok(Buffered(Value::Null))
            }
            fn visit_str<E>(self, v: &str) -> Result<Buffered, E> {
                Ok(Buffered(v.into()))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Buffered, E> {
                Ok(Buffered(v.into()))
            }
            fn visit_u64<E>(self, v: u64) -> Result<Buffered, E> {
                Ok(Buffered(v.into()))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Buffered, E> {
                Number::from_f64(v)
                    .map(|n| Buffered(n.into()))
                    .ok_or_else(|| E::custom("non-finite number"))
            }
            fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Buffered, S::Error> {
                let mut values = Vec::new();
                while let Some(Buffered(value)) = seq.next_element()? {
                    values.push(value);
                }
                Ok(Buffered(Value::Array(values)))
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Buffered, M::Error> {
                let mut values = serde_json::Map::new();
                while let Some((key, Buffered(value))) = map.next_entry()? {
                    if values.insert(key, value).is_some() {
                        return Err(M::Error::custom("duplicate JSON property"));
                    }
                }
                // arbitrary_precision buffers decimals, -0 and oversized
                // integers as a single entry. Ordinary integers never take
                // this path, so a map claiming to encode one is not a number.
                if values.len() == 1 && values.contains_key(NUMBER) {
                    let number =
                        Number::deserialize(Value::Object(values)).map_err(M::Error::custom)?;
                    if (number.is_u64() || number.is_i64()) && number.to_string() != "-0" {
                        return Err(M::Error::custom("expected a number, found an object"));
                    }
                    return Ok(Buffered(number.into()));
                }
                Ok(Buffered(Value::Object(values)))
            }
        }
        d.deserialize_any(Tree)
    }
}

pub(crate) struct Real(pub f64);

impl<'de> Deserialize<'de> for Real {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let raw = Json::deserialize(input)?;
        let token = raw.number().map_err(D::Error::custom)?;
        let n = token.parse::<f64>().map_err(D::Error::custom)?;
        if !n.is_finite() {
            return Err(D::Error::custom("number out of range"));
        }
        Ok(Self(n))
    }
}

// Serde can otherwise interpret a singleton object as a unit variant or a
// buffered integer as a variant index. Pass unrelated fields through without
// copying their values or discarding duplicate keys.
pub(crate) fn string_tags<'de, M: MapAccess<'de>>(
    map: M,
    tags: &'static [&'static str],
) -> impl MapAccess<'de, Error = M::Error> {
    StringTags {
        map,
        tags,
        reading_tag: false,
    }
}

struct StringTags<M> {
    map: M,
    tags: &'static [&'static str],
    reading_tag: bool,
}

impl<'de, M: MapAccess<'de>> MapAccess<'de> for StringTags<M> {
    type Error = M::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, M::Error> {
        let Some(key) = self.map.next_key::<String>()? else {
            return Ok(None);
        };
        // With arbitrary_precision, Serde buffers a decimal as a one-entry
        // map. It must not pass as a payload with only optional fields.
        if key == NUMBER {
            return Err(serde::de::Error::custom(
                "expected an object, found a number",
            ));
        }
        self.reading_tag = self.tags.contains(&key.as_str());
        seed.deserialize(key.into_deserializer()).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, M::Error> {
        if self.reading_tag {
            seed.deserialize(self.map.next_value::<String>()?.into_deserializer())
        } else {
            self.map.next_value_seed(seed)
        }
    }
}

// Serde's struct and tagged enum derives accept positional arrays. Require a
// map first, then delegate to a remote derive with the public type's fields.
macro_rules! object_decoder {
    ($name:ident, $tags:expr, $(#[$attr:meta])* $kind:ident $body:tt) => {
        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct Object;
                impl<'de> serde::de::Visitor<'de> for Object {
                    type Value = $name;
                    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                        f.write_str(concat!("a ", stringify!($name), " object"))
                    }
                    fn visit_map<M: serde::de::MapAccess<'de>>(self, map: M) -> Result<$name, M::Error> {
                        type Remote = $name;
                        #[derive(serde::Deserialize)]
                        #[serde(remote = "Remote")]
                        $(#[$attr])*
                        $kind Wire $body
                        let map = $crate::wire::string_tags(map, $tags);
                        Wire::deserialize(serde::de::value::MapAccessDeserializer::new(map))
                    }
                }
                d.deserialize_map(Object)
            }
        }
    };
}
pub(crate) use object_decoder;

// Keep Notion's wire-only Serde attributes off the public declarations.
macro_rules! payloads {
    ($(
        $(#[doc = $doc:literal])*
        $(#[derive($($extra:ident),+)])?
        $(#[serde(tag = $tag:literal, rename_all = $case:literal)])?
        pub $kind:ident $name:ident { $(
            $(#[doc = $field_doc:literal])*
            $(#[serde($($attr:tt)*)])?
            $vis:vis $field:ident $(: $ty:ty)? $({ $($data:tt)* })?,
        )* }
    )*) => {$(
        $(#[doc = $doc])*
        #[derive(Clone, Debug, PartialEq $(, $($extra),+)?)]
        pub $kind $name { $(
            $(#[doc = $field_doc])*
            $vis $field $(: $ty)? $({ $($data)* })?,
        )* }
        $crate::wire::object_decoder! {
            $name, &[$($tag)?],
            $(#[serde(tag = $tag, rename_all = $case)])?
            $kind { $(
                $(#[serde($($attr)*)])?
                $field $(: $ty)? $({ $($data)* })?,
            )* }
        }
    )*};
}
pub(crate) use payloads;

// Unlike Elmethis enums, Notion tokens retain a fallback for future strings.
macro_rules! tokens {
    ($(#[$attr:meta])* pub enum $name:ident { $($(#[$doc:meta])* $variant:ident,)* }) => {
        $(#[$attr])*
        pub enum $name {
            $($(#[$doc])* $variant,)*
            /// An unrecognized string token.
            Unknown,
        }
        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                use serde::de::IntoDeserializer;
                type Remote = $name;
                #[derive(serde::Deserialize)]
                #[serde(remote = "Remote", rename_all = "snake_case")]
                enum Wire { $($variant,)* #[serde(other)] Unknown }
                Wire::deserialize(<String as serde::Deserialize>::deserialize(d)?.into_deserializer())
            }
        }
    };
}
pub(crate) use tokens;
