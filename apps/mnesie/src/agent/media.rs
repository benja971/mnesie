//! Ce qu'on tire d'une vidéo ou d'un son : la transcription, les images clés et leur texte.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};

use super::capabilities::{
    blocked_capability, extraction, failed_capability, provider, provider_succeeded,
    record_capability_failure, unresolved_provider, unresolved_provider_for,
};
use super::model::{
    Capability, Extraction, Job, Locator, MODEL_MISSING, Manifest, NOT_APPLICABLE, Provider,
    StructuredError, UNCERTAIN,
};
use super::ocr::{parse_tesseract_tsv, tesseract};
use super::policy::{
    REPLACED_TRANSCRIBER, denied_provider_error, first_denied_provider, policy_allows,
};
use super::storage::{copy_file_limited, sha256_file_limited};
use crate::config::Config;
use crate::confine::Network;
use crate::resource::ResourceBudget;
use crate::{audio, frames, transcribe};

pub(super) fn is_media_source(source: &Path) -> bool {
    source.extension().is_some_and(|extension| {
        matches!(
            extension.to_string_lossy().to_ascii_lowercase().as_str(),
            "aac"
                | "avi"
                | "flac"
                | "m4a"
                | "m4v"
                | "mkv"
                | "mov"
                | "mp3"
                | "mp4"
                | "mpeg"
                | "mpg"
                | "ogg"
                | "opus"
                | "wav"
                | "webm"
        )
    })
}

/// Note qu'une vidéo sans flux audio n'a rien à transcrire. Rend `false` si elle a
/// du son, ou sans certitude : la voix est alors cherchée.
fn record_silent_video(
    job: &Job,
    proof_path: &Path,
    manifest: &mut Manifest,
    budget: &ResourceBudget<'_>,
    media_order: Option<u32>,
) -> bool {
    let silent = first_denied_provider(&job.policy, &["ffprobe"]).is_none()
        && frames::is_silent_video(proof_path, budget).unwrap_or(false);
    if silent {
        for capability in ["audio-extraction", "transcription"] {
            manifest.capabilities.push(Capability {
                name: media_capability_name(media_order, capability),
                state: NOT_APPLICABLE.to_string(),
                provider: unresolved_provider("ffprobe"),
                error: None,
            });
        }
    }
    silent
}

pub(super) fn capture_local_media(
    job: &Job,
    proof_path: &Path,
    staging: &Path,
    manifest: &mut Manifest,
    budget: &ResourceBudget<'_>,
    media_order: Option<u32>,
) {
    let config = match Config::load().context("loading configuration for local media Capture") {
        Ok(config) => config,
        Err(error) => {
            record_media_setup_failure(manifest, &error);
            return;
        }
    };
    let work_dir = media_order.map_or_else(
        || staging.join("work"),
        |order| staging.join(format!("media-work-{order}")),
    );
    if let Err(error) = fs::create_dir_all(&work_dir)
        .with_context(|| format!("creating media work directory {}", work_dir.display()))
    {
        record_media_setup_failure(manifest, &error);
        return;
    }
    let target = MediaExtractionTarget {
        staging,
        work_dir: &work_dir,
        order: media_order,
    };
    let audio_allowed = policy_allows(&job.policy, "ffmpeg");
    // Un Job créé avant Parakeet permettait déjà de transcrire sur ce PC.
    let transcription_allowed = audio_allowed
        && [transcribe::PROVIDER, REPLACED_TRANSCRIBER]
            .iter()
            .any(|provider| policy_allows(&job.policy, provider));
    if has_transcription(manifest, media_order)
        || record_silent_video(job, proof_path, manifest, budget, media_order)
    {
        // Rien à transcrire.
    } else if audio_allowed {
        if let Err(error) = capture_transcription(
            proof_path,
            manifest,
            &config,
            budget,
            transcription_allowed,
            &target,
        ) {
            cleanup_media_extraction(staging, "transcription", manifest, media_order);
            record_capability_failure(
                manifest,
                &media_capability_name(media_order, "transcription"),
                &error,
            );
        }
    } else {
        let error = denied_provider_error("ffmpeg");
        manifest.capabilities.push(blocked_capability(
            &media_capability_name(media_order, "audio-extraction"),
            unresolved_provider("ffmpeg"),
            &error,
        ));
        manifest.capabilities.push(blocked_capability(
            &media_capability_name(media_order, "transcription"),
            unresolved_provider("ffmpeg"),
            &error,
        ));
    }
    if !enforce_media_limits(
        budget,
        staging,
        manifest,
        &media_capability_name(media_order, "transcription"),
        media_order,
    ) {
        cleanup_work_dir(&work_dir, manifest);
        return;
    }
    if let Some(provider) = first_denied_provider(&job.policy, &["ffmpeg", "ffprobe"]) {
        let error = denied_provider_error(provider);
        manifest.capabilities.push(blocked_capability(
            &media_capability_name(media_order, "frames"),
            unresolved_provider(provider),
            &error,
        ));
    } else if let Err(error) = capture_frames(
        proof_path,
        staging,
        manifest,
        &work_dir,
        &config,
        budget,
        media_order,
    ) {
        cleanup_media_extraction(staging, "frames", manifest, media_order);
        record_capability_failure(
            manifest,
            &media_capability_name(media_order, "frames"),
            &error,
        );
    }
    enforce_media_limits(
        budget,
        staging,
        manifest,
        &media_capability_name(media_order, "frames"),
        media_order,
    );
    cleanup_work_dir(&work_dir, manifest);
}

