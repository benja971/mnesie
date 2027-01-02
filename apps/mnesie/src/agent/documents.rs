//! Le texte d'un PDF, d'une image ou d'un document, par OCR s'il le faut.

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::capabilities::{
    failed_capability, provider, provider_succeeded, record_capability_failure, unresolved_provider,
};
use super::media::{enrich_frame_ocr, frame_time, mime_for_source};
use super::model::{Capability, Extraction, Job, Locator, Manifest, Provider, StructuredError};
use super::ocr::{parse_tesseract_tsv, tesseract};
use super::policy::{denied_provider_error, policy_allows};
use super::storage::{file_size, now_secs, sha256_file_limited};
use crate::confine::Network;
use crate::resource::ResourceBudget;

pub(super) fn is_document_source(source: &Path) -> bool {
    matches!(
        mime_for_source(source),
        "application/pdf" | "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/tiff"
    )
}

pub(super) fn capture_local_document(
    job: &Job,
    proof_path: &Path,
    staging: &Path,
    manifest: &mut Manifest,
    budget: &ResourceBudget<'_>,
) {
    let result = match mime_for_source(Path::new(&job.source)) {
        "application/pdf" => extract_pdf_document(job, proof_path, staging, manifest, budget),
        mime if mime.starts_with("image/") => {
            extract_image_document(job, proof_path, staging, manifest, budget)
        }
        _ => return,
    };
    if let Err(error) = result {
        let (name, provider, code, error) = *error;
        discard_document_extractions(staging, manifest);
        manifest.capabilities.push(Capability {
            name: name.to_string(),
            state: if code == "provider_not_allowed" {
                "not_attempted".to_string()
            } else {
                "failed".to_string()
            },
            provider,
            error: Some(StructuredError {
                code: code.to_string(),
                message: format!("{error:#}"),
                capability: None,
            }),
        });
    }
}

type DocumentFailure = Box<(&'static str, Provider, &'static str, anyhow::Error)>;

fn document_failure(
    capability: &'static str,
    provider: Provider,
    code: &'static str,
    error: anyhow::Error,
) -> DocumentFailure {
    Box::new((capability, provider, code, error))
}

fn extract_pdf_document(
    job: &Job,
    proof_path: &Path,
    staging: &Path,
    manifest: &mut Manifest,
    budget: &ResourceBudget<'_>,
) -> std::result::Result<(), DocumentFailure> {
    const CAPABILITY: &str = "pdf-text-extraction";
    if !policy_allows(&job.policy, "pdftotext") {
        return Err(document_failure(
            CAPABILITY,
            unresolved_provider("pdftotext"),
            "provider_not_allowed",
            denied_provider_error("pdftotext"),
        ));
    }
    if !policy_allows(&job.policy, "pdfinfo") {
        return Err(document_failure(
            CAPABILITY,
            unresolved_provider("pdfinfo"),
            "provider_not_allowed",
            denied_provider_error("pdfinfo"),
        ));
    }
    let text_provider = document_provider("pdftotext", json!({ "arguments": ["-layout"] }), budget)
        .map_err(|error| {
            document_failure(
                CAPABILITY,
                unresolved_provider("pdftotext"),
                "extraction_failed",
                error,
            )
        })?;
    let locator_provider = document_provider("pdfinfo", Value::Null, budget).map_err(|error| {
        document_failure(
            CAPABILITY,
            unresolved_provider("pdfinfo"),
            "extraction_failed",
            error,
        )
    })?;
    let page_count = pdf_page_count(proof_path, budget).map_err(|error| {
        document_failure(
            CAPABILITY,
            locator_provider.clone(),
            "extraction_failed",
            error,
        )
    })?;
    let output_dir = staging.join("extractions");
    fs::create_dir_all(&output_dir)
        .with_context(|| format!("creating PDF Extraction directory {}", output_dir.display()))
        .map_err(|error| {
            document_failure(
                CAPABILITY,
                text_provider.clone(),
                "extraction_failed",
                error,
            )
        })?;
    let output_path = output_dir.join("pdf-text.txt");
    let mut command = Command::new("pdftotext");
    command.args(["-layout"]).arg(proof_path).arg(&output_path);
    budget
        .confined_output(&mut command, Network::None)
        .and_then(|output| provider_succeeded("pdftotext", &output))
        .map_err(|error| {
            document_failure(
                CAPABILITY,
                text_provider.clone(),
                "extraction_failed",
                error,
            )
        })?;
    let extraction = document_extraction(
        "extraction-pdf-text",
        "extractions/pdf-text.txt",
        &output_path,
        Locator::PdfPages {
            first_page: 1,
            last_page: page_count,
        },
        Some(locator_provider),
        text_provider.clone(),
        budget,
    )
    .map_err(|error| {
        document_failure(
            CAPABILITY,
            text_provider.clone(),
            "extraction_failed",
            error,
        )
    })?;
    manifest.extractions.push(extraction);
    manifest.capabilities.push(Capability {
        name: CAPABILITY.to_string(),
        state: "succeeded".to_string(),
        provider: text_provider,
        error: None,
    });
    Ok(())
}

