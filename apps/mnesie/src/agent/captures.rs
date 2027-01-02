//! Lire les Captures : leur liste, leur manifeste, leurs artefacts.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::cursor::{Cursor, CursorBinding, decode_cursor, encode_cursor, validate_page_limit};
use super::model::{
    ArtifactMetadata, Extraction, LedgerEvent, Locator, Manifest, Proof, Reference, SourceIdentity,
};
use super::storage::{
    captures_dir, read_json, read_json_lines, sha256_bytes, sha256_file, validate_id,
};
use super::{derive, print_json};

const DEFAULT_READ_LENGTH: usize = 8 * 1024;
pub(super) const MAX_READ_LENGTH: usize = 1024 * 1024;

#[derive(Serialize)]
struct InspectedCapture {
    manifest: Manifest,
    ledger: Vec<LedgerEvent>,
    derivatives: Vec<derive::Derivative>,
}

#[derive(Deserialize)]
pub(super) struct RenderedDiscovery {
    pub(super) url: String,
    pub(super) parent_locator: Locator,
    pub(super) locator: Locator,
    pub(super) order: u32,
    pub(super) status: String,
    pub(super) reason: String,
    #[serde(default)]
    pub(super) kind: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct CaptureSummary {
    pub(super) capture_id: String,
    pub(super) source: SourceIdentity,
    pub(super) published_at: u64,
    pub(super) reference: Reference,
}

#[derive(Serialize)]
struct CapturePage {
    captures: Vec<CaptureSummary>,
    next_cursor: Option<String>,
}

#[derive(Serialize)]
pub(super) struct ReadArtifact {
    artifact: ArtifactMetadata,
    reference: Reference,
    pub(super) content: ReadContent,
}

#[derive(Serialize)]
pub(super) struct ReadContent {
    pub(super) offset: u64,
    offset_unit: &'static str,
    pub(super) length: usize,
    pub(super) text: String,
    pub(super) truncated: bool,
}

pub(super) struct ReadRequest {
    pub(super) capture_id: String,
    pub(super) artifact_id: String,
    pub(super) expected_sha256: Option<String>,
}

pub(super) fn reference_for_capture(capture_id: &str) -> Result<Reference> {
    let manifest: Manifest = read_json(&captures_dir()?.join(capture_id).join("manifest.json"))?;
    Ok(reference_for(&manifest))
}

pub(super) fn inspect_capture(capture_id: &str) -> Result<()> {
    validate_id(capture_id, "capture")?;
    let directory = captures_dir()?.join(capture_id);
    let manifest: Manifest = read_json(&directory.join("manifest.json"))?;
    let ledger = read_json_lines(&directory.join("ledger.jsonl"))?;
    let derivatives = derive::list(capture_id)?;
    print_json(&InspectedCapture {
        manifest,
        ledger,
        derivatives,
    })
}

pub(super) fn list_captures(cursor: Option<&str>, limit: usize) -> Result<()> {
    let manifests = list_manifests()?;
    let binding = CursorBinding {
        operation: "list",
        query: None,
        snapshot: snapshot_for(&manifests)?,
        index_version: None,
    };
    print_json(&capture_page(manifests, cursor, limit, &binding)?)
}

pub(super) fn read_artifact(
    capture_id: Option<&str>,
    artifact_id: Option<&str>,
    reference: Option<&str>,
    offset: u64,
    requested_length: Option<usize>,
) -> Result<()> {
    let request = resolve_read_request(capture_id, artifact_id, reference)?;
    print_json(&read_text_artifact(&request, offset, requested_length)?)
}

pub(super) fn read_text_artifact(
    request: &ReadRequest,
    offset: u64,
    requested_length: Option<usize>,
) -> Result<ReadArtifact> {
    validate_id(&request.capture_id, "capture")?;
    let length = requested_length.unwrap_or(DEFAULT_READ_LENGTH);
    if length > MAX_READ_LENGTH {
        bail!("length must not exceed {MAX_READ_LENGTH}");
    }
    let directory = captures_dir()?.join(&request.capture_id);
    let manifest: Manifest = read_json(&directory.join("manifest.json"))?;
    let artifact = artifact_for(&manifest, &request.artifact_id)
        .or(derive::artifact_for(
            &request.capture_id,
            &request.artifact_id,
        )?)
        .context("unknown artifact identifier")?;
    if !is_text_mime(&artifact.mime) {
        bail!("binary artifacts cannot be read on stdout");
    }
    let path = derive::artifact_path(&directory, &artifact)?;
    if sha256_file(&path)? != artifact.sha256
        || request
            .expected_sha256
            .as_ref()
            .is_some_and(|expected| *expected != artifact.sha256)
    {
        bail!("artifact hash does not match its Reference");
    }
    let size = fs::metadata(&path)
        .with_context(|| format!("reading artifact metadata {}", path.display()))?
        .len();
    let remaining = size.saturating_sub(offset);
    let amount =
        usize::try_from(remaining.min(u64::try_from(length).context("converting read length")?))
            .context("converting bounded artifact length")?;
    let mut file =
        File::open(&path).with_context(|| format!("opening artifact {}", path.display()))?;
    if offset < size {
        file.seek(SeekFrom::Start(offset))
            .with_context(|| format!("checking artifact offset {}", path.display()))?;
        let mut current = [0_u8; 1];
        file.read_exact(&mut current)
            .with_context(|| format!("checking artifact offset {}", path.display()))?;
        if current.first().context("reading artifact offset byte")? & 0b1100_0000 == 0b1000_0000 {
            bail!("offset must align to a UTF-8 character boundary");
        }
    }
    file.seek(SeekFrom::Start(offset))
        .with_context(|| format!("seeking artifact {}", path.display()))?;
    let mut bytes = vec![0; amount];
    file.read_exact(&mut bytes)
        .with_context(|| format!("reading artifact {}", path.display()))?;
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) if error.utf8_error().error_len().is_none() => {
            let valid = error.utf8_error().valid_up_to();
            let bytes = error.into_bytes();
            String::from_utf8(
                bytes
                    .get(..valid)
                    .context("trimming bounded artifact text")?
                    .to_vec(),
            )
            .context("trimming bounded artifact text")?
        }
        Err(error) => return Err(error).context("artifact text is not valid UTF-8"),
    };
    let text_length = text.len();
    let reference = reference_for_artifact(&manifest.capture_id, &artifact);
    Ok(ReadArtifact {
        artifact,
        reference,
        content: ReadContent {
            offset,
            offset_unit: "bytes",
            length: text_length,
            text,
            truncated: u64::try_from(text_length).context("converting read result length")?
                < remaining,
        },
    })
}

