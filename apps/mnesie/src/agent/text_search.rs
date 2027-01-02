//! L'index des textes bruts des Captures, et sa recherche.

use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use fs2::FileExt;
use serde::Serialize;
use tantivy::collector::TopDocs;
use tantivy::query::QueryParser;
use tantivy::schema::{Field, STORED, STRING, Schema, TEXT, Value as TantivyValue};
use tantivy::{Index, TantivyDocument, doc};

use super::captures::{
    CaptureSummary, MAX_READ_LENGTH, artifact_from_extraction, artifact_from_proof, is_text_mime,
    list_manifests,
};
use super::cursor::{
    SearchCursor, decode_search_cursor, encode_search_cursor, validate_page_limit,
};
use super::model::{ArtifactMetadata, Manifest, Reference, SourceIdentity, StructuredError};
use super::storage::{captures_dir, read_json, repository_dir, write_json};
use super::{AgentError, derive, print_json};
use crate::unique_id::unique_id;

const SEARCH_MAX_CANDIDATES: usize = 500;
const SEARCH_INDEX_VERSION: u8 = 4;

#[derive(Serialize)]
struct SearchPage {
    captures: Vec<CaptureSummary>,
    next_cursor: Option<String>,
    truncated: bool,
}

struct SearchFields {
    capture_id: Field,
    source: Field,
    source_sha256: Field,
    account_handle: Field,
    published_at: Field,
    artifact_id: Field,
    artifact_sha256: Field,
    artifact_locator: Field,
    text: Field,
}

#[derive(Serialize)]
pub(super) struct RebuiltSearchIndex {
    pub(super) captures: usize,
}

#[allow(clippy::too_many_lines)]
pub(super) fn search_captures(query: &str, cursor: Option<&str>, limit: usize) -> Result<()> {
    validate_page_limit(limit)?;
    if let Some(cursor) = cursor {
        return print_json(&search_page(decode_search_cursor(cursor)?, query, limit)?);
    }
    if let Some(error) = read_index_degradation()? {
        return print_json(&AgentError { error });
    }
    let index = match Index::open_in_dir(search_index_path()?) {
        Ok(index) => index,
        Err(error) => {
            return print_json(&AgentError {
                error: StructuredError {
                    code: "index_unavailable".to_string(),
                    message: format!("search Index is unavailable: {error}"),
                    capability: None,
                },
            });
        }
    };
    let schema = index.schema();
    let fields = SearchFields {
        capture_id: schema
            .get_field("capture_id")
            .context("reading capture_id Search field")?,
        source: schema
            .get_field("source")
            .context("reading source Search field")?,
        source_sha256: schema
            .get_field("source_sha256")
            .context("reading source_sha256 Search field")?,
        account_handle: schema
            .get_field("account_handle")
            .context("reading account_handle Search field")?,
        published_at: schema
            .get_field("published_at")
            .context("reading published_at Search field")?,
        artifact_id: schema
            .get_field("artifact_id")
            .context("reading artifact_id Search field")?,
        artifact_sha256: schema
            .get_field("artifact_sha256")
            .context("reading artifact_sha256 Search field")?,
        artifact_locator: schema
            .get_field("artifact_locator")
            .context("reading artifact_locator Search field")?,
        text: schema
            .get_field("text")
            .context("reading text Search field")?,
    };
    let mut parser = QueryParser::for_index(
        &index,
        vec![fields.source, fields.account_handle, fields.text],
    );
    parser.set_conjunction_by_default();
    let parsed = parser
        .parse_query(query)
        .map_err(|error| anyhow::anyhow!(error))
        .context("parsing Search query")?;
    let reader = index
        .reader()
        .map_err(|error| anyhow::anyhow!(error))
        .context("opening Search reader")?;
    let searcher = reader.searcher();
    let hits = searcher
        .search(
            &parsed,
            &TopDocs::with_limit(SEARCH_MAX_CANDIDATES.saturating_add(1)).order_by_score(),
        )
        .map_err(|error| anyhow::anyhow!(error))
        .context("searching Captures")?;
    let mut matches = hits
        .into_iter()
        .map(|(score, address)| {
            let document: TantivyDocument = searcher
                .doc(address)
                .map_err(|error| anyhow::anyhow!(error))
                .context("reading Search result")?;
            Ok((score, search_summary_for(&document, &fields)?))
        })
        .collect::<Result<Vec<_>>>()?;
    matches.sort_unstable_by(|(left_score, left), (right_score, right)| {
        right_score
            .total_cmp(left_score)
            .then_with(|| left.capture_id.cmp(&right.capture_id))
            .then_with(|| left.reference.artifact_id.cmp(&right.reference.artifact_id))
    });
    let truncated = matches.len() > SEARCH_MAX_CANDIDATES;
    matches.truncate(SEARCH_MAX_CANDIDATES);
    let captures = matches
        .into_iter()
        .map(|(_, capture)| capture)
        .collect::<Vec<_>>();
    print_json(&search_page(
        SearchCursor {
            version: 1,
            query: query.to_string(),
            index_version: SEARCH_INDEX_VERSION,
            captures,
            position: 0,
            truncated,
        },
        query,
        limit,
    )?)
}

