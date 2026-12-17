# Contributing to nia

## Setup

Install [mise](https://mise.jdx.dev/), [rustup](https://rustup.rs/), and a C
compiler for the test client's [TLS dependencies](https://aws.github.io/aws-lc-rs/).
From the repository root, review and trust `mise.toml` with `mise trust`, then run
`mise run --silent setup`. This installs the pinned Rust toolchain and LLVM
tools, installs the locked versions of `cargo-nextest` and `cargo-llvm-cov`,
and fetches Cargo dependencies. No shell activation is needed.

## Testing and formatting

Run `mise run --silent check` before submitting a change. It requires no Notion
credentials.

| Command | Scope |
| --- | --- |
| `mise run --silent test:unit` | Library unit tests. |
| `mise run --silent test:hermetic` | Block fixtures and local HTTP tests with Wiremock. |
| `mise run --silent test` | All non-live tests with nextest, then doctests with Cargo. |
| `mise run --silent test:junit` | Export unit and hermetic test results as JUnit XML. |
| `mise run --silent coverage` | Export HTML and LCOV reports from unit and hermetic tests. |
| `mise run --silent check:quick` | Rust formatting check and Clippy. |
| `mise run --silent check` | Formatting check, Clippy, and all non-live tests. |
| `mise run --silent test:live` | Only the ignored live tests against the real Notion API. |

Only `test:live` loads `.env`. Ordinary tasks also unset `NOTION_API_KEY` and
`BLOCK_ID` if you exported them. Omit `--silent` for diagnostics or live block
counts. To format Rust sources across the project, run `mise run --silent fmt`.
In CI, use `mise run setup` followed by `mise run check`.

After a dependency change, verify the minimum compiler as well. Set `MSRV`
to the `rust-version` in the root `Cargo.toml`, appending `.0` if it lacks a
patch version. Run `rustup toolchain install "$MSRV" --profile minimal` and
`cargo +"$MSRV" test --locked --workspace`.

### JUnit XML reports

`mise run --silent test:junit` writes `target/nextest/ci/junit.xml`. Nextest
continues after failures and returns a nonzero exit code if a test fails.
It lists the live test as skipped and does not include Cargo doctests.

To generate the report in CI without running the tests twice, use
`NEXTEST_PROFILE=ci mise run check`. Collect the XML even if tests fail.

### Coverage reports

The optional `coverage` task runs the instrumented tests once with nextest.
It excludes live tests and doctests. Open `target/llvm-cov/html/index.html` in
a browser or use `target/llvm-cov/lcov.info` with an LCOV-compatible tool.
In CI, run `mise run coverage` and archive `target/llvm-cov/`.

LLVM measures executable code, not which Serde mappings the tests exercise.
Use the block fixtures to check coverage of individual block types.

### Block fixtures

Under `crates/nia/tests/fixtures/`, each known `BlockKind` has a full response
in `blocks/<type>.json` and a case in `mod.rs`. The cases check the exact variant
and representative payload fields. The exhaustive match makes a new variant
without a case a compile error.

Use synthetic data based on the [Notion block reference](https://developers.notion.com/reference/block)
and the children endpoint's response schema. The `heading_2` fixture comes
from the public block reference. Do not copy private page content, tokens,
or signed URLs into fixtures.

### Live integration tests (optional)

Set `NOTION_API_KEY` and `BLOCK_ID` in the environment or in the gitignored
`.env` at the project root. Choose a readable **page or block** UUID with at
least one recognized child.

The test uses [Retrieve block children](https://developers.notion.com/reference/get-block-children)
to read every page of results for the root and each nested block with children.
It counts ID-only responses separately and follows children of unknown block
types. Malformed known blocks fail the test. The test does not fetch the root
itself or download media. All requests are read-only.
