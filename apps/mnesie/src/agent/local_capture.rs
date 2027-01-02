//! Acquérir une Source et publier sa Capture : les fichiers ici, les pages et les posts dans leur module.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};

use super::capabilities::has_missing_capability;
use super::documents::{
    capture_local_document, enrich_image_ocr, is_document_source,
    record_image_ocr_cancellation_failure,
};
use super::jobs::read_job;
use super::media::{capture_local_media, is_media_source, mime_for_source};
use super::model::{
    Job, JobOperation, Locator, MANIFEST_FORMAT_VERSION, Manifest, Proof, RemoteProvenance,
    SourceIdentity, WebRenderer,
};
use super::publication::{self, Acquisition, AcquisitionResult, PreparedCapture, Publication};
use super::storage::{copy_file_limited, now_secs, sha256_file_limited};
use super::{admission, reextract, social_capture, web_capture};
use crate::resource::ResourceBudget;

pub(super) fn publish_capture(job: &Job) -> Result<Publication> {
    if let JobOperation::Reextract { capture_id } = &job.operation {
        return publication::publish(job, &reextract::Reextraction::new(job, capture_id)?);
    }
    match admission::admit_job(job)? {
        admission::Source::Local(source) => publication::publish(
            job,
            &LocalAcquisition {
                job,
                source: &source,
            },
        ),
        admission::Source::Web(url) => selected_renderer(job).map_or_else(
            || {
                social_capture::classify_url(&url).map_or_else(
                    || {
                        publication::publish(
                            job,
                            &web_capture::WebAcquisition {
                                job,
                                url: &url,
                                renderer: None,
                                forbidden_final_urls: &[],
                            },
                        )
                    },
                    |platform| {
                        publication::publish(
                            job,
                            &social_capture::SocialAcquisition {
                                job,
                                url: &url,
                                platform,
                            },
                        )
                    },
                )
            },
            |renderer| {
                publication::publish(
                    job,
                    &web_capture::WebAcquisition {
                        job,
                        url: &url,
                        renderer: Some(renderer),
                        forbidden_final_urls: &[],
                    },
                )
            },
        ),
    }
}

const fn selected_renderer(job: &Job) -> Option<WebRenderer> {
    match job.operation {
        JobOperation::Capture { renderer } => renderer,
        JobOperation::Continue { .. }
        | JobOperation::Reextract { .. }
        | JobOperation::Derive { .. }
        | JobOperation::KnowledgeBatch { .. } => None,
    }
}

struct LocalAcquisition<'a> {
    job: &'a Job,
    source: &'a Path,
}

pub(super) struct RemoteBinaryAcquisition<'a> {
    pub(super) job: &'a Job,
    pub(super) source: &'a Path,
    pub(super) source_url: &'a str,
    pub(super) sha256: &'a str,
    pub(super) provenance: RemoteProvenance,
}

impl Acquisition for RemoteBinaryAcquisition<'_> {
    fn source_hash(&self, _staging: &Path) -> Result<AcquisitionResult<String>> {
        Ok(AcquisitionResult::Ready(self.sha256.to_string()))
    }

    fn acquire(
        &self,
        capture: &publication::StagedCapture,
        source_hash: &str,
    ) -> Result<AcquisitionResult<PreparedCapture>> {
        let mut source_job = self.job.clone();
        source_job.source = self.source.to_string_lossy().into_owned();
        LocalAcquisition {
            job: &source_job,
            source: self.source,
        }
        .acquire(capture, source_hash)
        .map(|result| match result {
            AcquisitionResult::Ready(prepared) => AcquisitionResult::Ready(
                prepared
                    .with_remote_provenance(self.source_url.to_string(), self.provenance.clone()),
            ),
            AcquisitionResult::Cancelled => AcquisitionResult::Cancelled,
        })
    }
}

impl LocalAcquisition<'_> {
    fn cancelled<T>(
        budget: &ResourceBudget<'_>,
        result: Result<T>,
    ) -> Result<AcquisitionResult<T>> {
        match result {
            Ok(value) => Ok(AcquisitionResult::Ready(value)),
            Err(_error) if budget.is_cancelled()? => Ok(AcquisitionResult::Cancelled),
            Err(error) => Err(error),
        }
    }
}

