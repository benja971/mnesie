//! Les lots : plusieurs Sources à capturer et à décrire, chacune dans son Job.

use std::path::Path;
use std::{fs, thread};

use anyhow::{Context, Result, bail};
use serde_json::Value;
use url::Url;

use super::jobs::{
    JOB_QUEUE_POLL_INTERVAL, append_job_event, coded_reason, enqueue_job, is_terminal, read_job,
    reconcile_interrupted, write_job,
};
use super::model::{
    BatchItem, DescriptionState, Job, JobOperation, LOCAL_DERIVE_PROVIDER, Manifest,
    REMOTE_DERIVE_PROVIDER, Recipe, RecipeKind, RecipeTarget, Reference, StructuredError,
};
use super::policy::{POLICY_NAME, Policy, policy_for};
use super::storage::{captures_dir, lock_job, now_secs, read_json, unlock_job};
use super::{admission, derive, instagram_profile, publication, youtube_capture};

const MAX_BATCH_SOURCE_FILE_BYTES: u64 = 1024 * 1024;

pub(super) fn canonical_batch_source(source: String) -> String {
    if let Some(target) = youtube_capture::Target::of(&source) {
        return target.url();
    }
    let Ok(mut url) = Url::parse(&source) else {
        return source;
    };
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || !matches!(url.host_str(), Some("instagram.com" | "www.instagram.com"))
    {
        return source;
    }
    let Some(segments) = url.path_segments().map(Iterator::collect::<Vec<_>>) else {
        return source;
    };
    let canonical_path = match segments.as_slice() {
        [kind @ ("p" | "reel" | "reels" | "tv"), post_id, ""]
        | [kind @ ("p" | "reel" | "reels" | "tv"), post_id]
        | [_, kind @ ("p" | "reel" | "reels" | "tv"), post_id, ""]
        | [_, kind @ ("p" | "reel" | "reels" | "tv"), post_id]
            // `/reels/audio/…` est la page d'un son.
            if !post_id.is_empty() && *post_id != "audio" =>
        {
            let kind = if *kind == "reels" { "reel" } else { *kind };
            format!("/{kind}/{post_id}/")
        }
        segments => {
            return instagram_profile::username(segments)
                .map_or(source, |username| instagram_profile::url(&username));
        }
    };
    if url.set_host(Some("www.instagram.com")).is_err() {
        return source;
    }
    url.set_path(&canonical_path);
    url.set_query(None);
    url.set_fragment(None);
    url.to_string()
}

pub(super) fn read_batch_sources(path: &Path) -> Result<Vec<String>> {
    let metadata = fs::metadata(path)
        .with_context(|| format!("reading knowledge batch Source file {}", path.display()))?;
    if !metadata.is_file() {
        bail!(
            "knowledge batch Source file must be a regular file: {}",
            path.display()
        );
    }
    if metadata.len() > MAX_BATCH_SOURCE_FILE_BYTES {
        bail!(
            "knowledge batch Source file exceeds {} bytes: {}",
            MAX_BATCH_SOURCE_FILE_BYTES,
            path.display()
        );
    }
    let content = fs::read_to_string(path)
        .with_context(|| format!("reading knowledge batch Source file {}", path.display()))?;
    Ok(content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect())
}

