# nia

`nia` provides Rust types for reading [Notion block responses](https://developers.notion.com/reference/block)
and working with [Elmethis JSON Render components](https://github.com/46ki75/elmethis/tree/main/packages/json-render#static-json-schema).
It makes no HTTP requests. Use your own Notion client to fetch blocks.

## Installation

Requires Rust 1.88 or later. Add these dependencies to `Cargo.toml`:

```toml
[dependencies]
nia = "0.0.1"
serde_json = "1"
```

## Example: turn a Notion equation into a KaTeX component

The two formats are independent. Your application chooses how to map a Notion
block to an Elmethis component. Here, both use the same LaTeX expression:

```rust
use nia::elmethis::{Component, KatexProps};
use nia::{Block, BlockKind};

fn main() -> serde_json::Result<()> {
    let response = r#"{
        "object": "block",
        "id": "00000000-0000-4000-8000-000000000014",
        "type": "equation",
        "equation": {"expression": "x^2 + y^2 = z^2"}
    }"#;

    let block: Block = serde_json::from_str(response)?;
    if let BlockKind::Equation { equation } = block.kind {
        let component = Component::Katex(KatexProps {
            expression: equation.expression,
        });
        println!("{}", serde_json::to_string(&component)?);
    }
    Ok(())
}
```

Output:

```json
{"type":"Katex","props":{"expression":"x^2 + y^2 = z^2"}}
```

## What the types cover

- `nia::Block` reads the renderable fields of a full block response. Known
  block types require a matching payload object. Unknown types become
  `BlockKind::Unknown`. ID-only responses are not full blocks.
- `nia::elmethis::Component` reads and writes resolved `{type, props}` pairs,
  not full render trees or dynamic prop expressions. The types are generated
  at build time from the bundled schema.

See the [API documentation](https://docs.rs/nia) for the available types.

## Contributing

Read [CONTRIBUTING.md](https://github.com/46ki75/nia/blob/main/CONTRIBUTING.md)
before making changes.

## License

Choose either [MIT](https://github.com/46ki75/nia/blob/main/LICENSE-MIT) or
[Apache-2.0](https://github.com/46ki75/nia/blob/main/LICENSE-APACHE).
The bundled Elmethis schema retains its own
[MIT license](https://github.com/46ki75/nia/blob/main/crates/nia/schemas/LICENSE).
