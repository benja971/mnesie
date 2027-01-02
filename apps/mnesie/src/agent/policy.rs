//! Les Policies : ce qu'une capture a le droit de faire, et avec quelles limites.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::model::{LOCAL_DERIVE_PROVIDER, REMOTE_DERIVE_PROVIDER, RecipeKind};
use super::storage::sha256_bytes;
use super::{publication, youtube_capture};
use crate::{former_name, transcribe};

pub(super) const REPLACED_TRANSCRIBER: &str = "whisper-cli";
pub(super) const POLICY_NAME: &str = "safe-local@1";
pub(super) const REMOTE_DERIVE_POLICY_NAME: &str = "remote-derive@1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Policy {
    pub(super) id: String,
    pub(super) version: u8,
    pub(super) sha256: String,
    pub(super) snapshot: PolicySnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PolicySnapshot {
    pub(super) duplicate_mode: String,
    pub(super) limits: Limits,
    pub(super) allows_remote_calls: bool,
    #[serde(deserialize_with = "former_name::providers")]
    pub(super) allowed_providers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) allowed_recipes: Vec<RecipeKind>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Limits {
    #[serde(rename = "max_depth")]
    pub(super) depth_limit: u8,
    #[serde(rename = "max_sources")]
    pub(super) source_limit: u8,
    #[serde(rename = "max_download_bytes")]
    pub(super) download_byte_limit: u64,
    #[serde(rename = "max_disk_bytes")]
    pub(super) disk_byte_limit: u64,
    #[serde(rename = "max_duration_secs")]
    pub(super) duration_limit_secs: u64,
    #[serde(rename = "max_concurrency")]
    pub(super) concurrency_limit: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyDocument {
    id: String,
    version: u8,
    snapshot: PolicySnapshot,
}

pub(super) fn policy_allows(policy: &Policy, provider: &str) -> bool {
    policy
        .snapshot
        .allowed_providers
        .iter()
        .any(|allowed| allowed == provider)
}

pub(super) fn first_denied_provider<'a>(policy: &Policy, providers: &[&'a str]) -> Option<&'a str> {
    providers
        .iter()
        .copied()
        .find(|provider| !policy_allows(policy, provider))
}

pub(super) fn denied_provider_error(provider: &str) -> anyhow::Error {
    anyhow::anyhow!("Provider `{provider}` is not allowed by Policy")
}

pub(super) fn policy_for(value: &str) -> Result<Policy> {
    if value == REMOTE_DERIVE_POLICY_NAME {
        return remote_derive_policy();
    }
    if value != POLICY_NAME && value != "safe-web@1" {
        let document: PolicyDocument =
            serde_json::from_str(value).context("parsing Policy JSON")?;
        return normalize_policy(document.id, document.version, document.snapshot);
    }
    let limits = Limits {
        depth_limit: 2,
        source_limit: 50,
        download_byte_limit: 2 * 1024 * 1024 * 1024,
        disk_byte_limit: 10 * 1024 * 1024 * 1024,
        duration_limit_secs: 30 * 60,
        concurrency_limit: 2,
    };
    let mut allowed_providers = vec![
        "ffmpeg".to_string(),
        "ffprobe".to_string(),
        transcribe::PROVIDER.to_string(),
        "pdftotext".to_string(),
        "pdfinfo".to_string(),
        "tesseract".to_string(),
    ];
    let allowed_recipes = if value == POLICY_NAME {
        allowed_providers.push(LOCAL_DERIVE_PROVIDER.to_string());
        vec![
            RecipeKind::KnowledgeCard,
            RecipeKind::StructuredSummary,
            RecipeKind::ProvenClaims,
            RecipeKind::Checklist,
            RecipeKind::MarkdownNote,
            RecipeKind::SourcedAnswer,
        ]
    } else {
        allowed_providers.extend([
            "page-renderer".to_string(),
            "lightpanda".to_string(),
            "instagram-provider".to_string(),
            "linkedin-provider".to_string(),
            youtube_capture::PROVIDER.to_string(),
            "mnesie-binary-acquirer".to_string(),
            "yt-dlp".to_string(),
        ]);
        Vec::new()
    };
    let snapshot = PolicySnapshot {
        duplicate_mode: "reuse".to_string(),
        limits,
        allows_remote_calls: value == "safe-web@1",
        allowed_providers,
        allowed_recipes,
    };
    normalize_policy(
        if value == POLICY_NAME {
            "safe-local".to_string()
        } else {
            "safe-web".to_string()
        },
        1,
        snapshot,
    )
}

