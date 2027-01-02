//! Ce qu'un Provider a réussi, raté ou n'a pas eu le droit de faire pour une Capture.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::model::{
    Capability, Extraction, LOCAL_DERIVE_PROVIDER, Locator, Manifest, NOT_APPLICABLE, Provider,
    ProviderDependency, REMOTE_DERIVE_PROVIDER, StructuredError, UNCERTAIN,
};
use super::storage::{file_size, now_secs, sha256_file_limited};
use crate::resource::ResourceBudget;

pub(super) fn provider_succeeded(name: &str, output: &std::process::Output) -> Result<()> {
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    bail!("{name} failed with {}: {}", output.status, stderr.trim());
}

/// Vrai si une étape a échoué ou n'a pas pu être tentée. Une vidéo muette n'a
/// rien à transcrire : il ne lui manque rien.
pub(super) fn has_missing_capability(manifest: &Manifest) -> bool {
    manifest.capabilities.iter().any(|capability| {
        !matches!(
            capability.state.as_str(),
            "succeeded" | NOT_APPLICABLE | UNCERTAIN
        )
    })
}

pub(super) fn failed_capability(
    name: &str,
    provider: Provider,
    error: &anyhow::Error,
) -> Capability {
    Capability {
        name: name.to_string(),
        state: "failed".to_string(),
        provider,
        error: Some(StructuredError {
            code: "capability_failed".to_string(),
            message: format!("{error:#}"),
            capability: None,
        }),
    }
}

pub(super) fn blocked_capability(
    name: &str,
    provider: Provider,
    error: &anyhow::Error,
) -> Capability {
    Capability {
        name: name.to_string(),
        state: "not_attempted".to_string(),
        provider,
        error: Some(StructuredError {
            code: "capability_blocked".to_string(),
            message: format!("required capability failed: {error:#}"),
            capability: None,
        }),
    }
}

pub(super) fn record_capability_failure(
    manifest: &mut Manifest,
    name: &str,
    error: &anyhow::Error,
) {
    if let Some(capability) = manifest
        .capabilities
        .iter_mut()
        .find(|capability| capability.name == name)
    {
        capability.state = "failed".to_string();
        capability.error = Some(StructuredError {
            code: "capability_failed".to_string(),
            message: format!("{error:#}"),
            capability: None,
        });
    } else {
        manifest.capabilities.push(failed_capability(
            name,
            unresolved_provider("unknown"),
            error,
        ));
    }
}

pub(super) fn extraction(
    artifact_id: &str,
    path: &str,
    mime: &str,
    file: &Path,
    locator: Option<Locator>,
    provider: Provider,
    budget: &ResourceBudget<'_>,
) -> Result<Extraction> {
    Ok(Extraction {
        artifact_id: artifact_id.to_string(),
        path: path.to_string(),
        mime: mime.to_string(),
        sha256: sha256_file_limited(file, budget)?,
        size_bytes: file_size(file)?,
        locator,
        locator_provider: None,
        provider,
        proof_artifact_id: "proof-source".to_string(),
        created_at: now_secs(),
    })
}

pub(super) fn provider(
    name: &str,
    parameters: Value,
    dependencies: &[&str],
    budget: &ResourceBudget<'_>,
) -> Result<Provider> {
    let path = provider_path(name)?;
    let dependencies = dependencies
        .iter()
        .map(|dependency| {
            let path = provider_path(dependency)?;
            Ok(ProviderDependency {
                name: (*dependency).to_string(),
                version: format!("sha256:{}", sha256_file_limited(&path, budget)?),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Provider {
        name: name.to_string(),
        version: format!("sha256:{}", sha256_file_limited(&path, budget)?),
        parameters,
        dependencies,
    })
}

pub(super) fn provider_path(name: &str) -> Result<PathBuf> {
    let from_path = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|directory| directory.join(name))
            .find(|candidate| candidate.is_file())
    });
    if let Some(path) = from_path {
        return Ok(path);
    }
    if matches!(name, LOCAL_DERIVE_PROVIDER | REMOTE_DERIVE_PROVIDER) {
        return std::env::current_exe().context("resolving bundled Derive Provider");
    }
    Err(anyhow::anyhow!("resolving Provider binary `{name}`"))
}

pub(super) fn unresolved_provider(name: &str) -> Provider {
    Provider {
        name: name.to_string(),
        version: "unresolved".to_string(),
        parameters: Value::Null,
        dependencies: Vec::new(),
    }
}

pub(super) fn unresolved_provider_for(error: &anyhow::Error, fallback: &str) -> Provider {
    let name = if format!("{error:#}").contains("`ffprobe`") {
        "ffprobe"
    } else {
        fallback
    };
    unresolved_provider(name)
}
