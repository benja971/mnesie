//! Les curseurs de pagination : où reprendre une liste ou une recherche.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::captures::CaptureSummary;
use super::knowledge_search::RankedResult;
use super::storage::{read_json, repository_dir, write_json};
use crate::unique_id::unique_id;

pub(super) const DEFAULT_PAGE_LIMIT: usize = 20;
const MAX_PAGE_LIMIT: usize = 100;

#[derive(Deserialize, Serialize)]
pub(super) struct Cursor {
    pub(super) version: u8,
    pub(super) operation: String,
    pub(super) query: Option<String>,
    pub(super) snapshot: String,
    pub(super) index_version: Option<u8>,
    pub(super) capture_id: String,
}

pub(super) struct CursorBinding {
    pub(super) operation: &'static str,
    pub(super) query: Option<String>,
    pub(super) snapshot: String,
    pub(super) index_version: Option<u8>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct SearchCursor {
    pub(super) version: u8,
    pub(super) query: String,
    pub(super) index_version: u8,
    pub(super) captures: Vec<CaptureSummary>,
    pub(super) position: usize,
    pub(super) truncated: bool,
}

#[derive(Deserialize, Serialize)]
pub(super) struct KnowledgeCursor {
    pub(super) version: u8,
    pub(super) query: String,
    pub(super) snapshot: String,
    pub(super) position: usize,
    pub(super) results: Vec<RankedResult>,
}

pub(super) fn validate_page_limit(limit: usize) -> Result<()> {
    if limit == 0 {
        bail!("limit must be at least 1");
    }
    if limit > MAX_PAGE_LIMIT {
        bail!("limit must not exceed {MAX_PAGE_LIMIT}");
    }
    Ok(())
}

pub(super) fn encode_cursor(cursor: &Cursor) -> Result<String> {
    let id = unique_id();
    write_json(&cursor_path(&id)?, cursor)?;
    Ok(format!("v1-{id}"))
}

pub(super) fn decode_cursor(cursor: &str) -> Result<Cursor> {
    let id = cursor
        .strip_prefix("v1-")
        .context("invalid pagination cursor")?;
    if id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        bail!("invalid pagination cursor");
    }
    read_json(&cursor_path(id)?).context("invalid pagination cursor")
}

pub(super) fn encode_search_cursor(cursor: &SearchCursor) -> Result<String> {
    let id = unique_id();
    write_json(&cursor_path(&id)?, cursor)?;
    Ok(format!("v2-{id}"))
}

pub(super) fn decode_search_cursor(cursor: &str) -> Result<SearchCursor> {
    let id = cursor
        .strip_prefix("v2-")
        .context("invalid pagination cursor")?;
    if id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        bail!("invalid pagination cursor");
    }
    read_json(&cursor_path(id)?).context("invalid pagination cursor")
}

pub(super) fn encode_knowledge_cursor(cursor: &KnowledgeCursor) -> Result<String> {
    let id = unique_id();
    write_json(&cursor_path(&id)?, cursor)?;
    Ok(format!("v3-{id}"))
}

pub(super) fn decode_knowledge_cursor(cursor: &str) -> Result<KnowledgeCursor> {
    let id = cursor
        .strip_prefix("v3-")
        .context("invalid pagination cursor")?;
    if id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        bail!("invalid pagination cursor");
    }
    read_json(&cursor_path(id)?).context("invalid pagination cursor")
}

fn cursor_path(id: &str) -> Result<PathBuf> {
    let directory = repository_dir()?.join("cursors");
    fs::create_dir_all(&directory)
        .with_context(|| format!("creating cursor directory {}", directory.display()))?;
    Ok(directory.join(format!("{id}.json")))
}
