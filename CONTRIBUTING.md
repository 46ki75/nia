# Contributing to nia

## Setup

Install [mise](https://mise.jdx.dev/), [rustup](https://rustup.rs/), and a C
compiler for the test client's [TLS dependencies](https://aws.github.io/aws-lc-rs/).
From the repository root, review and trust `mise.toml` with `mise trust`, then run
`mise run --silent setup`. This installs the pinned Rust toolchain, LLVM
tools, `cargo-deny`, `cargo-llvm-cov`, `cargo-nextest`, Jactionlint, and Zizmor,
then fetches locked Cargo dependencies. No shell activation is needed.

## Testing and formatting

Run `mise run --silent check` before submitting a change. It requires no Notion
credentials.

| Command | Scope |
| --- | --- |
| `mise run --silent lint:actions` | Offline GitHub Actions checks with Jactionlint and Zizmor. |
| `mise run --silent licenses` | Check workspace and dependency licenses, including build and dev dependencies, against [deny.toml](deny.toml). |
| `mise run --silent test:unit` | Library unit tests. |
| `mise run --silent test:hermetic` | Notion fixtures, local HTTP tests, and Elmethis component tests. |
| `mise run --silent test:doc` | Workspace doctests. |
| `mise run --silent test` | All non-live tests with nextest, then doctests with Cargo. |
| `mise run --silent test:junit` | Export unit and hermetic test results as JUnit XML. |
| `mise run --silent coverage` | Export HTML and LCOV reports from unit and hermetic tests. |
| `mise run --silent publish:dry-run` | Package and build `nia` against crates.io without uploading. |
| `mise run --silent check:quick` | Rust formatting check and Clippy. |
| `mise run --silent check` | Rust formatting, Clippy, workflow and license checks, and all non-live tests. |
| `mise run --silent test:live` | Only the ignored live tests against the real Notion API. |

Only `test:live` loads `.env`. Ordinary tasks also unset `NOTION_API_KEY` and
`BLOCK_ID` if you exported them. Omit `--silent` for diagnostics or live block
counts. To format Rust sources across the project, run `mise run --silent fmt`.

[CI](.github/workflows/ci.yml) runs on pull requests and pushes to `main`.
It splits the checks into named jobs and runs coverage separately.

After a dependency change, verify the minimum compiler as well. Set `MSRV`
to the `rust-version` in the root `Cargo.toml`, appending `.0` if it lacks a
patch version. Run `rustup toolchain install "$MSRV" --profile minimal` and
`cargo +"$MSRV" test --locked --workspace`.

### Licenses

`nia` is available under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE),
at the user's choice. The vendored Elmethis schema retains its own
[MIT license](crates/nia/schemas/LICENSE).

Review new dependency licenses before changing `deny.toml`. Limit exceptions
to the specific crate and version reviewed.

### JUnit XML reports

`mise run --silent test:junit` writes `target/nextest/ci/junit.xml`. Nextest
continues after failures and returns a nonzero exit code if a test fails.
It lists the live test as skipped and does not include Cargo doctests.

To generate the report in CI without running the tests twice, use
`NEXTEST_PROFILE=ci mise run check`. Collect the XML even if tests fail.

### Coverage reports

