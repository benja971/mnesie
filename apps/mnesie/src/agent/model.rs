//! Les types du domaine : un Job, le manifeste d'une Capture, ses preuves, ses Extractions et qui les a faites.

use anyhow::{Context, Result};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::policy::Policy;
use super::storage::sha256_bytes;
use crate::former_name;

/// État d'une Capability sans objet pour ce média.
pub(super) const NOT_APPLICABLE: &str = "not_applicable";
/// Une transcription qui attend le Modèle : elle se refait quand il arrive.
pub(super) const MODEL_MISSING: &str = "transcription_model_missing";
/// Une transcription publiée, mais dont une partie est mal lue.
pub(super) const UNCERTAIN: &str = "uncertain";
pub(super) const LOCAL_DERIVE_PROVIDER: &str = "mnesie-local-derive";
pub(super) const REMOTE_DERIVE_PROVIDER: &str = "mnesie-remote-derive";
pub const MANIFEST_FORMAT_VERSION: u8 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    #[serde(rename = "job_id")]
    pub(super) id: String,
    pub(super) state: String,
    pub(super) source: String,
    #[serde(default)]
    pub(super) operation: JobOperation,
    pub(super) policy: Policy,
    pub(super) created_at: u64,
    /// Absent tant que le Job attend, et dans ceux d'une ancienne version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) started_at: Option<u64>,
    pub(super) updated_at: u64,
    pub(super) worker_pid: Option<u32>,
    pub(super) capture_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) derive_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) retry_of: Option<String>,
    /// Le lot qui attend ce Job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) batch_id: Option<String>,
    #[serde(default)]
    pub(super) child_capture_ids: Vec<String>,
    #[serde(default)]
    pub(super) checkpoint: Option<ResolutionCheckpoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) batch_items: Vec<BatchItem>,
    pub(super) error: Option<StructuredError>,
}

impl Job {
    /// Début du délai accordé au Job : l'attente dans la file n'en fait pas partie.
    pub(super) fn started_at(&self) -> u64 {
        self.started_at.unwrap_or(self.created_at)
    }