#[allow(clippy::too_many_lines)]
pub(super) fn run_knowledge_batch(job: &Job) -> Result<()> {
    let JobOperation::KnowledgeBatch {
        sources,
        derive_policy,
        provider,
    } = &job.operation
    else {
        bail!("Knowledge batch Worker received a non-batch Job");
    };
    let mut partial = false;
    for (position, source) in sources.iter().enumerate() {
        if read_job(&job.id)?.state == "cancelled" {
            return Ok(());
        }
        let mut item = BatchItem {
            source: source.clone(),
            capture_job_id: None,
            capture_id: None,
            derive_job_id: None,
            derive_id: None,
            reference: None,
            description: None,
            error: None,
        };
        let capture_source = match admit_batch_source(source, &job.policy) {
            Ok(source) => source,
            Err(error) => {
                partial = true;
                item.error = Some(batch_item_error("capture_rejected", &error));
                put_batch_item(&job.id, position, item)?;
                continue;
            }
        };
        let capture_job = enqueue_job(
            capture_source,
            job.policy.clone(),
            JobOperation::Capture { renderer: None },
            None,
            Some(job.id.clone()),
        )?;
        item.capture_job_id = Some(capture_job.id.clone());
        let Some(capture_job) = wait_for_batch_child(&job.id, &capture_job.id)? else {
            return Ok(());
        };
        item.capture_id.clone_from(&capture_job.capture_id);
        let capture_is_usable = match capture_job.state.as_str() {
            "succeeded" => true,
            "partial" => capture_has_usable_caption(capture_job.capture_id.as_deref())?,
            _ => false,
        };
        if !capture_is_usable {
            partial = true;
            item.error = Some(batch_child_error(
                &capture_job,
                "capture_not_usable",
                "Capture did not publish a usable result",
            ));
            put_batch_item(&job.id, position, item)?;
            continue;
        }
        let Some(capture_id) = capture_job.capture_id else {
            partial = true;
            item.error = Some(batch_message_error(
                "capture_not_usable",
                "Capture succeeded without a capture_id",
            ));
            put_batch_item(&job.id, position, item)?;
            continue;
        };
        // Relue sans avoir changé, une page garde sa description.
        // Un document partagé de nouveau garde la sienne aussi.
        let is_document = Path::new(source).is_absolute();
        if (job.policy.snapshot.duplicate_mode == publication::REFRESH
            || is_document && provider == REMOTE_DERIVE_PROVIDER)
            && let Some(card) = derive::described_card(&capture_id)?
        {
            item.derive_job_id = Some(card.job_id);
            item.derive_id = Some(card.derive_id);
            item.reference = Some(card.reference);
            put_batch_item(&job.id, position, item)?;
            continue;
        }
        if provider == REMOTE_DERIVE_PROVIDER {
            // La Fiche locale rend la Source cherchable sans attendre le modèle, qui
            // peut être lent ou injoignable.
            let Some(card) = card_before_description(&job.id, &capture_id)? else {
                return Ok(());
            };
            item.description = Some(DescriptionState::Pending);
            if let Ok(card) = card {
                item.derive_job_id = Some(card.job_id);
                item.derive_id = Some(card.derive_id);
                item.reference = Some(card.reference);
                put_batch_item(&job.id, position, item.clone())?;
            }
        }
        let Some(card) = publish_card(&job.id, &capture_id, provider, derive_policy)? else {
            return Ok(());
        };
        match card {
            Ok(card) => {
                item.derive_job_id = Some(card.job_id);
                item.derive_id = Some(card.derive_id);
                item.reference = Some(card.reference);
                item.description = item.description.map(|_| DescriptionState::Published);
            }
            Err(failure) => {
                partial = true;
                // Une Fiche déjà là garde ses propres identifiants.
                if item.reference.is_none() {
                    item.derive_job_id = failure.job_id;
                }
                item.description = item.description.map(|_| DescriptionState::Failed);
                item.error = Some(failure.error);
            }
        }
        put_batch_item(&job.id, position, item)?;
    }
    complete_knowledge_batch_job(&job.id, partial)
}

/// Une Fiche publiée, avec le Job qui l'a produite.
pub(super) struct PublishedCard {
    pub(super) job_id: String,
    pub(super) derive_id: String,
    pub(super) reference: Reference,
}

struct CardFailure {
    /// `None` si la demande a été refusée avant son Job.
    job_id: Option<String>,
    error: StructuredError,
}

type CardResult = std::result::Result<PublishedCard, CardFailure>;

/// La Fiche à montrer pendant que le modèle distant travaille : celle qu'il a déjà
/// décrite pour cette Capture, sinon une Fiche locale. `None` si le lot est annulé.
fn card_before_description(batch_id: &str, capture_id: &str) -> Result<Option<CardResult>> {
    if let Some(card) = derive::described_card(capture_id)? {
        return Ok(Some(Ok(card)));
    }
    publish_card(
        batch_id,
        capture_id,
        LOCAL_DERIVE_PROVIDER,
        &policy_for(POLICY_NAME)?,
    )
}

