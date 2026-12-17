//! Wire contract for resolved Elmethis JSON Render components.

use nia::elmethis::{Component, Dimension, HeadingLevel, NotionCalloutIcon, PositiveNumber};
use serde::Deserialize;
use serde_json::{Number, Value, from_value, json, to_value};

#[test]
fn every_catalog_component_round_trips() -> serde_json::Result<()> {
    let schema: Value = serde_json::from_str(include_str!(
        "../schemas/elmethis-block-component.schema.json"
    ))?;
    for variant in schema["oneOf"].as_array().expect("component variants") {
        let name = &variant["properties"]["type"]["const"];
        let props = match name.as_str().expect("component name") {
            "Heading" => json!({"level": 2}),
            "RichText" => json!({"text": "Title"}),
            "LinkText" => json!({"text": "Notes", "href": "/notes"}),
            "Icon" | "BlockImage" | "File" | "Audio" | "Video" => json!({"src": "/media"}),
            "ToDo" => json!({"label": "Read"}),
            "ContentTab" | "ContentTabLabel" => json!({"value": "0"}),
            "CodeBlock" | "Mermaid" => json!({"code": "example"}),
            "Katex" => json!({"expression": "x"}),
            "Bookmark" => json!({"url": "/notes"}),
            "Html" => json!({"html": "<p>Hello</p>"}),
            _ => json!({}),
        };
        let wire = json!({"type": name, "props": props});
        let component: Component = from_value(wire.clone())?;
        assert_eq!(to_value(component)?, wire);
    }
    Ok(())
}

#[test]
fn exposes_typed_icon_payloads() -> serde_json::Result<()> {
    let component: Component = serde_json::from_str(
        r#"{"type":"NotionCallout","props":{"icon":{"kind":"emoji","emoji":"🌱"}}}"#,
    )?;
    let Component::NotionCallout(props) = component else {
        panic!("expected a NotionCallout")
    };
    assert!(matches!(props.icon, Some(NotionCalloutIcon::Emoji { emoji }) if emoji == "🌱"));
    Ok(())
}

#[test]
fn preserves_nested_variants_and_wire_names() -> serde_json::Result<()> {
    for wire in [
        json!({"type": "NotionCallout", "props": {"icon": {"kind": "image", "src": "/leaf.png"}}}),
        json!({"type": "RichText", "props": {"text": "A", "decoration": ["bold", "kbd"], "backgroundColor": "#abc"}}),
        json!({"type": "Column", "props": {"justify": "space-between", "widthRatio": 0.5}}),
        json!({"type": "Callout", "props": {"type": "note"}}),
        json!({"type": "Video", "props": {"src": "/clip", "loop": true, "autoPlay": false}}),
        json!({"type": "BlockImage", "props": {"src": "/image", "width": 9007199254740991_u64}}),
    ] {
        let component: Component = from_value(wire.clone())?;
        assert_eq!(to_value(component)?, wire);
    }
    Ok(())
}

#[test]
fn accepts_whole_numbers_in_decimal_and_exponent_notation() -> serde_json::Result<()> {
    let heading: Component = serde_json::from_str(r#"{"type":"Heading","props":{"level":2.0}}"#)?;
    assert_eq!(
        to_value(heading)?,
        json!({"type":"Heading","props":{"level":2}})
    );
    let image: Component = serde_json::from_str(
        r#"{"props":{"src":"/img","width":1e2,"height":1.5e1},"type":"BlockImage"}"#,
    )?;
    assert_eq!(
        to_value(image)?,
        json!({"type":"BlockImage","props":{"src":"/img","width":100,"height":15}})
    );
    Ok(())
}

#[test]
fn component_errors_use_document_coordinates() {
    for (wire, expected) in [
        (
            r#"{
"type":"Paragraph",
"props":{"text":0}
}"#,
            (3, 17),
        ),
        (
            r#"{
"type":"Heading",
"props":{"level":0}
}"#,
            (3, 19),
        ),
        (
            r#"{
"props":{"level":0},
"type":"Heading"
}"#,
            (4, 1),
        ),
    ] {
        let error = serde_json::from_str::<Component>(wire).expect_err("invalid props");
        assert_eq!((error.line(), error.column()), expected, "{error}");
    }
}