/// Vrai si la Source a donné les paroles avec sa vidéo.
fn has_transcription(manifest: &Manifest, media_order: Option<u32>) -> bool {
    let transcription = media_artifact_id(media_order, "transcription");
    manifest
        .extractions
        .iter()
        .any(|extraction| extraction.artifact_id == transcription)
}

fn cleanup_work_dir(work_dir: &Path, manifest: &mut Manifest) {
    if let Err(error) = fs::remove_dir_all(work_dir)
        .with_context(|| format!("removing media work directory {}", work_dir.display()))
    {
        manifest.capabilities.push(failed_capability(
            "media-work-cleanup",
            unresolved_provider("filesystem"),
            &error,
        ));
    }
}

fn cleanup_media_extraction(
    staging: &Path,
    capability: &str,
    manifest: &mut Manifest,
    media_order: Option<u32>,
) {
    let path = media_extraction_path(staging, capability, media_order);
    let result = if capability == "frames" {
        fs::remove_dir_all(&path)
    } else {
        fs::remove_file(&path)
    };
    match result {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            let error = anyhow::Error::from(error)
                .context(format!("discarding invalid {capability} Extraction"));
            manifest.capabilities.push(failed_capability(
                &format!("{capability}-cleanup"),
                unresolved_provider("filesystem"),
                &error,
            ));
        }
    }
}

pub(super) fn media_capability_name(media_order: Option<u32>, capability: &str) -> String {
    media_order.map_or_else(
        || capability.to_string(),
        |order| format!("media-{order}-{capability}"),
    )
}

fn media_extraction_path(staging: &Path, capability: &str, media_order: Option<u32>) -> PathBuf {
    let directory = media_order.map_or_else(
        || staging.join("extractions"),
        |order| staging.join("extractions").join(format!("media-{order}")),
    );
    if capability == "frames" {
        directory.join("frames")
    } else {
        directory.join("transcription.txt")
    }
}

fn media_extraction_relative(capability: &str, media_order: Option<u32>) -> String {
    media_order.map_or_else(
        || format!("extractions/{capability}.txt"),
        |order| format!("extractions/media-{order}/{capability}.txt"),
    )
}

pub(super) fn media_artifact_id(media_order: Option<u32>, kind: &str) -> String {
    media_order.map_or_else(
        || format!("extraction-{kind}"),
        |order| format!("extraction-media-{order}-{kind}"),
    )
}

struct MediaExtractionTarget<'a> {
    staging: &'a Path,
    work_dir: &'a Path,
    order: Option<u32>,
}