/// Demande une Fiche et attend sa publication. `None` si le lot est annulé.
fn publish_card(
    batch_id: &str,
    capture_id: &str,
    provider: &str,
    policy: &Policy,
) -> Result<Option<CardResult>> {
    let target = RecipeTarget::Capture {
        capture_id: capture_id.to_string(),
    };
    if let Err(error) = derive::admit(
        capture_id,
        RecipeKind::KnowledgeCard,
        provider,
        &target,
        policy,
    ) {
        return Ok(Some(Err(CardFailure {
            job_id: None,
            error: batch_item_error("derive_rejected", &error),
        })));
    }
    let job = enqueue_job(
        capture_id.to_string(),
        policy.clone(),
        JobOperation::Derive {
            capture_id: capture_id.to_string(),
            recipe: Recipe {
                kind: RecipeKind::KnowledgeCard,
                target,
            },
            provider: provider.to_string(),
            parameters: Value::Object(serde_json::Map::new()),
        },
        None,
        Some(batch_id.to_string()),
    )?;
    let Some(job) = wait_for_batch_child(batch_id, &job.id)? else {
        return Ok(None);
    };
    let reference = match (job.state.as_str(), &job.derive_id) {
        ("succeeded", Some(derive_id)) => derive::reference_for(capture_id, derive_id)?
            .map(|reference| (derive_id.clone(), reference)),
        _ => None,
    };
    Ok(Some(match reference {
        Some((derive_id, reference)) => Ok(PublishedCard {
            job_id: job.id,
            derive_id,
            reference,
        }),
        None => Err(CardFailure {
            error: batch_child_error(
                &job,
                "derive_not_published",
                "Derive did not publish a readable knowledge card",
            ),
            job_id: Some(job.id),
        }),
    }))
}

fn capture_has_usable_caption(capture_id: Option<&str>) -> Result<bool> {
    let Some(capture_id) = capture_id else {
        return Ok(false);
    };
    let manifest: Manifest = read_json(&captures_dir()?.join(capture_id).join("manifest.json"))?;
    Ok(manifest.extractions.iter().any(|extraction| {
        extraction.artifact_id == "extraction-caption"
            && extraction.mime == "text/plain"
            && extraction.size_bytes > 0
    }))
}

fn admit_batch_source(source: &str, policy: &Policy) -> Result<String> {
    let admitted = admission::admit(Path::new(source), policy)?;
    if let admission::Source::Web(url) = &admitted {
        let parsed = Url::parse(url).context("parsing batch Web Source")?;
        if parsed
            .path_segments()
            .is_some_and(|mut segments| segments.any(|segment| segment == "saved"))
        {
            bail!("knowledge batch refuses private saved-collection URLs");
        }
    }
    Ok(admitted.into_job_source())
}

fn wait_for_batch_child(parent_job_id: &str, child_job_id: &str) -> Result<Option<Job>> {
    loop {
        if read_job(parent_job_id)?.state == "cancelled" {
            return Ok(None);
        }
        let child = reconcile_interrupted(child_job_id)?;
        if is_terminal(&child.state) {
            return Ok(Some(child));
        }
        thread::sleep(JOB_QUEUE_POLL_INTERVAL);
    }
}

/// Enregistre le bilan d'une Source, ou remplace celui publié avant sa description.
fn put_batch_item(job_id: &str, position: usize, item: BatchItem) -> Result<()> {
    let lock = lock_job(job_id)?;
    let mut job = read_job(job_id)?;
    if job.state != "cancelled" {
        let event = if item.description == Some(DescriptionState::Pending) {
            "batch_item_searchable"
        } else {
            "batch_item_finished"
        };
        match job.batch_items.get_mut(position) {
            Some(known) => *known = item,
            None => job.batch_items.push(item),
        }
        job.updated_at = now_secs();
        write_job(&job)?;
        append_job_event(job_id, event)?;
    }
    unlock_job(&lock)
}

fn complete_knowledge_batch_job(job_id: &str, partial: bool) -> Result<()> {
    let lock = lock_job(job_id)?;
    let mut job = read_job(job_id)?;
    if job.state != "cancelled" {
        job.state = if partial {
            "partial".to_string()
        } else {
            "succeeded".to_string()
        };
        job.updated_at = now_secs();
        job.worker_pid = None;
        write_job(&job)?;
        append_job_event(job_id, &job.state)?;
    }
    unlock_job(&lock)
}

/// Garde le code précis d'un refus quand l'erreur en porte un.
fn batch_item_error(code: &str, error: &anyhow::Error) -> StructuredError {
    let code = coded_reason(error).unwrap_or(code);
    batch_message_error(code, format!("{error:#}"))
}

fn batch_message_error(code: &str, message: impl Into<String>) -> StructuredError {
    StructuredError {
        code: code.to_string(),
        message: message.into(),
        capability: None,
    }
}

fn batch_child_error(child: &Job, fallback_code: &str, fallback_message: &str) -> StructuredError {
    child.error.clone().unwrap_or_else(|| StructuredError {
        code: fallback_code.to_string(),
        message: fallback_message.to_string(),
        capability: None,
    })
}
