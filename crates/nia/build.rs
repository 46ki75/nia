//! Generate the Elmethis component and props declarations from the local schema.

#[path = "build/schema.rs"]
mod schema;

use std::{env, fs, path::PathBuf};

use heck::{ToSnakeCase, ToUpperCamelCase};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use schema::{Catalog, Object, Property};

const SCHEMA: &str = "schemas/elmethis-block-component.schema.json";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed={SCHEMA}");
    let catalog: Catalog = serde_json::from_slice(&fs::read(SCHEMA)?)?;
    let mut types = Types::default();
    let mut variants = Vec::new();
    for (name, doc, props) in catalog.components() {
        let fields = types.fields(name, props, false);
        let default = props
            .required
            .is_empty()
            .then(|| quote!(#[derive(Default)]));
        let variant = format_ident!("{name}");
        let ty = format_ident!("{name}Props");
        let target = ty.to_string();
        types.items.extend(quote! {
            object! {
                #target, #[doc = #doc] #default
                #[serde(deny_unknown_fields)]
                pub struct #ty { #fields }
            }
        });
        variants.push(quote!(#[doc = #doc] #variant(#ty)));
    }
    let items = types.items;
    let pattern = types.color_pattern.expect("catalog color pattern");
    let max = types.dimension_max.expect("catalog dimension maximum");
    let generated = quote! {
        const COLOR_PATTERN: &str = #pattern;
        const DIMENSION_MAX: u64 = #max;
        object! {
            "Component",
            /// A resolved Elmethis component paired with its own props.
            #[serde(tag = "type", content = "props", deny_unknown_fields)]
            pub enum Component { #(#variants,)* }
        }
        #items
    };
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    fs::write(out.join("elmethis.rs"), generated.to_string())?;
    Ok(())
}

#[derive(Default)]
struct Types {
    items: TokenStream,
    color_pattern: Option<String>,
    dimension_max: Option<u64>,
}

impl Types {
    fn fields(&mut self, owner: &str, object: &Object, tagged: bool) -> TokenStream {
        let mut fields = TokenStream::new();
        for (key, schema) in object.fields(owner, tagged) {
            let ty = self.field_type(&format!("{owner}{}", key.to_upper_camel_case()), schema);
            // Allow catalog keys that are Rust keywords, such as `type` and `loop`.
            let field = format_ident!("r#{}", key.to_snake_case());
            let public = (!tagged).then(|| quote!(pub));
            let doc = format!("The `{key}` property.");
            let (attr, ty) = if object.required.contains(key) {
                (quote!(), ty)
            } else {
                (
                    quote!(#[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]),
                    quote!(Option<#ty>),
                )
            };
            fields.extend(quote! {
                #[doc = #doc]
                #[serde(rename = #key)]
                #attr
                #public #field: #ty,
            });
        }
        fields
    }

    fn field_type(&mut self, name: &str, schema: Property) -> TokenStream {
        use Property::*;
        let ty = format_ident!("{name}");
        match schema {
            Boolean {} => return quote!(bool),
            Number {
                exclusive_minimum: 0,
            } => return quote!(PositiveNumber),
            Integer {
                exclusive_minimum: 0,
                maximum,
            } => {
                assert_eq!(
                    *self.dimension_max.get_or_insert(maximum),
                    maximum,
                    "inconsistent dimension maximum for {name}"
                );
                return quote!(Dimension);
            }
            Array { items } => {
                let item = self.field_type(name, *items);
                return quote!(Vec<#item>);
            }
            String {
                values,
                min_length,
                pattern,
            } => match (values, min_length, pattern) {
                (None, None, None) => return quote!(String),
                (None, Some(1), None) => return quote!(NonEmptyString),
                (None, None, Some(pattern)) => {
                    assert_eq!(
                        *self.color_pattern.get_or_insert_with(|| pattern.clone()),
                        pattern,
                        "inconsistent color pattern for {name}"
                    );
                    return quote!(CssColor);
                }
                (Some(values), None, None) => {
                    let variants = values.iter().map(|wire| {
                        let variant = format_ident!("{}", wire.to_upper_camel_case());
                        quote!(#[doc = #wire] #[serde(rename = #wire)] #variant)
                    });
                    self.items.extend(quote! {
                        #[doc = concat!("Allowed values for `", stringify!(#ty), "`.")]
                        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
                        pub enum #ty { #(#variants,)* }
                    });
                }
                _ => panic!("unsupported string constraints on {name}"),
            },
            Levels { any_of } => {
                let variants = any_of.iter().map(|literal| {
                    assert_eq!(literal.r#type, "number");
                    let n = literal.value;
                    let variant = format_ident!("Level{n}");
                    quote!(#variant = #n)
                });
                self.items
                    .extend(quote!(numeric_enum!(#ty { #(#variants,)* });));
            }
            Union { one_of } => {
                let variants = one_of
                    .iter()
                    .map(|object| {
                        let kind = object.tag("kind");
                        let variant = format_ident!("{}", kind.to_upper_camel_case());
                        let fields = self.fields(&format!("{name}{variant}"), object, true);
                        quote!(#[doc = #kind] #[serde(rename = #kind)] #variant { #fields })
                    })
                    .collect::<Vec<_>>();
                self.items.extend(quote! {
                    object! {
                        #name,
                        /// A tagged choice of payloads, selected by `kind`.
                        #[serde(tag = "kind", deny_unknown_fields)]
                        pub enum #ty { #(#variants,)* }
                    }
                });
            }
            _ => panic!("unsupported Elmethis property: {name}"),
        }
        quote!(#ty)
    }
}