fn capture_transcription(
    proof_path: &Path,
    manifest: &mut Manifest,
    config: &Config,
    budget: &ResourceBudget<'_>,
    transcription_allowed: bool,
    target: &MediaExtractionTarget<'_>,
) -> Result<()> {
    let audio_path = target.work_dir.join("audio.wav");
    let audio_parameters = json!({
        "format": "pcm_s16le",
        "sample_rate_hz": 16_000,
        "channels": 1,
    });
    let audio_provider = match provider("ffmpeg", audio_parameters, &[], budget) {
        Ok(provider) => provider,
        Err(error) => {
            manifest.capabilities.push(failed_capability(
                &media_capability_name(target.order, "audio-extraction"),
                unresolved_provider_for(&error, "ffmpeg"),
                &error,
            ));
            manifest.capabilities.push(blocked_capability(
                &media_capability_name(target.order, "transcription"),
                unresolved_provider(transcribe::PROVIDER),
                &error,
            ));
            return Ok(());
        }
    };
    match audio::extract_audio_limited(proof_path, &audio_path, budget) {
        Ok(()) => {
            manifest.capabilities.push(Capability {
                name: media_capability_name(target.order, "audio-extraction"),
                state: "succeeded".to_string(),
                provider: audio_provider.clone(),
                error: None,
            });
            if transcription_allowed {
                capture_transcription_text(
                    manifest,
                    &audio_path,
                    config,
                    budget,
                    &audio_provider,
                    target,
                )?;
            } else {
                let error = denied_provider_error(transcribe::PROVIDER);
                manifest.capabilities.push(blocked_capability(
                    &media_capability_name(target.order, "transcription"),
                    unresolved_provider(transcribe::PROVIDER),
                    &error,
                ));
            }
        }
        Err(error) => {
            manifest.capabilities.push(failed_capability(
                &media_capability_name(target.order, "audio-extraction"),
                audio_provider,
                &error,
            ));
            manifest.capabilities.push(blocked_capability(
                &media_capability_name(target.order, "transcription"),
                unresolved_provider(transcribe::PROVIDER),
                &error,
            ));
        }
    }
    Ok(())
}

fn capture_transcription_text(
    manifest: &mut Manifest,
    audio_path: &Path,
    config: &Config,
    budget: &ResourceBudget<'_>,
    audio_provider: &Provider,
    target: &MediaExtractionTarget<'_>,
) -> Result<()> {
    let capability = media_capability_name(target.order, "transcription");
    let model_path = config.model_path();
    if !model_path.exists() {
        let error = anyhow!(
            "Modèle de transcription absent : {}. Lance `mnesie --download-model`.",
            model_path.display()
        );
        let mut failure = failed_capability(
            &capability,
            unresolved_provider(transcribe::PROVIDER),
            &error,
        );
        if let Some(error) = &mut failure.error {
            error.code = MODEL_MISSING.to_string();
        }
        manifest.capabilities.push(failure);
        return Ok(());
    }
    let transcription_provider = match transcription_parameters(config, audio_provider, budget)
        .and_then(|parameters| provider(transcribe::PROVIDER, parameters, &[], budget))
    {
        Ok(provider) => provider,
        Err(error) => {
            manifest.capabilities.push(failed_capability(
                &capability,
                unresolved_provider(transcribe::PROVIDER),
                &error,
            ));
            return Ok(());
        }
    };
    let transcription = match transcribe::transcribe_limited(
        &config.model_path(),
        audio_path,
        u32::try_from(config.threads).context("converting transcription thread count")?,
        target.work_dir,
        budget,
    ) {
        Ok(transcription) => transcription,
        Err(error) => {
            manifest.capabilities.push(failed_capability(
                &capability,
                transcription_provider,
                &error,
            ));
            return Ok(());
        }
    };
    let text_path = target.work_dir.join("transcription.txt");
    fs::write(&text_path, format!("{}\n", transcription.text)).context("writing transcription")?;
    let destination = media_extraction_path(target.staging, "transcription", target.order);
    copy_extraction(&text_path, &destination, budget)?;
    // L'identifiant porte le doute jusqu'à la Fiche, qui ne voit pas les Capabilities.
    let kind = if transcription.doubt.is_some() {
        "uncertain-transcription"
    } else {
        "transcription"
    };
    let mut extraction = extraction(
        &media_artifact_id(target.order, kind),
        &media_extraction_relative("transcription", target.order),
        "text/plain",
        &destination,
        None,
        transcription_provider.clone(),
        budget,
    )?;
    if let Some(order) = target.order {
        extraction.proof_artifact_id = format!("media-{order}");
    }
    manifest.extractions.push(extraction);
    manifest.capabilities.push(match transcription.doubt {
        None => Capability {
            name: capability,
            state: "succeeded".to_string(),
            provider: transcription_provider,
            error: None,
        },
        Some(doubt) => Capability {
            name: capability,
            state: UNCERTAIN.to_string(),
            provider: transcription_provider,
            error: Some(StructuredError {
                code: "transcription_uncertain".to_string(),
                message: doubt,
                capability: None,
            }),
        },
    });
    Ok(())
}