fn extract_image_document(
    job: &Job,
    proof_path: &Path,
    staging: &Path,
    manifest: &mut Manifest,
    budget: &ResourceBudget<'_>,
) -> std::result::Result<(), DocumentFailure> {
    const CAPABILITY: &str = "image-ocr";
    let (extraction, provider) = ocr_image(
        job,
        staging,
        OcrTarget {
            image_path: proof_path,
            relative_path: "extractions/ocr.txt",
            artifact_id: "extraction-image-ocr",
            proof_artifact_id: "proof-source",
        },
        budget,
    )
    .map_err(|error| {
        let error = *error;
        document_failure(CAPABILITY, error.provider, error.code, error.error)
    })?;
    manifest.extractions.push(extraction);
    manifest.capabilities.push(Capability {
        name: CAPABILITY.to_string(),
        state: "succeeded".to_string(),
        provider,
        error: None,
    });
    Ok(())
}

struct OcrFailure {
    provider: Provider,
    code: &'static str,
    error: anyhow::Error,
}

#[derive(Clone, Copy)]
struct OcrTarget<'a> {
    image_path: &'a Path,
    relative_path: &'a str,
    artifact_id: &'a str,
    proof_artifact_id: &'a str,
}

const fn ocr_extraction_failure(provider: Provider, error: anyhow::Error) -> OcrFailure {
    OcrFailure {
        provider,
        code: "extraction_failed",
        error,
    }
}

fn ocr_image(
    job: &Job,
    staging: &Path,
    target: OcrTarget<'_>,
    budget: &ResourceBudget<'_>,
) -> std::result::Result<(Extraction, Provider), Box<OcrFailure>> {
    if !policy_allows(&job.policy, "tesseract") {
        return Err(Box::new(OcrFailure {
            provider: unresolved_provider("tesseract"),
            code: "provider_not_allowed",
            error: denied_provider_error("tesseract"),
        }));
    }
    let provider =
        document_provider("tesseract", json!({ "format": "tsv" }), budget).map_err(|error| {
            Box::new(ocr_extraction_failure(
                unresolved_provider("tesseract"),
                error,
            ))
        })?;
    let mut command = tesseract();
    command.args([target.image_path, Path::new("stdout"), Path::new("tsv")]);
    let output = budget
        .confined_output(&mut command, Network::None)
        .map_err(|error| Box::new(ocr_extraction_failure(provider.clone(), error)))?;
    provider_succeeded("tesseract", &output)
        .map_err(|error| Box::new(ocr_extraction_failure(provider.clone(), error)))?;
    let (text, regions) = parse_tesseract_tsv(&output.stdout)
        .map_err(|error| Box::new(ocr_extraction_failure(provider.clone(), error)))?;
    let output_path = staging.join(target.relative_path);
    let output_dir = output_path
        .parent()
        .context("resolving OCR Extraction directory")
        .map_err(|error| Box::new(ocr_extraction_failure(provider.clone(), error)))?;
    fs::create_dir_all(output_dir)
        .with_context(|| format!("creating OCR Extraction directory {}", output_dir.display()))
        .map_err(|error| Box::new(ocr_extraction_failure(provider.clone(), error)))?;
    budget
        .check_disk_capacity(
            u64::try_from(text.len())
                .context("converting OCR output size")
                .map_err(|error| Box::new(ocr_extraction_failure(provider.clone(), error)))?,
        )
        .map_err(|error| Box::new(ocr_extraction_failure(provider.clone(), error)))?;
    fs::write(&output_path, text)
        .with_context(|| format!("writing OCR Extraction {}", output_path.display()))
        .map_err(|error| ocr_extraction_failure(provider.clone(), error))?;
    let mut extraction = document_extraction(
        target.artifact_id,
        target.relative_path,
        &output_path,
        Locator::ImageRegions { regions },
        None,
        provider.clone(),
        budget,
    )
    .map_err(|error| Box::new(ocr_extraction_failure(provider.clone(), error)))?;
    extraction.proof_artifact_id = target.proof_artifact_id.to_string();
    Ok((extraction, provider))
}

