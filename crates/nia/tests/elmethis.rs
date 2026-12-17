//! Wire contract for resolved Elmethis JSON Render components.

use nia::elmethis::{Component, Dimension, HeadingLevel, NotionCalloutIcon};
use serde_json::{Value, from_value, json, to_value};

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
fn numeric_types_enforce_their_bounds_regardless_of_notation() -> serde_json::Result<()> {
    assert_eq!(
        serde_json::from_str::<HeadingLevel>("6e0")?,
        HeadingLevel::Level6
    );
    let max: Dimension = serde_json::from_str("9007199254740991.0")?;
    assert_eq!(*max.as_ref(), 9_007_199_254_740_991);
    for invalid in [
        "0.0",
        "-1e1",
        "1.25",
        "1e-1",
        "9007199254740992.0",
        "1e30",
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