#[test]
fn nested_decoders_support_serde_buffering() -> serde_json::Result<()> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Item {
        Block(Component),
        Size(Dimension),
    }
    #[derive(serde::Deserialize)]
    struct Wrapper {
        #[serde(flatten)]
        component: Component,
    }

    let wire = r#"{"type":"Heading","props":{"level":2}}"#;
    let Item::Block(block) = serde_json::from_str(wire)? else {
        panic!("expected a heading");
    };
    assert_eq!(block, serde_json::from_str::<Wrapper>(wire)?.component);
    let Item::Size(size) = serde_json::from_str("2.0")? else {
        panic!("expected a dimension");
    };
    assert_eq!(*size.as_ref(), 2);
    for invalid in [
        r#"{"type":"Heading","props":{"level":2,"level":3}}"#,
        r#"{"type":"Heading","props":{"level":{"$serde_json::private::RawValue":"2"}}}"#,
        r#"{"type":"Heading","props":{"level":{"$serde_json::private::Number":"2"}}}"#,
    ] {
        assert!(
            serde_json::from_str::<Wrapper>(invalid).is_err(),
            "{invalid}"
        );
        assert!(serde_json::from_str::<Item>(invalid).is_err(), "{invalid}");
    }
    Ok(())
}

#[test]
fn numeric_fields_reject_objects_that_mimic_serde_json_numbers() {
    for wire in [
        r#"{"type":"Heading","props":{"level":{"$serde_json::private::Number":"2"}}}"#,
        r#"{"props":{"width":{"$serde_json::private::Number":"2"},"src":"/"},"type":"BlockImage"}"#,
        r#"{"props":{"widthRatio":{"$serde_json::private::Number":"1"}},"type":"Column"}"#,
        r#"{"type":"Audio","props":{"src":"/","seekStep":{"$serde_json::private::Number":"1"}}}"#,
    ] {
        assert!(serde_json::from_str::<Component>(wire).is_err(), "{wire}");
    }
}

#[test]
fn large_ratios_and_steps_survive_preparsed_json() -> serde_json::Result<()> {
    for wire in [
        r#"{"type":"Column","props":{"widthRatio":18446744073709551616}}"#,
        r#"{"props":{"src":"/","seekStep":18446744073709551616},"type":"Audio"}"#,
    ] {
        let direct: Component = serde_json::from_str(wire)?;
        assert_eq!(
            from_value::<Component>(serde_json::from_str(wire)?)?,
            direct
        );
    }
    Ok(())
}