fn resolve_read_request(
    capture_id: Option<&str>,
    artifact_id: Option<&str>,
    reference: Option<&str>,
) -> Result<ReadRequest> {
    if let Some(reference) = reference {
        let reference: Reference =
            serde_json::from_str(reference).context("invalid Reference JSON")?;
        return Ok(ReadRequest {
            capture_id: reference.capture_id,
            artifact_id: reference.artifact_id,
            expected_sha256: Some(reference.sha256),
        });
    }
    Ok(ReadRequest {
        capture_id: capture_id
            .context("invalid Reference: capture_id is required")?
            .to_string(),
        artifact_id: artifact_id
            .context("invalid Reference: artifact_id is required")?
            .to_string(),
        expected_sha256: None,
    })
}

fn capture_page(
    manifests: Vec<Manifest>,
    cursor: Option<&str>,
    limit: usize,
    binding: &CursorBinding,
) -> Result<CapturePage> {
    validate_page_limit(limit)?;
    let after = cursor.map(decode_cursor).transpose()?;
    if let Some(cursor) = &after
        && (cursor.version != 1
            || cursor.operation != binding.operation
            || cursor.query != binding.query
            || cursor.snapshot != binding.snapshot
            || cursor.index_version != binding.index_version)
    {
        bail!("pagination cursor does not match this operation or snapshot");
    }
    let start = after
        .as_ref()
        .map(|cursor| {
            manifests
                .iter()
                .position(|manifest| manifest.capture_id == cursor.capture_id)
                .map(|position| position.saturating_add(1))
                .context("pagination cursor does not match this snapshot")
        })
        .transpose()?
        .unwrap_or(0);
    let mut captures = manifests
        .into_iter()
        .skip(start)
        .take(limit.saturating_add(1))
        .collect::<Vec<_>>();
    let has_next = captures.len() > limit;
    if has_next {
        captures.pop();
    }
    let next_cursor = if has_next {
        captures
            .last()
            .map(|manifest| {
                encode_cursor(&Cursor {
                    version: 1,
                    operation: binding.operation.to_string(),
                    query: binding.query.clone(),
                    snapshot: binding.snapshot.clone(),
                    index_version: binding.index_version,
                    capture_id: manifest.capture_id.clone(),
                })
            })
            .transpose()?
    } else {
        None
    };
    Ok(CapturePage {
        captures: captures.iter().map(summary_for).collect(),
        next_cursor,
    })
}

