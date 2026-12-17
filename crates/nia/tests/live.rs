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

    let result = common::fetch_descendants("https://api.notion.com", &token, &id).await?;
    let unknown = result
        .blocks
        .iter()
        .filter(|b| matches!(b.kind, BlockKind::Unknown))
        .count();
    eprintln!(
        "Notion descendants: {} recognized, {unknown} unknown, {} partial",
        result.blocks.len() - unknown,
        result.partial_ids.len()
    );
    assert!(
        result.blocks.len() > unknown,
        "choose a root with at least one recognized child block"
    );
    Ok(())
}