The `coverage` task runs the instrumented tests once with nextest.
It excludes live tests and doctests. Open `target/llvm-cov/html/index.html` in
a browser or use `target/llvm-cov/lcov.info` with an LCOV-compatible tool.
CI archives both reports for seven days. After the checks pass, a separate
job uploads LCOV to [Codecov](https://app.codecov.io/gh/46ki75/nia) using
GitHub OIDC. No `CODECOV_TOKEN` secret is needed. Fork and Dependabot pull
requests still generate coverage but skip that upload.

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

### Elmethis JSON Render catalog

`crates/nia/build.rs` generates `nia::elmethis` from the checked-in
[component schema](https://github.com/46ki75/elmethis/tree/main/packages/json-render#static-json-schema).
It describes resolved `{type, props}` pairs. The flat spec schema leaves props
open, and neither schema describes raw Notion responses.

New components using existing property shapes need no generator changes.
`crates/nia/build/schema.rs` defines the supported schema subset. If an upgrade
introduces an unsupported constraint, extend the schema reader and Rust type
mapping together and add a wire-format test in `crates/nia/tests/elmethis.rs`.

To upgrade, set `release` and `integrity` in `.mise/tasks/catalog/update`
using `npm view "@elmethis/json-render@$release" dist.integrity` for the
chosen release. Set `catalog` to the desired format version, which is
independent of the package version.
Run `mise run --silent catalog:update` with `curl`, `openssl`, and `tar`, then
`mise run --silent check`. Review and commit the schema and license in
`crates/nia/schemas/`. Ordinary builds and tests never fetch the catalog.

### HTTP clients

Keep HTTP clients and async runtimes in dev dependencies. `nia::Client` builds
Notion requests and decodes responses. Test transports implement `HttpClient`,
`SendHttpClient`, or `BlockingHttpClient`. Bound response bytes while reading;
`FetchLimits` bounds page requests and descendants, not transport retries or bytes.

The hermetic tests exercise the same paginated tree with Reqwest, Hyper, and
blocking ureq against a local Wiremock server. Add new transport tests to
`crates/nia/tests/hermetic.rs` using `paginated_server` and `assert_tree`.
The live test reuses the Reqwest transport in `crates/nia/tests/common/mod.rs`.
Keep credentials, request URLs, and private content out of error messages,
`Debug` output, and error source chains.

### Live integration tests

The [Live Notion tests](.github/workflows/test-live.yml) workflow runs on
pushes to `main` and same-repository pull requests targeting `main`, separately
from ordinary CI. Fork and Dependabot PRs skip the live job. To run it manually,
select **Run workflow** on `main`.

Store `NOTION_API_KEY` as a secret and `BLOCK_ID` as a variable in the
`test-live` GitHub environment. Configure **Required reviewers** and restrict
its branch rules to `main` and `refs/pull/*/merge`. Review the exact revision
before approving: PR code runs with the Notion key. Use a read-only integration
limited to test content. [Environment approval](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/control-deployments#using-environments-without-deployments)
also applies to pushes and manual runs, even with `deployment: false`.

Locally, set `NOTION_API_KEY` and `BLOCK_ID` in the environment or in the
gitignored `.env` at the project root. In either case, use a readable **page
or block** UUID with at least one recognized child.

The test uses [Retrieve block children](https://developers.notion.com/reference/get-block-children)
to read every page of results for the root and each nested block with children.
It counts ID-only responses separately and follows children of unknown block
types. Malformed known blocks fail the test. The test does not fetch the root
itself or download media. All requests are read-only.

## Publishing a release

The [publish workflow](.github/workflows/publish.yml) runs on new `vMAJOR.MINOR.PATCH`
tags. Pushing a matching tag requests a real release, not a rehearsal.

### One-time setup

1. Protect `main` and restrict creation of `v*` tags to release maintainers.
   Block tag updates and deletions. The workflow runs from the tagged commit.
2. Create the `crates-io` GitHub environment. Allow deployments only from `v*`
   tags and require a reviewer to approve the tagged commit.
3. In the `nia` crate settings, add a GitHub [Trusted Publisher](https://crates.io/docs/trusted-publishing)
   with owner `46ki75`, repository `nia`, workflow `publish.yml`, and environment
   `crates-io`. No crates.io API token belongs in GitHub secrets.

### Release steps

1. Update `version` in `crates/nia/Cargo.toml` and the installation example in
   `README.md`. Run `cargo check -p nia` to refresh `Cargo.lock`. Commit these
   changes and merge the PR after CI passes, including the publishing dry run.
2. Check out the verified merge commit on `main`. Tag and push that commit.
   For example, for version `0.0.2`:

   ```sh
   git tag -a v0.0.2 -m "Release v0.0.2"
   git push origin refs/tags/v0.0.2
   ```

3. The workflow checks that the commit is on `main` and the tag matches `nia`,
   then runs `check` and the dry run. Review the commit before approving the
   `crates-io` deployment. The publish job exchanges a GitHub OIDC token for a
   short-lived crates.io token. A separate job creates the GitHub Release with
   generated notes.

If only the GitHub Release fails, rerun the failed job, not the entire workflow.
A published crates.io version cannot be overwritten.