fn search_page(mut cursor: SearchCursor, query: &str, limit: usize) -> Result<SearchPage> {
    if cursor.version != 1
        || cursor.index_version != SEARCH_INDEX_VERSION
        || cursor.query != query
        || cursor.position > cursor.captures.len()
    {
        bail!("pagination cursor does not match this operation or snapshot");
    }
    let end = cursor
        .position
        .saturating_add(limit)
        .min(cursor.captures.len());
    let captures = cursor
        .captures
        .get(cursor.position..end)
        .context("reading bounded Search page")?
        .to_vec();
    let next_cursor = if end < cursor.captures.len() {
        cursor.position = end;
        Some(encode_search_cursor(&cursor)?)
    } else {
        None
    };
    Ok(SearchPage {
        captures,
        next_cursor,
        truncated: cursor.truncated,
    })
}

pub(super) fn rebuild_search_index() -> Result<usize> {
    let lock = lock_search_index()?;
    let manifests = list_manifests()?;
    let count = manifests.len();
    write_search_index(&manifests)?;
    clear_index_degradation()?;
    unlock_search_index(&lock)?;
    Ok(count)
}

fn search_index_path() -> Result<PathBuf> {
    Ok(repository_dir()?.join("index"))
}

fn lock_search_index() -> Result<File> {
    let directory = repository_dir()?;
    fs::create_dir_all(&directory)
        .with_context(|| format!("creating search Index directory {}", directory.display()))?;
    let path = directory.join("index.lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening search Index lock {}", path.display()))?;
    file.lock_exclusive().context("locking search Index")?;
    Ok(file)
}

fn unlock_search_index(file: &File) -> Result<()> {
    FileExt::unlock(file).context("unlocking search Index")
}

fn write_search_index(manifests: &[Manifest]) -> Result<()> {
    let path = search_index_path()?;
    let temporary = path.with_file_name(format!(".index-{}", unique_id()));
    fs::create_dir_all(&temporary)
        .with_context(|| format!("creating Search Index {}", temporary.display()))?;
    let mut schema_builder = Schema::builder();
    let capture_id = schema_builder.add_text_field("capture_id", STRING | STORED);
    let source = schema_builder.add_text_field("source", TEXT | STORED);
    let source_sha256 = schema_builder.add_text_field("source_sha256", STRING | STORED);
    let account_handle = schema_builder.add_text_field("account_handle", TEXT);
    let published_at = schema_builder.add_text_field("published_at", STRING | STORED);
    let artifact_id = schema_builder.add_text_field("artifact_id", STRING | STORED);
    let artifact_sha256 = schema_builder.add_text_field("artifact_sha256", STRING | STORED);
    let artifact_locator = schema_builder.add_text_field("artifact_locator", TEXT | STORED);
    let text = schema_builder.add_text_field("text", TEXT);
    let index = Index::create_in_dir(&temporary, schema_builder.build())
        .map_err(|error| anyhow::anyhow!(error))
        .context("creating Search Index")?;
    let mut writer = index
        .writer(50_000_000)
        .map_err(|error| anyhow::anyhow!(error))
        .context("creating Search writer")?;
    for manifest in manifests {
        let capture_dir = captures_dir()?.join(&manifest.capture_id);
        for artifact in search_artifacts_for(manifest)? {
            let locator = serde_json::to_string(&artifact.locator)
                .context("serializing Search artifact Locator")?;
            let text_content = search_text_for(&capture_dir, &artifact)?;
            writer
                .add_document(doc!(
                    capture_id => manifest.capture_id.clone(),
                    source => manifest.source.locator.clone(),
                    source_sha256 => manifest.source.sha256.clone(),
                    account_handle => manifest.remote_provenance.as_ref().and_then(|provenance| provenance.account_handle.as_deref()).unwrap_or_default(),
                    published_at => manifest.published_at.to_string(),
                    artifact_id => artifact.artifact_id.clone(),
                    artifact_sha256 => artifact.sha256.clone(),
                    artifact_locator => locator,
                    text => text_content,
                ))
                .map_err(|error| anyhow::anyhow!(error))
                .context("indexing Capture artifact")?;
        }
    }
    writer
        .commit()
        .map_err(|error| anyhow::anyhow!(error))
        .context("publishing Search Index")?;
    if path
        .try_exists()
        .context("checking previous Search Index")?
    {
        fs::remove_dir_all(&path)
            .with_context(|| format!("removing Search Index {}", path.display()))?;
    }
    fs::rename(&temporary, &path)
        .with_context(|| format!("publishing search Index {}", path.display()))
}