fn capture_frames(
    proof_path: &Path,
    staging: &Path,
    manifest: &mut Manifest,
    work_dir: &Path,
    config: &Config,
    budget: &ResourceBudget<'_>,
    media_order: Option<u32>,
) -> Result<()> {
    let frames_dir = work_dir.join("frames");
    let frames_provider = match provider(
        "ffmpeg",
        json!({
            "interval_secs": config.frame_interval_secs,
            "scene_threshold": config.frame_scene_threshold,
            "dedup_window_secs": config.frame_dedup_window_secs,
        }),
        &["ffprobe"],
        budget,
    ) {
        Ok(provider) => provider,
        Err(error) => {
            manifest.capabilities.push(failed_capability(
                &media_capability_name(media_order, "frames"),
                unresolved_provider("ffmpeg"),
                &error,
            ));
            return Ok(());
        }
    };
    let frame_params = frames::FrameExtractionParams {
        interval_secs: config.frame_interval_secs,
        scene_threshold: config.frame_scene_threshold,
        dedup_window_secs: config.frame_dedup_window_secs,
        reading: if policy_allows(&manifest.policy, "tesseract") {
            frames::ScreenReading::Allowed
        } else {
            frames::ScreenReading::Denied
        },
    };
    match frames::extract_frames_limited(proof_path, work_dir, &frames_dir, frame_params, budget) {
        Ok(frame_count) => {
            let destination = media_extraction_path(staging, "frames", media_order);
            if frame_count > 0 {
                capture_frame_extractions(
                    &frames_dir,
                    &destination,
                    manifest,
                    &frames_provider,
                    budget,
                    media_order,
                )?;
            }
            manifest.capabilities.push(Capability {
                name: media_capability_name(media_order, "frames"),
                state: "succeeded".to_string(),
                provider: frames_provider,
                error: None,
            });
        }
        Err(error) => {
            manifest.capabilities.push(failed_capability(
                &media_capability_name(media_order, "frames"),
                frames_provider,
                &error,
            ));
        }
    }
    Ok(())
}