/// Seule Policy qui laisse sortir le contenu d'une Capture, et seulement vers
/// le modèle que l'utilisateur a déclaré dans sa configuration.
fn remote_derive_policy() -> Result<Policy> {
    let mut snapshot = policy_for(POLICY_NAME)?.snapshot;
    snapshot.allows_remote_calls = true;
    snapshot.allowed_providers = vec![REMOTE_DERIVE_PROVIDER.to_string()];
    snapshot.allowed_recipes = vec![RecipeKind::KnowledgeCard, RecipeKind::Detail];
    normalize_policy("remote-derive".to_string(), 1, snapshot)
}

pub(super) fn normalize_policy(
    id: String,
    version: u8,
    snapshot: PolicySnapshot,
) -> Result<Policy> {
    const LOCAL_PROVIDERS: &[&str] = &[
        "ffmpeg",
        "ffprobe",
        transcribe::PROVIDER,
        "pdftotext",
        "pdfinfo",
        "tesseract",
        LOCAL_DERIVE_PROVIDER,
    ];
    const WEB_PROVIDERS: &[&str] = &[
        "ffmpeg",
        "ffprobe",
        transcribe::PROVIDER,
        "pdftotext",
        "pdfinfo",
        "tesseract",
        "page-renderer",
        "lightpanda",
        "instagram-provider",
        "linkedin-provider",
        youtube_capture::PROVIDER,
        "mnesie-binary-acquirer",
        "yt-dlp",
    ];
    let valid_identity = matches!(
        (id.as_str(), version),
        ("safe-local" | "safe-web" | "remote-derive", 1)
    );
    if !valid_identity {
        bail!("invalid Policy identity {id}@{version}");
    }
    if !matches!(
        snapshot.duplicate_mode.as_str(),
        "reuse" | "create" | "fail" | publication::REFRESH
    ) {
        bail!("invalid Policy duplicate_mode");
    }
    if snapshot
        .allowed_providers
        .iter()
        .any(|provider| provider == REPLACED_TRANSCRIBER)
    {
        bail!(
            "Provider `{REPLACED_TRANSCRIBER}` is no longer used: allow `{}` instead",
            transcribe::PROVIDER
        );
    }
    let limits = &snapshot.limits;
    if limits.depth_limit == 0
        || limits.source_limit == 0
        || limits.download_byte_limit == 0
        || limits.disk_byte_limit == 0
        || limits.duration_limit_secs == 0
        || limits.concurrency_limit == 0
    {
        bail!("invalid Policy limits");
    }
    let (allows_remote_calls, allowed_providers) = match id.as_str() {
        "safe-local" => (false, LOCAL_PROVIDERS),
        "remote-derive" => (true, &[REMOTE_DERIVE_PROVIDER][..]),
        _ => (true, WEB_PROVIDERS),
    };
    if snapshot.allows_remote_calls != allows_remote_calls
        || snapshot
            .allowed_providers
            .iter()
            .any(|provider| !allowed_providers.contains(&provider.as_str()))
        || (id == "safe-web" && !snapshot.allowed_recipes.is_empty())
        || (id == "remote-derive"
            // Sans `Detail` : une Policy enregistrée avant la partie détaillée.
            && snapshot.allowed_recipes != [RecipeKind::KnowledgeCard]
            && snapshot.allowed_recipes != [RecipeKind::KnowledgeCard, RecipeKind::Detail])
        || snapshot.allowed_recipes.iter().any(|recipe| {
            !matches!(
                recipe,
                RecipeKind::KnowledgeCard
                    | RecipeKind::StructuredSummary
                    | RecipeKind::ProvenClaims
                    | RecipeKind::Checklist
                    | RecipeKind::MarkdownNote
                    | RecipeKind::SourcedAnswer
                    | RecipeKind::Detail
            )
        })
    {
        bail!("inconsistent Policy allowlists");
    }
    let canonical_snapshot =
        serde_json::to_value(&snapshot).context("normalizing Policy snapshot")?;
    let snapshot_bytes =
        serde_json::to_vec(&canonical_snapshot).context("serializing Policy snapshot")?;
    Ok(Policy {
        id,
        version,
        sha256: sha256_bytes(&snapshot_bytes),
        snapshot,
    })
}
