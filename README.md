# nia

`nia` provides Rust types for reading [Notion block responses](https://developers.notion.com/reference/block)
and working with [Elmethis JSON Render components](https://github.com/46ki75/elmethis/tree/main/packages/json-render#static-json-schema).
Use your own HTTP client. `nia` handles pagination and nested blocks without
requiring a particular HTTP library or async runtime.

## Installation

Requires Rust 1.88 or later. Add these dependencies to `Cargo.toml`:

```toml
[dependencies]
nia = "0.4.0"
serde_json = "1"
```

## Fetch a block tree

Implement `send` on a wrapper around your HTTP library. `nia::Client` adds
authentication, encodes the [children request](https://developers.notion.com/reference/get-block-children),
checks the status, and decodes each page.

| Transport trait | Fetch method |
| --- | --- |
| `nia::HttpClient` (async, including local executors) | `client.fetch_tree(root).await?` |
| `nia::SendHttpClient` (guarantees a `Send` future in generic code) | `client.fetch_tree_send(root).await?` |
| `nia::BlockingHttpClient` | `client.fetch_tree_blocking(root)?` |

The transport controls timeouts, retries, and response size. Cap bytes while
reading the body, disable redirects, and return non-2xx responses to `nia`.

For example, with `ureq = "3.5.2"` or later in the 3.x series, which applies
body limits after decompression:

```rust
use nia::{BlockingHttpClient, Client, FetchLimits, HttpRequest, HttpResponse};

struct Transport(ureq::Agent);

impl BlockingHttpClient for Transport {
    type Error = ureq::Error;

    fn send(&self, request: HttpRequest) -> Result<HttpResponse, Self::Error> {
        let (parts, mut body) = self.0.run(request)?.into_parts();
        if !parts.status.is_success() {
            return Ok(HttpResponse::from_parts(parts, Vec::new()));
        }
        let bytes = body.with_config().limit(10 * 1024 * 1024).read_to_vec()?;
        Ok(HttpResponse::from_parts(parts, bytes))
    }
}

fn load(token: &str, root: &str) -> Result<nia::BlockTree, Box<dyn std::error::Error>> {
    let agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .build()
        .into();
    let limits = FetchLimits::default().max_requests(100).max_blocks(5_000);
    let client = Client::new(Transport(agent), token).with_limits(limits);
    Ok(client.fetch_tree_blocking(root)?)
}
```

See the [Reqwest example](crates/nia/src/client.rs) and [Hyper and ureq tests](crates/nia/tests/hermetic.rs).
`HttpClient` and `BlockingHttpClient` also accept closures. If a Notion SDK
already returns `nia::ChildrenPage`, use `BlockSource` with `fetch_tree`,
`SendBlockSource` with `fetch_tree_send`, or a callback with `fetch_tree_blocking`.

### Traversal and privacy

- `tree.children(parent_id)` returns ordered siblings. `tree.descendants()`
  returns all levels in breadth-first order. The root itself is not fetched.
  ID-only children retain their position but are not expanded. Full children
  must specify `has_children`. IDs must be unique even across different parents.
  Lookup and cycle detection treat uppercase, lowercase, dashed, and undashed
  spellings of the same UUID as one ID.
- Each fetch defaults to 10,000 page requests and 100,000 descendants, including
  partial blocks. Exceeding either limit returns an error, not a partial tree.
  Use `Client::with_limits` for client methods or call the corresponding method
  on `FetchLimits` for a page source. `FetchLimits::unlimited()` opts out.
- Retrieval diagnostics omit IDs, content, cursors, and wrapped errors. Match
  `FetchError::Source` to inspect a failure explicitly. Raw requests, responses,
  underlying errors, and standalone `Block` values can contain private data.

## Render Notion content with Elmethis

Pass a page property's `rich_text` array or `&paragraph.rich_text` to
[`nia::convert_rich_texts`](crates/nia/src/convert.rs). It returns one component
per run in source order, without fetching a block tree.

### Rich-text color presets

By default, `convert_rich_texts` uses `ColorPreset::Elmethis`. Import
`@elmethis/core/tokens.css` from `@elmethis/core` 0.27.0 or later in your
application. The palette uses the same nine colors in light and dark themes,
with 10% opacity for highlights. Override `--elmethis-color-notion-yellow` on
`:root` to change both yellow text and its highlight, or override
`--elmethis-color-notion-yellow-surface` to change only the highlight.

To keep the CSS color names emitted by `convert_rich_texts` in `nia` 0.3,
select `ColorPreset::CssNames`. This preset needs no stylesheet:

```rust
use nia::{ColorPreset, convert_rich_texts_with_preset};

let components = convert_rich_texts_with_preset(&paragraph.rich_text, ColorPreset::CssNames);
```

For code that also needs to work with `nia` 0.3, use
`convert_rich_texts_with_elmethis_colors` to select the Elmethis palette.
Regenerate stored JSON to replace existing CSS names with palette variables.

<!-- Remove this note when Node.js 22 reaches end of life (scheduled for 2027-04-30). -->
> [!NOTE]
> `nia` follows the [URL Standard](https://url.spec.whatwg.org/) for links and
> icons. When validating or rendering Elmethis components, Node.js 22 may
> reject a hostname that browsers accept or map it to a different destination.
> For example, Node.js 22.23.2 maps `faẞ.example.org` to `fass.example.org`,
> while Chrome and WebKit map it to `xn--fa-hia.example.org`.

### Example: turn a standalone equation into a KaTeX component

Your application chooses how to map whole blocks. For example, a Notion
`equation` block and an Elmethis `Katex` component use the same LaTeX expression:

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