fn capture_frame_extractions(
    frames_dir: &Path,
    destination: &Path,
    manifest: &mut Manifest,
    frames_provider: &Provider,
    budget: &ResourceBudget<'_>,
    media_order: Option<u32>,
) -> Result<()> {
    budget.check()?;
    fs::create_dir_all(destination).with_context(|| {
        format!(
            "creating Frames Extraction directory {}",
            destination.display()
        )
    })?;
    let mut frames = fs::read_dir(frames_dir)
        .with_context(|| format!("reading Frames {}", frames_dir.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()
        .context("reading Frame paths")?;
    frames.sort();
    for (index, frame) in frames.iter().enumerate() {
        budget.check()?;
        let filename = frame.file_name().context("reading Frame filename")?;
        let filename = filename.to_string_lossy();
        let timestamp = frame_timestamp(&filename)?;
        let extraction_path = destination.join(filename.as_ref());
        copy_extraction(frame, &extraction_path, budget)?;
        let artifact_id = media_order.map_or_else(
            || format!("extraction-frame-{index:04}"),
            |order| format!("extraction-media-{order}-frame-{index:04}"),
        );
        let path = media_order.map_or_else(
            || format!("extractions/frames/{filename}"),
            |order| format!("extractions/media-{order}/frames/{filename}"),
        );
        let mut extraction = extraction(
            &artifact_id,
            &path,
            "image/jpeg",
            &extraction_path,
            Some(Locator::MediaTimestamp {
                timestamps_secs: vec![timestamp],
            }),
            frames_provider.clone(),
            budget,
        )?;
        if let Some(order) = media_order {
            extraction.proof_artifact_id = format!("media-{order}");
        }
        manifest.extractions.push(extraction);
    }
    Ok(())
}

/// Instant d'une Frame. `None` pour les autres Extractions.
pub(super) fn frame_time(extraction: &Extraction) -> Option<f64> {
    match &extraction.locator {
        Some(Locator::MediaTimestamp { timestamps_secs }) => timestamps_secs.first().copied(),
        _ => None,
    }
}

pub(super) fn enrich_frame_ocr(
    staging: &Path,
    manifest: &mut Manifest,
    budget: &ResourceBudget<'_>,
) -> Result<()> {
    let stills = std::iter::once(&manifest.proof)
        .chain(&manifest.artifacts)
        .filter(|artifact| artifact.mime.starts_with("image/"))
        .map(|artifact| (artifact.artifact_id.as_str(), None));
    let images = manifest
        .extractions
        .iter()
        .filter(|extraction| extraction.mime.starts_with("image/"))
        .collect::<Vec<_>>();
    let shots = stills
        .chain(
            images
                .iter()
                .map(|image| (image.artifact_id.as_str(), frame_time(image))),
        )
        .collect::<Vec<_>>();
    let chosen = frames::sampled(&shots, frames::MAX_READ_IMAGES)
        .into_iter()
        .filter_map(|position| shots.get(position))
        .map(|(id, _)| *id)
        .collect::<HashSet<_>>();
    let mut by_media: BTreeMap<Option<u32>, Vec<Extraction>> = BTreeMap::new();
    for frame in images {
        if frame_time(frame).is_some() && chosen.contains(frame.artifact_id.as_str()) {
            by_media
                .entry(frame_media_order(&frame.artifact_id))
                .or_default()
                .push(frame.clone());
        }
    }
    for (media_order, frames) in by_media {
        let Some(provider) = frame_ocr_provider(manifest, budget, media_order) else {
            continue;
        };
        let mut succeeded = true;
        for frame in &frames {
            if budget.is_cancelled()? {
                return Ok(());
            }
            succeeded &=
                capture_frame_ocr(frame, staging, media_order, &provider, manifest, budget);
        }
        if succeeded {
            manifest.capabilities.push(Capability {
                name: media_capability_name(media_order, "frame-ocr"),
                state: "succeeded".to_string(),
                provider,
                error: None,
            });
        }
    }
    Ok(())
}

/// `extraction-media-2-frame-0001` vient du média 2.
fn frame_media_order(artifact_id: &str) -> Option<u32> {
    artifact_id
        .strip_prefix("extraction-media-")?
        .split_once("-frame-")?
        .0
        .parse()
        .ok()
}

fn frame_ocr_provider(
    manifest: &mut Manifest,
    budget: &ResourceBudget<'_>,
    media_order: Option<u32>,
) -> Option<Provider> {
    if !policy_allows(&manifest.policy, "tesseract") {
        let error = denied_provider_error("tesseract");
        manifest.capabilities.push(blocked_capability(
            &media_capability_name(media_order, "frame-ocr"),
            unresolved_provider("tesseract"),
            &error,
        ));
        return None;
    }
    match provider("tesseract", json!({ "format": "tsv" }), &[], budget) {
        Ok(provider) => Some(provider),
        Err(error) => {
            manifest.capabilities.push(failed_capability(
                &media_capability_name(media_order, "frame-ocr"),
                unresolved_provider("tesseract"),
                &error,
            ));
            None
        }
    }
}

fn capture_frame_ocr(
    frame: &Extraction,
    staging: &Path,
    media_order: Option<u32>,
    provider: &Provider,
    manifest: &mut Manifest,
    budget: &ResourceBudget<'_>,
) -> bool {
    let result = (|| -> Result<()> {
        let mut command = tesseract();
        command.args([
            staging.join(&frame.path).as_path(),
            Path::new("stdout"),
            Path::new("tsv"),
        ]);
        let output = budget.confined_output(&mut command, Network::None)?;
        provider_succeeded("tesseract", &output)?;
        let (text, regions) = parse_tesseract_tsv(&output.stdout)?;
        let (_, index) = frame
            .artifact_id
            .rsplit_once('-')
            .context("parsing Frame identifier")?;
        let path = Path::new(&frame.path)
            .with_file_name(format!("frame-{index}.ocr.txt"))
            .to_string_lossy()
            .into_owned();
        let output_path = staging.join(&path);
        budget.check_disk_capacity(
            u64::try_from(text.len()).context("converting OCR output size")?,
        )?;
        fs::write(&output_path, text)
            .with_context(|| format!("writing Frame OCR Extraction {}", output_path.display()))?;
        let mut extraction = extraction(
            &format!("{}-ocr", frame.artifact_id),
            &path,
            "text/plain; charset=utf-8",
            &output_path,
            Some(Locator::FrameRegions {
                timestamps_secs: frame_time(frame).into_iter().collect(),
                regions,
            }),
            provider.clone(),
            budget,
        )?;
        extraction
            .proof_artifact_id
            .clone_from(&frame.proof_artifact_id);
        manifest.extractions.push(extraction);
        Ok(())
    })();
    match result {
        Ok(()) => true,
        Err(error) => {
            manifest.capabilities.push(failed_capability(
                &media_capability_name(media_order, "frame-ocr"),
                provider.clone(),
                &error,
            ));
            false
        }
    }
}

fn record_media_setup_failure(manifest: &mut Manifest, error: &anyhow::Error) {
    for capability in ["audio-extraction", "transcription", "frames"] {
        record_capability_failure(manifest, capability, error);
    }
}

fn enforce_media_limits(
    budget: &ResourceBudget<'_>,
    staging: &Path,
    manifest: &mut Manifest,
    capability: &str,
    media_order: Option<u32>,
) -> bool {
    let result = budget.check();
    if let Err(error) = result {
        manifest.extractions.retain(|extraction| {
            let affected = match capability.rsplit('-').next() {
                Some("transcription") => ["transcription", "uncertain-transcription"]
                    .iter()
                    .any(|kind| extraction.artifact_id == media_artifact_id(media_order, kind)),
                Some("frames") => media_order.map_or_else(
                    || extraction.artifact_id.starts_with("extraction-frame-"),
                    |order| {
                        extraction
                            .artifact_id
                            .starts_with(&format!("extraction-media-{order}-frame-"))
                    },
                ),
                _ => false,
            };
            !affected
        });
        let base_capability = capability.rsplit('-').next().unwrap_or(capability);
        cleanup_media_extraction(staging, base_capability, manifest, media_order);
        if manifest
            .capabilities
            .iter()
            .all(|existing| existing.name != capability || existing.state != "not_attempted")
        {
            record_capability_failure(manifest, capability, &error);
        }
        return false;
    }
    true
}

fn copy_extraction(source: &Path, destination: &Path, budget: &ResourceBudget<'_>) -> Result<()> {
    let parent = destination
        .parent()
        .context("resolving Extraction directory")?;
    fs::create_dir_all(parent)
        .with_context(|| format!("creating Extraction directory {}", parent.display()))?;
    copy_file_limited(source, destination, budget).with_context(|| {
        format!(
            "copying Extraction {} to {}",
            source.display(),
            destination.display()
        )
    })
}

fn frame_timestamp(filename: &str) -> Result<f64> {
    filename
        .rsplit_once('-')
        .context("parsing Frame filename")?
        .1
        .strip_suffix("s.jpg")
        .context("parsing Frame timestamp suffix")?
        .parse::<f64>()
        .context("parsing Frame timestamp")
}

fn media_mime(source: &Path) -> &'static str {
    match source
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("aac") => "audio/aac",
        Some("avi") => "video/x-msvideo",
        Some("m4a") => "audio/mp4",
        Some("mkv") => "video/x-matroska",
        Some("mp4" | "m4v") => "video/mp4",
        Some("mpeg" | "mpg") => "video/mpeg",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("ogg") => "audio/ogg",
        Some("opus") => "audio/opus",
        Some("flac") => "audio/flac",
        _ => "application/octet-stream",
    }
}

fn transcription_parameters(
    config: &Config,
    audio_provider: &Provider,
    budget: &ResourceBudget<'_>,
) -> Result<Value> {
    let model_path = config.model_path();
    Ok(json!({
        "threads": config.threads,
        "model": {
            "path": model_path,
            "sha256": sha256_file_limited(&model_path, budget)?,
        },
        "input": {
            "proof_artifact_id": "proof-source",
            "audio_extraction_provider": audio_provider,
        },
    }))
}

pub(super) fn mime_for_source(source: &Path) -> &'static str {
    match source
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("txt" | "md" | "csv" | "log") => "text/plain",
        Some("json") => "application/json",
        Some("xml") => "application/xml",
        Some("pdf") => "application/pdf",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("tif" | "tiff") => "image/tiff",
        _ if is_media_source(source) => media_mime(source),
        _ => "application/octet-stream",
    }
}
