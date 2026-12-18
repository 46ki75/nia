//! Live integration test: opt in with `mise run test:live`.
mod common;

use std::env;

use nia::BlockKind;

#[tokio::test]
#[ignore = "live: reads Notion descendants; requires NOTION_API_KEY and BLOCK_ID"]
async fn reads_all_notion_descendants() -> Result<(), Box<dyn std::error::Error>> {
    let id =
        env::var("BLOCK_ID").map_err(|_| "set BLOCK_ID to a readable Notion page or block UUID")?;
    let hex = id.replace('-', "");
    if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid BLOCK_ID".into());
    }
    let token = env::var("NOTION_API_KEY").map_err(|_| "set NOTION_API_KEY")?;
    if token.trim().is_empty() {
        return Err("empty NOTION_API_KEY".into());
    }

    let result = common::fetch_descendants(None, &token, &id)
        .await
        .map_err(common::live_error)?;
    let (mut recognized, mut unknown, mut partial) = (0, 0, 0);
    for child in result.descendants() {
        match child.block() {
            Some(block) if matches!(block.kind, BlockKind::Unknown) => unknown += 1,
            Some(_) => recognized += 1,
            None => partial += 1,
        }
    }
    eprintln!("Notion descendants: {recognized} recognized, {unknown} unknown, {partial} partial");
    assert!(
        recognized > 0,
        "choose a root with at least one recognized child block"
    );
    Ok(())
}