pub(super) fn record_index_degradation(error: &anyhow::Error) {
    let result = (|| -> Result<()> {
        let directory = repository_dir()?;
        fs::create_dir_all(&directory)
            .with_context(|| format!("creating Index status directory {}", directory.display()))?;
        write_json(
            &index_status_path()?,
            &AgentError {
                error: StructuredError {
                    code: "index_degraded".to_string(),
                    message: format!("{error:#}"),
                    capability: None,
                },
            },
        )
    })();
    drop(result);
}

fn clear_index_degradation() -> Result<()> {
    let path = index_status_path()?;
    if path
        .try_exists()
        .with_context(|| format!("checking Index status {}", path.display()))?
    {
        fs::remove_file(&path)
            .with_context(|| format!("clearing Index status {}", path.display()))?;
    }
    Ok(())
}

fn read_index_degradation() -> Result<Option<StructuredError>> {
    let path = index_status_path()?;
    if !path
        .try_exists()
        .with_context(|| format!("checking Index status {}", path.display()))?
    {
        return Ok(None);
    }
    let status: AgentError = read_json(&path)?;
    Ok(Some(status.error))
}

fn index_status_path() -> Result<PathBuf> {
    Ok(repository_dir()?.join("index-status.json"))
}

fn search_artifacts_for(manifest: &Manifest) -> Result<Vec<ArtifactMetadata>> {
    let mut artifacts = vec![artifact_from_proof(&manifest.proof)];
    artifacts.extend(manifest.artifacts.iter().map(artifact_from_proof));
    artifacts.extend(manifest.extractions.iter().map(artifact_from_extraction));
    artifacts.extend(derive::search_artifacts(&manifest.capture_id)?);
    Ok(artifacts
        .into_iter()
        .filter(|artifact| is_text_mime(&artifact.mime))
        .collect())
}

fn search_text_for(capture_dir: &Path, artifact: &ArtifactMetadata) -> Result<String> {
    let path = derive::artifact_path(capture_dir, artifact)?;
    let file =
        File::open(&path).with_context(|| format!("opening text artifact {}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(u64::try_from(MAX_READ_LENGTH).context("converting Index text limit")?)
        .read_to_end(&mut bytes)
        .with_context(|| format!("reading text artifact {}", path.display()))?;
    Ok(String::from_utf8(bytes).unwrap_or_default())
}

fn search_summary_for(document: &TantivyDocument, fields: &SearchFields) -> Result<CaptureSummary> {
    let capture_id = stored_search_string(document, fields.capture_id, "capture_id")?;
    let source = SourceIdentity {
        locator: stored_search_string(document, fields.source, "source")?,
        sha256: stored_search_string(document, fields.source_sha256, "source_sha256")?,
    };
    let published_at = stored_search_string(document, fields.published_at, "published_at")?
        .parse()
        .context("parsing Search publication date")?;
    let locator = serde_json::from_str(&stored_search_string(
        document,
        fields.artifact_locator,
        "artifact_locator",
    )?)
    .context("parsing Search artifact Locator")?;
    Ok(CaptureSummary {
        capture_id: capture_id.clone(),
        source,
        published_at,
        reference: Reference {
            capture_id,
            artifact_id: stored_search_string(document, fields.artifact_id, "artifact_id")?,
            sha256: stored_search_string(document, fields.artifact_sha256, "artifact_sha256")?,
            locator,
        },
    })
}

pub(super) fn stored_search_string(
    document: &TantivyDocument,
    field: Field,
    name: &str,
) -> Result<String> {
    document
        .get_first(field)
        .and_then(|value| TantivyValue::as_str(&value))
        .map(str::to_string)
        .with_context(|| format!("reading stored Search field `{name}`"))
}