impl Acquisition for LocalAcquisition<'_> {
    fn source_hash(&self, staging: &Path) -> Result<AcquisitionResult<String>> {
        if 1 > self.job.policy.snapshot.limits.source_limit {
            bail!("local Source exceeds safe-local@1 acquisition budget");
        }
        let metadata = fs::metadata(self.source)
            .with_context(|| format!("reading local Source metadata {}", self.source.display()))?;
        if metadata.len() > self.job.policy.snapshot.limits.disk_byte_limit {
            bail!("local Source exceeds safe-local@1 disk budget");
        }
        let is_cancelled = || Ok(read_job(&self.job.id)?.state == "cancelled");
        let budget = ResourceBudget::new(
            staging,
            self.job.started_at(),
            self.job.policy.snapshot.limits.duration_limit_secs,
            self.job.policy.snapshot.limits.disk_byte_limit,
        )
        .with_cancellation(&is_cancelled);
        Self::cancelled(&budget, sha256_file_limited(self.source, &budget))
    }

    fn acquire(
        &self,
        capture: &publication::StagedCapture,
        source_hash: &str,
    ) -> Result<AcquisitionResult<PreparedCapture>> {
        fs::create_dir_all(capture.staging().join("proofs")).with_context(|| {
            format!(
                "creating Capture staging directory {}",
                capture.staging().display()
            )
        })?;
        let is_cancelled = || Ok(read_job(&self.job.id)?.state == "cancelled");
        let budget = ResourceBudget::new(
            capture.staging(),
            self.job.started_at(),
            self.job.policy.snapshot.limits.duration_limit_secs,
            self.job.policy.snapshot.limits.disk_byte_limit,
        )
        .with_cancellation(&is_cancelled);
        let proof_path = capture.staging().join("proofs/source");
        let copy = copy_file_limited(self.source, &proof_path, &budget)
            .with_context(|| format!("copying local Source {}", self.source.display()));
        match Self::cancelled(&budget, copy)? {
            AcquisitionResult::Ready(()) => {}
            AcquisitionResult::Cancelled => return Ok(AcquisitionResult::Cancelled),
        }
        let proof_created_at = now_secs();
        let proof_size = fs::metadata(&proof_path)
            .context("reading copied Proof metadata")?
            .len();
        let proof_hash = match Self::cancelled(&budget, sha256_file_limited(&proof_path, &budget))?
        {
            AcquisitionResult::Ready(hash) => hash,
            AcquisitionResult::Cancelled => return Ok(AcquisitionResult::Cancelled),
        };
        let mut manifest = Manifest {
            format_version: MANIFEST_FORMAT_VERSION,
            capture_id: capture.capture_id().to_string(),
            capture_version: 1,
            source: SourceIdentity {
                locator: self.job.source.clone(),
                sha256: source_hash.to_string(),
            },
            policy: self.job.policy.clone(),
            published_at: now_secs(),
            proof: Proof {
                artifact_id: "proof-source".to_string(),
                path: "proofs/source".to_string(),
                mime: mime_for_source(self.source).to_string(),
                sha256: proof_hash,
                size_bytes: proof_size,
                locator: Locator::File,
                created_at: proof_created_at,
                order: None,
            },
            extractions: Vec::new(),
            capabilities: Vec::new(),
            artifacts: Vec::new(),
            discoveries: Vec::new(),
            remote_provenance: None,
        };
        if is_media_source(self.source) {
            capture_local_media(
                self.job,
                &proof_path,
                capture.staging(),
                &mut manifest,
                &budget,
                None,
            );
            if let Err(error) =
                enrich_image_ocr(self.job, capture.staging(), &mut manifest, &budget)
            {
                record_image_ocr_cancellation_failure(&mut manifest, &error);
            }
        } else if is_document_source(self.source) {
            capture_local_document(
                self.job,
                &proof_path,
                capture.staging(),
                &mut manifest,
                &budget,
            );
        }
        if budget.is_cancelled()? {
            return Ok(AcquisitionResult::Cancelled);
        }
        let partial = has_missing_capability(&manifest);
        Ok(AcquisitionResult::Ready(PreparedCapture::new(
            manifest, partial,
        )))
    }
}