    /// Ce qui complète une Capture déjà gardée laisse passer les nouveaux contenus : un
    /// Envoi n'attend ni une reprise, ni une partie détaillée.
    pub(super) const fn yields_to_sends(&self) -> bool {
        self.batch_id.is_none()
            && match self.operation {
                JobOperation::Derive { .. } | JobOperation::Reextract { .. } => true,
                JobOperation::Capture { .. }
                | JobOperation::Continue { .. }
                | JobOperation::KnowledgeBatch { .. } => false,
            }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct BatchItem {
    pub(super) source: String,
    pub(super) capture_job_id: Option<String>,
    pub(super) capture_id: Option<String>,
    pub(super) derive_job_id: Option<String>,
    pub(super) derive_id: Option<String>,
    /// La Fiche disponible : l'extractive d'abord, puis la description.
    pub(super) reference: Option<Reference>,
    /// `None` quand le lot ne demande rien à un modèle distant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) description: Option<DescriptionState>,
    pub(super) error: Option<StructuredError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum DescriptionState {
    Pending,
    Published,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum JobOperation {
    Capture {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        renderer: Option<WebRenderer>,
    },
    Continue {
        parent_capture_id: String,
        discovery_ids: Vec<String>,
    },
    Reextract {
        capture_id: String,
    },
    Derive {
        capture_id: String,
        recipe: Recipe,
        #[serde(deserialize_with = "former_name::provider")]
        provider: String,
        parameters: Value,
    },
    KnowledgeBatch {
        sources: Vec<String>,
        derive_policy: Policy,
        #[serde(deserialize_with = "former_name::provider")]
        provider: String,
    },
}

impl Default for JobOperation {
    fn default() -> Self {
        Self::Capture { renderer: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub(super) enum WebRenderer {
    Lightpanda,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub(super) enum RecipeKind {
    KnowledgeCard,
    StructuredSummary,
    ProvenClaims,
    Checklist,
    MarkdownNote,
    SourcedAnswer,
    Detail,
}

impl RecipeKind {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::KnowledgeCard => "knowledge-card",
            Self::StructuredSummary => "structured-summary",
            Self::ProvenClaims => "proven-claims",
            Self::Checklist => "checklist",
            Self::MarkdownNote => "markdown-note",
            Self::SourcedAnswer => "sourced-answer",
            Self::Detail => crate::detail_derive::RECIPE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Recipe {
    pub(super) kind: RecipeKind,
    pub(super) target: RecipeTarget,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum RecipeTarget {
    Capture { capture_id: String },
    References { references: Vec<Reference> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct ResolutionCheckpoint {
    pub(super) queue: Vec<QueuedDiscovery>,
    pub(super) attempted_sources: u8,
    pub(super) downloaded_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct QueuedDiscovery {
    pub(super) discovery_id: String,
    pub(super) source: String,
    pub(super) depth: u8,
    pub(super) order: u32,
    #[serde(default)]
    pub(super) order_path: Vec<u32>,
    pub(super) ancestors: Vec<String>,
    #[serde(default)]
    pub(super) kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct StructuredError {
    pub(super) code: String,
    pub(super) message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) capability: Option<String>,
}

impl std::fmt::Display for StructuredError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for StructuredError {}

#[derive(Debug, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(
        default = "legacy_manifest_format_version",
        deserialize_with = "deserialize_manifest_format_version"
    )]
    pub(super) format_version: u8,
    pub(super) capture_id: String,
    #[serde(default = "legacy_capture_version")]
    pub(super) capture_version: u64,
    pub(super) source: SourceIdentity,
    pub(super) policy: Policy,
    pub(super) published_at: u64,
    pub(super) proof: Proof,
    #[serde(default)]
    pub(super) extractions: Vec<Extraction>,
    #[serde(default)]
    pub(super) capabilities: Vec<Capability>,
    #[serde(default)]
    pub(super) artifacts: Vec<Proof>,
    #[serde(default)]
    pub(super) discoveries: Vec<Discovery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) remote_provenance: Option<RemoteProvenance>,
}

const fn legacy_manifest_format_version() -> u8 {
    MANIFEST_FORMAT_VERSION
}

const fn legacy_capture_version() -> u64 {
    1
}

fn deserialize_manifest_format_version<'de, D>(deserializer: D) -> std::result::Result<u8, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let version = u8::deserialize(deserializer)?;
    if version != MANIFEST_FORMAT_VERSION {
        return Err(serde::de::Error::custom(format!(
            "unsupported Capture manifest format version {version}"
        )));
    }
    Ok(version)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct RemoteProvenance {
    pub(super) requested_url: String,
    pub(super) final_url: String,
    pub(super) mime: String,
    pub(super) sha256: String,
    pub(super) size_bytes: u64,
    pub(super) redirect_chain: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) canonical_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) platform: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) post_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) account_handle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) media: Vec<RemoteMediaProvenance>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct RemoteMediaProvenance {
    pub(super) order: u32,
    pub(super) requested_url: String,
    pub(super) final_url: String,
    pub(super) mime: String,
    pub(super) sha256: String,
    pub(super) size_bytes: u64,
    pub(super) redirect_chain: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct SourceIdentity {
    pub(super) locator: String,
    pub(super) sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Proof {
    pub(super) artifact_id: String,
    pub(super) path: String,
    pub(super) mime: String,
    pub(super) sha256: String,
    pub(super) size_bytes: u64,
    pub(super) locator: Locator,
    pub(super) created_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) order: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Extraction {
    pub(super) artifact_id: String,
    pub(super) path: String,
    pub(super) mime: String,
    pub(super) sha256: String,
    pub(super) size_bytes: u64,
    pub(super) locator: Option<Locator>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) locator_provider: Option<Provider>,
    pub(super) provider: Provider,
    pub(super) proof_artifact_id: String,
    pub(super) created_at: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Capability {
    pub(super) name: String,
    pub(super) state: String,
    pub(super) provider: Provider,
    pub(super) error: Option<StructuredError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Provider {
    pub(super) name: String,
    pub(super) version: String,
    pub(super) parameters: Value,
    pub(super) dependencies: Vec<ProviderDependency>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct ProviderDependency {
    pub(super) name: String,
    pub(super) version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub(super) enum Locator {
    File,
    Url {
        value: String,
    },
    MediaTimestamp {
        timestamps_secs: Vec<f64>,
    },
    PdfPages {
        first_page: u32,
        last_page: u32,
    },
    ImageRegions {
        regions: Vec<ImageRegion>,
    },
    FrameRegions {
        timestamps_secs: Vec<f64>,
        regions: Vec<ImageRegion>,
    },
    CssSelector {
        value: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct ImageRegion {
    pub(super) left: u32,
    pub(super) top: u32,
    pub(super) width: u32,
    pub(super) height: u32,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct LedgerEvent {
    pub(super) event: String,
    pub(super) at: u64,
    pub(super) job_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) details: Option<Value>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Serialize)]
pub(super) struct Reference {
    pub(super) capture_id: String,
    pub(super) artifact_id: String,
    pub(super) sha256: String,
    pub(super) locator: Option<Locator>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Discovery {
    #[serde(default, rename = "discovery_id")]
    pub(super) id: String,
    pub(super) source: String,
    pub(super) parent: Reference,
    pub(super) locator: Locator,
    pub(super) order: u32,
    pub(super) status: String,
    pub(super) reason: String,
    #[serde(default)]
    pub(super) kind: Option<String>,
}

pub(super) fn discovery_id(
    parent: &Reference,
    source: &str,
    locator: &Locator,
    order: u32,
) -> Result<String> {
    let identity = serde_json::to_vec(&(parent, source, locator, order))
        .context("serializing Discovery identity")?;
    Ok(sha256_bytes(&identity))
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(super) struct ArtifactMetadata {
    pub(super) artifact_id: String,
    pub(super) path: String,
    pub(super) mime: String,
    pub(super) sha256: String,
    pub(super) size_bytes: u64,
    pub(super) locator: Option<Locator>,
    pub(super) created_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) provider: Option<Provider>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) proof_artifact_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) order: Option<u32>,
}

impl JobOperation {
    /// Une Fiche demandée à ce Provider, et non la partie détaillée.
    pub(super) fn describes_with(&self, wanted: &str) -> bool {
        matches!(self, Self::Derive { recipe, provider, .. }
            if recipe.kind == RecipeKind::KnowledgeCard && provider == wanted)
    }

    pub(super) fn discovery_ids(&self) -> &[String] {
        match self {
            Self::Continue { discovery_ids, .. } => discovery_ids,
            Self::Capture { .. }
            | Self::Reextract { .. }
            | Self::Derive { .. }
            | Self::KnowledgeBatch { .. } => &[],
        }
    }
}
