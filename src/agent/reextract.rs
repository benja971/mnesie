//! Refait la transcription, les Frames et l'OCR d'une publication sociale déjà
//! capturée, depuis ses Preuves conservées et sans réseau. Le résultat est une
//! nouvelle Capture : l'ancienne reste immuable.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};

use super::publication::StagedCapture;
use super::{
    Acquisition, AcquisitionResult, Job, JobOperation, Manifest, PreparedCapture, Provider,
    captures_dir, create_job, has_missing_capability, instagram_profile, knowledge_social_identity,
    normalize_policy, now_secs, policy_for, read_json, sha256_file, social_capture, validate_id,
    youtube_capture,
};

const CAPTION: &str = "extraction-caption";

pub(super) fn enqueue(capture_id: &str, policy_name: Option<&str>) -> Result<()> {
    let mut policy = policy_for(policy_name.context("capture reextract requires --policy")?)?;
    parent_manifest(capture_id)?;
    // Réextraire crée toujours une version de plus de la même Source.
    policy.snapshot.duplicate_mode = "create".to_string();
    let policy = normalize_policy(policy.id, policy.version, policy.snapshot)?;
    create_job(
        capture_id.to_string(),
        policy,
        JobOperation::Reextract {
            capture_id: capture_id.to_string(),
        },
        None,
    )
}

fn parent_manifest(capture_id: &str) -> Result<Manifest> {
    validate_id(capture_id, "capture")?;
    let manifest: Manifest = read_json(&captures_dir()?.join(capture_id).join("manifest.json"))?;
    if knowledge_social_identity(&manifest).is_none() {
        bail!("capture reextract only supports a social Capture");
    }
    if instagram_profile::is_profile(&manifest) {
        bail!("an Instagram profile has no video to reextract");
    }
    Ok(manifest)
}

/// Les sous-titres d'une vidéo `YouTube` ne se relisent pas sans réseau.
fn is_from_youtube(provider: &Provider) -> bool {
    provider.name == youtube_capture::PROVIDER
}

pub(super) struct Reextraction<'a> {
    job: &'a Job,
    parent: Manifest,
}

impl<'a> Reextraction<'a> {
    pub(super) fn new(job: &'a Job, capture_id: &str) -> Result<Self> {
        Ok(Self {
            job,
            parent: parent_manifest(capture_id)?,
        })
    }
}

impl Acquisition for Reextraction<'_> {
    fn source_hash(&self, _: &Path) -> Result<AcquisitionResult<String>> {
        Ok(AcquisitionResult::Ready(self.parent.source.sha256.clone()))
    }

    fn acquire(
        &self,
        capture: &StagedCapture,
        _: &str,
    ) -> Result<AcquisitionResult<PreparedCapture>> {
        let parent = captures_dir()?.join(&self.parent.capture_id);
        let staging = capture.staging();
        let mut manifest = parent_manifest(&self.parent.capture_id)?;
        manifest.capture_id = capture.capture_id().to_string();
        manifest.policy = self.job.policy.clone();
        manifest.published_at = now_secs();
        manifest.extractions.retain(|extraction| {
            extraction.artifact_id == CAPTION || is_from_youtube(&extraction.provider)
        });
        // Les autres Capabilities décrivent les Extractions refaites plus bas.
        manifest.capabilities.retain(|capability| {
            is_from_youtube(&capability.provider)
                || matches!(capability.name.as_str(), "metadata" | "caption")
                || capability
                    .name
                    .strip_prefix("media-")
                    .is_some_and(|order| order.parse::<u32>().is_ok())
        });
        for (path, sha256) in std::iter::once(&manifest.proof)
            .chain(&manifest.artifacts)
            .map(|proof| (&proof.path, &proof.sha256))
            .chain(
                manifest
                    .extractions
                    .iter()
                    .map(|extraction| (&extraction.path, &extraction.sha256)),
            )
        {
            let destination = staging.join(path);
            fs::create_dir_all(
                destination
                    .parent()
                    .context("resolving artifact directory")?,
            )
            .context("creating reextracted Capture directory")?;
            fs::copy(parent.join(path), &destination)
                .with_context(|| format!("copying preserved artifact {path}"))?;
            if sha256_file(&destination)? != *sha256 {
                bail!("preserved artifact {path} does not match its SHA-256");
            }
        }
        let videos = manifest
            .artifacts
            .iter()
            .filter(|artifact| artifact.mime.starts_with("video/"))
            .filter_map(|artifact| Some((artifact.order?, staging.join(&artifact.path))))
            .collect::<Vec<_>>();
        if social_capture::enrich_video_extractions(self.job, staging, &mut manifest, &videos)? {
            return Ok(AcquisitionResult::Cancelled);
        }
        let partial = has_missing_capability(&manifest);
        Ok(AcquisitionResult::Ready(PreparedCapture::new(
            manifest, partial,
        )))
    }
}