/// Lit le texte des images fixes, puis celui des Frames choisies : lire toutes les
/// Frames prend plusieurs minutes et répète le même texte.
pub fn enrich_image_ocr(
    job: &Job,
    staging: &Path,
    manifest: &mut Manifest,
    budget: &ResourceBudget<'_>,
) -> Result<()> {
    enrich_frame_ocr(staging, manifest, budget)?;
    let already_extracted = |artifact_id: &str| {
        manifest
            .extractions
            .iter()
            .any(|extraction| extraction.artifact_id == format!("{artifact_id}-ocr"))
    };
    let mut images = manifest
        .artifacts
        .iter()
        .filter(|artifact| {
            artifact.mime.starts_with("image/") && !already_extracted(&artifact.artifact_id)
        })
        .map(|artifact| {
            (
                artifact.artifact_id.clone(),
                artifact.path.clone(),
                artifact.artifact_id.clone(),
            )
        })
        .collect::<Vec<_>>();
    images.extend(
        manifest
            .extractions
            .iter()
            .filter(|artifact| {
                artifact.mime.starts_with("image/")
                    && frame_time(artifact).is_none()
                    && !already_extracted(&artifact.artifact_id)
            })
            .map(|artifact| {
                (
                    artifact.artifact_id.clone(),
                    artifact.path.clone(),
                    artifact.artifact_id.clone(),
                )
            }),
    );
    for (source_artifact_id, source_path, proof_artifact_id) in images {
        if budget.is_cancelled()? {
            return Ok(());
        }
        let capability = format!("image-ocr-{source_artifact_id}");
        let artifact_id = format!("{source_artifact_id}-ocr");
        let relative_path = format!("extractions/ocr/{source_artifact_id}.txt");
        match ocr_image(
            job,
            staging,
            OcrTarget {
                image_path: &staging.join(source_path),
                relative_path: &relative_path,
                artifact_id: &artifact_id,
                proof_artifact_id: &proof_artifact_id,
            },
            budget,
        ) {
            Ok((extraction, provider)) => {
                manifest.extractions.push(extraction);
                manifest.capabilities.push(Capability {
                    name: capability,
                    state: "succeeded".to_string(),
                    provider,
                    error: None,
                });
            }
            Err(error) => {
                let error = *error;
                manifest.capabilities.push(Capability {
                    name: capability,
                    state: if error.code == "provider_not_allowed" {
                        "not_attempted".to_string()
                    } else {
                        "failed".to_string()
                    },
                    provider: error.provider,
                    error: Some(StructuredError {
                        code: error.code.to_string(),
                        message: format!("{:#}", error.error),
                        capability: None,
                    }),
                });
            }
        }
    }
    Ok(())
}

fn document_provider(
    name: &str,
    parameters: Value,
    budget: &ResourceBudget<'_>,
) -> Result<Provider> {
    provider(name, parameters, &[], budget)
}

fn pdf_page_count(proof_path: &Path, budget: &ResourceBudget<'_>) -> Result<u32> {
    let mut command = Command::new("pdfinfo");
    command.arg(proof_path);
    let output = budget.confined_output(&mut command, Network::None)?;
    provider_succeeded("pdfinfo", &output)?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .find_map(|line| line.strip_prefix("Pages:")?.trim().parse::<u32>().ok())
        .filter(|pages| *pages > 0)
        .context("reading PDF page count")
}

fn document_extraction(
    artifact_id: &str,
    path: &str,
    file: &Path,
    locator: Locator,
    locator_provider: Option<Provider>,
    provider: Provider,
    budget: &ResourceBudget<'_>,
) -> Result<Extraction> {
    Ok(Extraction {
        artifact_id: artifact_id.to_string(),
        path: path.to_string(),
        mime: "text/plain; charset=utf-8".to_string(),
        sha256: sha256_file_limited(file, budget)?,
        size_bytes: file_size(file)?,
        locator: Some(locator),
        locator_provider,
        provider,
        proof_artifact_id: "proof-source".to_string(),
        created_at: now_secs(),
    })
}

fn discard_document_extractions(staging: &Path, manifest: &mut Manifest) {
    let path = staging.join("extractions");
    match fs::remove_dir_all(&path) {
        Ok(()) => manifest.extractions.retain(|extraction| {
            !matches!(
                extraction.artifact_id.as_str(),
                "extraction-pdf-text" | "extraction-image-ocr"
            )
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => record_capability_failure(
            manifest,
            "document-extraction-cleanup",
            &anyhow::Error::from(error).context("discarding invalid document Extraction"),
        ),
    }
}

pub(super) fn record_image_ocr_cancellation_failure(
    manifest: &mut Manifest,
    error: &anyhow::Error,
) {
    manifest.capabilities.push(failed_capability(
        "image-ocr-cancellation-check",
        unresolved_provider("resource-budget"),
        error,
    ));
}