pub(super) fn list_manifests() -> Result<Vec<Manifest>> {
    let mut manifests: Vec<Manifest> = Vec::new();
    for entry in fs::read_dir(captures_dir()?).context("listing Captures")? {
        let entry = entry.context("reading Capture directory entry")?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if !entry
            .file_type()
            .context("reading Capture entry type")?
            .is_dir()
        {
            continue;
        }
        let manifest_path = entry.path().join("manifest.json");
        if manifest_path
            .try_exists()
            .with_context(|| format!("checking Capture manifest {}", manifest_path.display()))?
        {
            manifests.push(read_json(&manifest_path)?);
        }
    }
    manifests.sort_unstable_by(|left, right| left.capture_id.cmp(&right.capture_id));
    Ok(manifests)
}

fn snapshot_for(manifests: &[Manifest]) -> Result<String> {
    let data = serde_json::to_vec(manifests).context("serializing Capture snapshot")?;
    Ok(sha256_bytes(&data))
}

fn summary_for(manifest: &Manifest) -> CaptureSummary {
    CaptureSummary {
        capture_id: manifest.capture_id.clone(),
        source: manifest.source.clone(),
        published_at: manifest.published_at,
        reference: reference_for(manifest),
    }
}

pub(super) fn reference_for(manifest: &Manifest) -> Reference {
    reference_for_proof(&manifest.capture_id, &manifest.proof)
}

pub(super) fn artifact_for(manifest: &Manifest, artifact_id: &str) -> Option<ArtifactMetadata> {
    if manifest.proof.artifact_id == artifact_id {
        return Some(artifact_from_proof(&manifest.proof));
    }
    if let Some(proof) = manifest
        .artifacts
        .iter()
        .find(|proof| proof.artifact_id == artifact_id)
    {
        return Some(artifact_from_proof(proof));
    }
    manifest
        .extractions
        .iter()
        .find(|extraction| extraction.artifact_id == artifact_id)
        .map(artifact_from_extraction)
}

pub(super) fn artifact_from_proof(proof: &Proof) -> ArtifactMetadata {
    ArtifactMetadata {
        artifact_id: proof.artifact_id.clone(),
        path: proof.path.clone(),
        mime: proof.mime.clone(),
        sha256: proof.sha256.clone(),
        size_bytes: proof.size_bytes,
        locator: Some(proof.locator.clone()),
        created_at: proof.created_at,
        provider: None,
        proof_artifact_id: None,
        order: proof.order,
    }
}

pub(super) fn artifact_from_extraction(extraction: &Extraction) -> ArtifactMetadata {
    ArtifactMetadata {
        artifact_id: extraction.artifact_id.clone(),
        path: extraction.path.clone(),
        mime: extraction.mime.clone(),
        sha256: extraction.sha256.clone(),
        size_bytes: extraction.size_bytes,
        locator: extraction.locator.clone(),
        created_at: extraction.created_at,
        provider: Some(extraction.provider.clone()),
        proof_artifact_id: Some(extraction.proof_artifact_id.clone()),
        order: None,
    }
}

fn reference_for_proof(capture_id: &str, proof: &Proof) -> Reference {
    reference_for_artifact(capture_id, &artifact_from_proof(proof))
}

pub(super) fn reference_for_artifact(capture_id: &str, artifact: &ArtifactMetadata) -> Reference {
    Reference {
        capture_id: capture_id.to_string(),
        artifact_id: artifact.artifact_id.clone(),
        sha256: artifact.sha256.clone(),
        locator: artifact.locator.clone(),
    }
}

pub(super) fn is_text_mime(mime: &str) -> bool {
    mime.starts_with("text/") || matches!(mime, "application/json" | "application/xml")
}

/// La version la plus récente : une réextraction remplace les précédentes.
pub(super) fn find_capture_by_source_hash(source_hash: &str) -> Result<Option<String>> {
    let mut latest: Option<(u64, String)> = None;
    for entry in fs::read_dir(captures_dir()?).context("listing Captures")? {
        let entry = entry.context("reading Capture directory entry")?;
        if !entry
            .file_type()
            .context("reading Capture entry type")?
            .is_dir()
        {
            continue;
        }
        let manifest_path = entry.path().join("manifest.json");
        if !manifest_path.exists() {
            continue;
        }
        let manifest: Manifest = read_json(&manifest_path)?;
        if manifest.source.sha256 == source_hash
            && latest
                .as_ref()
                .is_none_or(|(version, _)| manifest.capture_version > *version)
        {
            latest = Some((manifest.capture_version, manifest.capture_id));
        }
    }
    Ok(latest.map(|(_, capture_id)| capture_id))
}

pub(super) fn next_capture_version(source_hash: &str) -> Result<u64> {
    list_manifests()?
        .into_iter()
        .filter(|manifest| manifest.source.sha256 == source_hash)
        .map(|manifest| manifest.capture_version)
        .max()
        .map_or(Ok(1), |version| {
            version
                .checked_add(1)
                .context("incrementing Capture version")
        })
}