#[test]
fn flattened_props_accept_fractional_values() -> serde_json::Result<()> {
    #[derive(serde::Deserialize)]
    struct Wrapper {
        #[serde(flatten)]
        props: nia::elmethis::ColumnProps,
    }
    let wrapper: Wrapper = serde_json::from_str(r#"{"widthRatio":0.35}"#)?;
    assert_eq!(
        wrapper.props.width_ratio.as_ref().map(AsRef::as_ref),
        Some(&0.35)
    );
    Ok(())
}

#[test]
fn fractional_ratios_do_not_depend_on_field_order() -> serde_json::Result<()> {
    for wire in [
        r#"{"props":{"widthRatio":0.35},"type":"Column"}"#,
        r#"{"type":"Column","props":{"widthRatio":0.35}}"#,
    ] {
        let Component::Column(props) = serde_json::from_str(wire)? else {
            panic!("expected a Column");
        };
        assert_eq!(props.width_ratio.as_ref().map(AsRef::as_ref), Some(&0.35));
    }
    Ok(())
}

#[test]
fn fractional_digits_cannot_round_to_a_valid_integer() {
    for wire in [
        r#"{"type":"Heading","props":{"level":2.0000000000000001}}"#,
        r#"{"props":{"src":"/img","width":9007199254740991.1},"type":"BlockImage"}"#,
        r#"{"type":"Heading","props":{"level":20000000000000001e-16}}"#,
    ] {
        assert!(serde_json::from_str::<Component>(wire).is_err(), "{wire}");
    }
}

#[test]
fn numeric_types_deserialize_from_json_numbers() -> serde_json::Result<()> {
    let level = Number::from(2);
    assert_eq!(HeadingLevel::deserialize(&level)?, HeadingLevel::Level2);
    assert_eq!(HeadingLevel::try_from(level), Ok(HeadingLevel::Level2));
    let width = Number::from(640);
    let dimension = Dimension::deserialize(width.clone())?;
    assert_eq!(*dimension.as_ref(), 640);
    assert_eq!(Dimension::try_from(width), Ok(dimension));
    for input in ["0.5", "0.3500", "18446744073709551616", "1e50"] {
        let number: Number = serde_json::from_str(input)?;
        let expected = serde_json::from_str::<PositiveNumber>(input)?;
        assert_eq!(PositiveNumber::deserialize(&number)?, expected);
        assert_eq!(PositiveNumber::deserialize(number)?, expected);
    }
    assert!(PositiveNumber::deserialize(Number::from(-1)).is_err());
    Ok(())
}

#[test]
fn numeric_types_enforce_their_bounds_regardless_of_notation() -> serde_json::Result<()> {
    assert_eq!(
        serde_json::from_str::<HeadingLevel>("6e0")?,
        HeadingLevel::Level6
    );
    for exact in [
        "200e-2",
        "20.00E-1",
        "0.0002e+4",
        "2.000000000000000000000000000000000000000",
    ] {
        assert_eq!(
            serde_json::from_str::<HeadingLevel>(exact)?,
            HeadingLevel::Level2
        );
    }
    let max: Dimension = serde_json::from_str("9007199254740991.0")?;
    assert_eq!(*max.as_ref(), 9_007_199_254_740_991);
    for invalid in [
        "0.0",
        "-1e1",
        "1.25",
        "1e-1",
        "9007199254740992.0",
        "1e30",
        "1e9223372036854775807",
        "1.1e-9223372036854775808",
        "\"2\"",
        "null",
    ] {
        assert!(
            serde_json::from_str::<Dimension>(invalid).is_err(),
            "{invalid}"
        );
        assert!(
            serde_json::from_str::<HeadingLevel>(invalid).is_err(),
            "{invalid}"
        );
    }
    assert!(serde_json::from_str::<HeadingLevel>("7.0").is_err());
    assert!(serde_json::from_str::<HeadingLevel>("258.0").is_err());
    Ok(())
}

#[test]
fn discriminators_and_enum_values_must_be_strings() {
    // Serde buffers props when they precede the tag. Both orders must enforce
    // the same schema, including when decoding a pre-parsed JSON value.
    for (tag, props) in [
        (json!({"Column": null}), json!({})),
        (json!("Column"), json!({"align": {"end": null}})),
        (json!("Column"), json!({"align": 1})),
        (
            json!("RichText"),
            json!({"text":"A", "decoration":[{"bold":null}]}),
        ),
        (
            json!("NotionCallout"),
            json!({"icon":{"kind":0, "emoji":"🌱"}}),
        ),
    ] {
        for wire in [
            format!(r#"{{"type":{tag},"props":{props}}}"#),
            format!(r#"{{"props":{props},"type":{tag}}}"#),
        ] {
            assert!(serde_json::from_str::<Component>(&wire).is_err(), "{wire}");
        }
        let wire = json!({"type": tag, "props": props});
        assert!(from_value::<Component>(wire.clone()).is_err(), "{wire}");
    }
}

#[test]
fn rejects_invalid_components() {
    for wire in [
        json!({"type": "Unknown", "props": {}}),
        json!({"type": "Divider"}),
        json!({"type": "Divider", "props": {}, "children": []}),
        json!({"type": "Divider", "props": {"text": "extra"}}),
        json!({"type": "Divider", "props": []}),
        json!(["Divider", {}]),
        json!({"type": "Heading", "props": {"level": 7}}),
        json!({"type": "Heading", "props": {"text": "missing level"}}),
        json!({"type": "NotionCallout", "props": {"icon": {"kind": "image", "emoji": "🌱"}}}),
        json!({"type": "RichText", "props": {"text": "A", "decoration": ["unknown"]}}),
        json!({"type": "Paragraph", "props": {"text": null}}),
        json!({"type": "Paragraph", "props": {"color": "#zzz"}}),
        json!({"type": "Column", "props": {"widthRatio": -2}}),
        json!({"type": "Icon", "props": {"src": ""}}),
        json!({"type": "BlockImage", "props": {"src": "/image", "width": 0}}),
        json!({"type": "Video", "props": {"src": "/clip", "height": 9007199254740992_u64}}),
    ] {
        assert!(from_value::<Component>(wire.clone()).is_err(), "{wire}");
    }
}
