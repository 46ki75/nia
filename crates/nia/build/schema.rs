//! Elmethis's JSON Schema subset. Reject unknown keywords: a new constraint
//! can narrow the set of valid inputs even when the Rust field type is unchanged.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    #[serde(rename = "$schema")]
    _schema: String,
    #[serde(rename = "$id")]
    _id: String,
    #[serde(rename = "title")]
    _title: String,
    #[serde(rename = "$defs")]
    definitions: BTreeMap<String, Object>,
    #[serde(rename = "oneOf")]
    variants: Vec<Object>,
}

impl Catalog {
    pub fn components(&self) -> impl Iterator<Item = (&str, &str, &Object)> {
        self.variants.iter().map(|variant| {
            let name = variant.tag("type");
            let doc = variant
                .description
                .as_deref()
                .expect("component description");
            assert_eq!(variant.properties.len(), 2, "unexpected fields on {name}");
            assert!(variant.required.contains("props"));
            let props = &variant.properties["props"];
            let path = props["$ref"].as_str().expect("props reference");
            assert_eq!(*props, json!({"$ref": path}));
            let key = path
                .strip_prefix("#/$defs/")
                .expect("local props reference");
            let definition = self
                .definitions
                .get(key)
                .unwrap_or_else(|| panic!("unresolved {name}.props: {path}"));
            (name, doc, definition)
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Object {
    r#type: String,
    additional_properties: bool,
    description: Option<String>,
    #[serde(default)]
    pub required: BTreeSet<String>,
    properties: BTreeMap<String, Value>,
}

impl Object {
    fn validate(&self) {
        assert_eq!(self.r#type, "object");
        assert!(!self.additional_properties, "expected closed object");
        for key in &self.required {
            assert!(
                self.properties.contains_key(key),
                "undefined required key: {key}"
            );
        }
    }

    pub fn tag(&self, key: &str) -> &str {
        self.validate();
        assert!(self.required.contains(key), "missing discriminator {key}");
        let tag = &self.properties[key];
        let value = tag["const"].as_str().expect("string discriminator");
        assert_eq!(*tag, json!({"type": "string", "const": value}));
        value
    }

    pub fn fields(&self, owner: &str, tagged: bool) -> impl Iterator<Item = (&str, Property)> {
        self.validate();
        self.properties.iter().filter_map(move |(key, value)| {
            if tagged && key == "kind" {
                return None;
            }
            let field = Property::deserialize(value).unwrap_or_else(|err| {
                panic!("unsupported schema for {owner}.{key}: {value} ({err})")
            });
            Some((key.as_str(), field))
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NumericLiteral {
    pub r#type: String,
    #[serde(rename = "const")]
    pub value: u8,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Property {
    Boolean {},
    String {
        #[serde(rename = "enum")]
        values: Option<Vec<String>>,
        min_length: Option<u64>,
        pattern: Option<String>,
    },
    Number {
        exclusive_minimum: u64,
    },
    Integer {
        exclusive_minimum: u64,
        maximum: u64,
    },
    Array {
        items: Box<Property>,
    },
    #[serde(untagged)]
    Union {
        one_of: Vec<Object>,
    },
    #[serde(untagged)]
    Levels {
        any_of: Vec<NumericLiteral>,
    },
}
