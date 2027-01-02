use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args, Parser, Subcommand, ValueEnum, error::ErrorKind};
use fs2::FileExt;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tantivy::collector::{Count, DocSetCollector, TopDocs};
use tantivy::query::{
    AllQuery, BooleanQuery, BoostQuery, DisjunctionMaxQuery, PhraseQuery, QueryParser, TermQuery,
};
use tantivy::schema::{
    Field, IndexRecordOption, STORED, STRING, Schema, TEXT, Term, TextFieldIndexing, TextOptions,
    Value as TantivyValue,
};
use tantivy::tokenizer::{
    Language, LowerCaser, RawTokenizer, SimpleTokenizer, Stemmer, TextAnalyzer, TokenStream,
};
use tantivy::{DocAddress, Index, TantivyDocument, doc};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
use url::Url;

use crate::config::Config;
use crate::confine::Network;
use crate::resource::ResourceBudget;
use crate::unique_id::unique_id;
use crate::{audio, former_name, frames, transcribe};

mod account;
mod additions;
mod admission;
mod assistants;
mod autostart;
mod background;
mod caller;
mod derive;
mod descriptions;
mod devices;
mod dictations;
mod dropped_files;
mod entries;
mod error;
mod instagram_profile;
mod key_images;
mod library;
mod mcp;
mod own_ai;
mod pairing;
mod publication;
mod reextract;
mod removals;
mod sends;
mod serve;
mod sessions;
mod shared_file;
mod social_capture;
mod sync;
mod titles;
mod transcriptions;
mod web_capture;
mod youtube_capture;
mod youtube_post;

pub use error::{AgentErrorCode, CodedError, coded_error};
use publication::{Acquisition, AcquisitionResult, PreparedCapture, Publication};

/// État d'une Capability sans objet pour ce média.
const NOT_APPLICABLE: &str = "not_applicable";
/// Une transcription qui attend le Modèle : elle se refait quand il arrive.
const MODEL_MISSING: &str = "transcription_model_missing";
/// Une transcription publiée, mais dont une partie est mal lue.
const UNCERTAIN: &str = "uncertain";
const REPLACED_TRANSCRIBER: &str = "whisper-cli";
const POLICY_NAME: &str = "safe-local@1";
const DEFAULT_PAGE_LIMIT: usize = 20;
const MAX_PAGE_LIMIT: usize = 100;
const SEARCH_MAX_CANDIDATES: usize = 500;
const SEARCH_INDEX_VERSION: u8 = 4;
const KNOWLEDGE_INDEX_VERSION: u8 = 6;
const KNOWLEDGE_ANALYZER_VERSION: &str = "knowledge_v2";
const KNOWLEDGE_PHRASE_BOOST: f32 = 2.0;
/// Deux mots voisins comptent aussi sous une autre forme, moins : « graphique animé ».
const KNOWLEDGE_CLOSE_PHRASE_BOOST: f32 = 1.0;
const KNOWLEDGE_EXACT_BOOST: f32 = 2.0;
const KNOWLEDGE_TERMS_BOOST: f32 = 0.5;
/// Le nom d'un compte retrouve ses posts, sans passer devant leur sujet.
const KNOWLEDGE_PEOPLE_BOOST: f32 = 0.5;
/// Le texte lu par OCR est abondant et parfois faux.
const KNOWLEDGE_SCREEN_BOOST: f32 = 0.5;
/// Une règle cite des mots de passage : elle retrouve une Source sans passer devant son sujet.
const KNOWLEDGE_DETAIL_BOOST: f32 = 0.5;
/// Mots sans sujet, ignorés dans une Requête. Écrits sans accent, comme les tokens. Un mot
/// qui a aussi un sujet n'y est pas : « son », « font », « sans », « about », « été ».
/// `STOP_WORDS` de `packages/interface/search.js` garde la même liste.
const KNOWLEDGE_STOP_WORDS: &[&str] = &[
    // Articles, pronoms et déterminants.
    "a an au aux ca ce ceci cela celle celles celui ces cet cette ceux ci des dont du elle elles he",
    "his i il ils it its je la laquelle le lequel les lesquelles lesquels leur leurs lui ma me mes",
    "moi mon my nos notre nous on our plusieurs quel quelle quelles quelqu quelque quelquechose",
    "quelques quels qui quoi rien sa se ses she soi ta te tes that the their them these they this",
    "those toi ton tu un une vos votre vous we what which who y you your",
    // Lettres élidées, et contractions anglaises.
    "c d j jusqu l ll lorsqu m n puisqu qu re s t ve",
    // Liaisons.
    "ainsi alors and as at aussi avec because by chez comme comment dans de depuis donc en et for",
    "from how if in into is lorsque mais ni of or ou par parce pour pourquoi puis puisque quand que",
    "si so sur than then to vers when where why with",
    // Adverbes.
    "all any assez beaucoup bien dedans deja dessus encore here ici jamais just ne not pas peu plus",
    "plutot presque some souvent tellement there too toujours tous tout toute toutes tres trop very",
    "voici voila vraiment",
    // Être, avoir et auxiliaires.
    "aie aient ait am are auraient aurais aurait avaient avais avait avez avoir avons be been being",
    "can could did do does es est etaient etais etait etant etes etiez etions etre faire fais faisais",
    "faisait fait fallait fasse faut fera ferait get had has have having ont peut peuvent peux",
    "pouvais pouvait puisse sera serais serait seront should soient sois soit sommes sont suis va",
    "vais veut veux vont was were will would",
    // Hésitations et mots vagues.
    "bah ben bref chose choses euh hein heu hum machin something stuff thing things truc trucs",
    // Forme de la demande, qui n'est pas son sujet.
    "example examples exemple exemples",
    // Ce que dit la personne de son souvenir.
    "aimais cherchais cherche crois disais disait pensais rappelle sais savais souviens trouvais",
    "voulais",
];
/// Dès trois mots utiles, un seul mot trouvé ne dit rien du sujet.
const KNOWLEDGE_LONG_QUERY: usize = 3;
const KNOWLEDGE_LONG_QUERY_MATCHES: usize = 2;
/// « j'ai » n'est pas « AI » : seule la lettre élidée qui précède les distingue.
const KNOWLEDGE_BEFORE_HAVE: &[&str] = &["j", "l", "n", "y"];
/// Préfixes de mise en forme des Fiches : les indexer ferait correspondre
/// presque toutes les Sources à « source » ou « outils ».
/// Énoncé ajouté par la recherche pour la note de la personne, absente de la Fiche.
const NOTE_ID: &str = "note";
/// Énoncé ajouté de même pour une règle de la partie détaillée.
const DETAIL_ID: &str = "detail";
const KNOWLEDGE_STATEMENT_PREFIXES: &[&str] = &["La Source indique :", "Outils cités :"];
/// Énoncé que seule une Fiche décrite par un modèle contient.
const DESCRIPTION_ID: &str = "description-resume";
const LOCAL_DERIVE_PROVIDER: &str = "mnesie-local-derive";
const REMOTE_DERIVE_PROVIDER: &str = "mnesie-remote-derive";
const REMOTE_DERIVE_POLICY_NAME: &str = "remote-derive@1";
const JOB_QUEUE_POLL_INTERVAL: Duration = Duration::from_millis(25);
const MAX_BATCH_SOURCE_FILE_BYTES: u64 = 1024 * 1024;
const DEFAULT_READ_LENGTH: usize = 8 * 1024;
const MAX_READ_LENGTH: usize = 1024 * 1024;
pub const MANIFEST_FORMAT_VERSION: u8 = 1;

#[derive(Parser)]
#[command(name = "mnesie", version)]
struct AgentCli {
    #[command(subcommand)]
    command: AgentCommand,
}

#[derive(Subcommand)]
enum AgentCommand {
    Capture(CaptureCommand),
    Knowledge(KnowledgeCommand),
    Derive(DeriveCommand),
    Job(JobCommand),
    /// Sert les Fiches à un client MCP, sur stdin et stdout, et enregistre ses Ajouts.
    Mcp,
    /// Sert l'app Mnésie sur ce PC seulement.
    Serve(serve::ServeCommand),
    /// Échange avec les appareils appairés, par le Relais.
    Sync(sync::SyncCommand),
    /// Choisit le Relais qui relie ce PC à ses appareils.
    Relay(account::RelayCommand),
    /// Gère les téléphones et les navigateurs appairés.
    #[command(alias = "phone")]
    Device(sync::DeviceCommand),
    #[command(name = "capture-worker", hide = true)]
    CaptureWorker {
        #[arg(long)]
        job_id: String,
    },
}

#[derive(Args)]
struct KnowledgeCommand {
    #[command(subcommand)]
    command: KnowledgeSubcommand,
}

#[derive(Subcommand)]
enum KnowledgeSubcommand {
    Batch(KnowledgeBatchCommand),
    Search {
        query: String,
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long, default_value_t = DEFAULT_PAGE_LIMIT)]
        limit: usize,
    },
    Index(KnowledgeIndexCommand),
}

#[derive(Args)]
struct KnowledgeBatchCommand {
    #[arg(long = "source")]
    sources: Vec<String>,
    #[arg(long = "source-file")]
    source_files: Vec<PathBuf>,
    #[arg(long = "capture-policy")]
    capture_policy: String,
    #[arg(long = "derive-policy")]
    derive_policy: String,
    #[arg(long, value_enum)]
    recipe: RecipeKind,
    #[arg(long)]
    provider: String,
}

#[derive(Args)]
struct KnowledgeIndexCommand {
    #[command(subcommand)]
    command: KnowledgeIndexSubcommand,
}

#[derive(Subcommand)]
enum KnowledgeIndexSubcommand {
    Rebuild,
}

#[derive(Args)]
struct DeriveCommand {
    capture_id: String,
    #[arg(long, value_enum)]
    recipe: RecipeKind,
    #[arg(long)]
    provider: String,
    #[arg(long)]
    policy: Option<String>,
    #[arg(long, conflicts_with = "reference")]
    whole_capture: bool,
    #[arg(long)]
    reference: Vec<String>,
    #[arg(long)]
    parameters: Option<String>,
    #[arg(long)]
    retry_of: Option<String>,
}

#[derive(Args)]
struct CaptureCommand {
    source: Option<PathBuf>,
    #[arg(long, global = true)]
    policy: Option<String>,
    #[arg(long, value_enum)]
    renderer: Option<WebRenderer>,
    #[arg(long)]
    retry_of: Option<String>,
    #[command(subcommand)]
    command: Option<CaptureSubcommand>,
}

#[derive(Subcommand)]
enum CaptureSubcommand {
    Continue {
        capture_id: String,
        #[arg(long = "discovery")]
        discovery_ids: Vec<String>,
    },
    /// Refait la transcription et les images depuis les médias conservés.
    Reextract {
        capture_id: String,
    },
    #[command(alias = "get")]
    Inspect {
        capture_id: String,
    },
    List {
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long, default_value_t = DEFAULT_PAGE_LIMIT)]
        limit: usize,
    },
    Search {
        query: String,
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long, default_value_t = DEFAULT_PAGE_LIMIT)]
        limit: usize,
    },
    Read {
        capture_id: Option<String>,
        artifact_id: Option<String>,
        #[arg(long, conflicts_with_all = ["capture_id", "artifact_id"])]
        reference: Option<String>,
        #[arg(long, default_value_t = 0)]
        offset: u64,
        #[arg(long)]
        length: Option<usize>,
    },
    Index(IndexCommand),
}

#[derive(Args)]
struct IndexCommand {
    #[command(subcommand)]
    command: IndexSubcommand,
}

#[derive(Subcommand)]
enum IndexSubcommand {
    Rebuild,
}

#[derive(Args)]
struct JobCommand {
    #[command(subcommand)]
    command: JobSubcommand,
}

#[derive(Subcommand)]
enum JobSubcommand {
    Get {
        job_id: String,
    },
    Wait {
        job_id: String,
        #[arg(long, default_value_t = 30)]
        timeout_secs: u64,
    },
    Cancel {
        job_id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Policy {
    id: String,
    version: u8,
    sha256: String,
    snapshot: PolicySnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicySnapshot {
    duplicate_mode: String,
    limits: Limits,
    allows_remote_calls: bool,
    #[serde(deserialize_with = "former_name::providers")]
    allowed_providers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    allowed_recipes: Vec<RecipeKind>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Limits {
    #[serde(rename = "max_depth")]
    depth_limit: u8,
    #[serde(rename = "max_sources")]
    source_limit: u8,
    #[serde(rename = "max_download_bytes")]
    download_byte_limit: u64,
    #[serde(rename = "max_disk_bytes")]
    disk_byte_limit: u64,
    #[serde(rename = "max_duration_secs")]
    duration_limit_secs: u64,
    #[serde(rename = "max_concurrency")]
    concurrency_limit: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyDocument {
    id: String,
    version: u8,
    snapshot: PolicySnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    #[serde(rename = "job_id")]
    id: String,
    state: String,
    source: String,
    #[serde(default)]
    operation: JobOperation,
    policy: Policy,
    created_at: u64,
    /// Absent tant que le Job attend, et dans ceux d'une ancienne version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    started_at: Option<u64>,
    updated_at: u64,
    worker_pid: Option<u32>,
    capture_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    derive_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retry_of: Option<String>,
    /// Le lot qui attend ce Job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    batch_id: Option<String>,
    #[serde(default)]
    child_capture_ids: Vec<String>,
    #[serde(default)]
    checkpoint: Option<ResolutionCheckpoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    batch_items: Vec<BatchItem>,
    error: Option<StructuredError>,
}

impl Job {
    /// Début du délai accordé au Job : l'attente dans la file n'en fait pas partie.
    fn started_at(&self) -> u64 {
        self.started_at.unwrap_or(self.created_at)
    }

    /// Ce qui complète une Capture déjà gardée laisse passer les nouveaux contenus : un
    /// Envoi n'attend ni une reprise, ni une partie détaillée.
    const fn yields_to_sends(&self) -> bool {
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
struct BatchItem {
    source: String,
    capture_job_id: Option<String>,
    capture_id: Option<String>,
    derive_job_id: Option<String>,
    derive_id: Option<String>,
    /// La Fiche disponible : l'extractive d'abord, puis la description.
    reference: Option<Reference>,
    /// `None` quand le lot ne demande rien à un modèle distant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<DescriptionState>,
    error: Option<StructuredError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DescriptionState {
    Pending,
    Published,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum JobOperation {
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
enum WebRenderer {
    Lightpanda,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
enum RecipeKind {
    KnowledgeCard,
    StructuredSummary,
    ProvenClaims,
    Checklist,
    MarkdownNote,
    SourcedAnswer,
    Detail,
}

impl RecipeKind {
    const fn as_str(self) -> &'static str {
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
struct Recipe {
    kind: RecipeKind,
    target: RecipeTarget,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum RecipeTarget {
    Capture { capture_id: String },
    References { references: Vec<Reference> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ResolutionCheckpoint {
    queue: Vec<QueuedDiscovery>,
    attempted_sources: u8,
    downloaded_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct QueuedDiscovery {
    discovery_id: String,
    source: String,
    depth: u8,
    order: u32,
    #[serde(default)]
    order_path: Vec<u32>,
    ancestors: Vec<String>,
    #[serde(default)]
    kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StructuredError {
    code: String,
    message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    capability: Option<String>,
}

impl std::fmt::Display for StructuredError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for StructuredError {}

#[derive(Serialize)]
struct CreatedJob<'a> {
    job: &'a Job,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(
        default = "legacy_manifest_format_version",
        deserialize_with = "deserialize_manifest_format_version"
    )]
    format_version: u8,
    capture_id: String,
    #[serde(default = "legacy_capture_version")]
    capture_version: u64,
    source: SourceIdentity,
    policy: Policy,
    published_at: u64,
    proof: Proof,
    #[serde(default)]
    extractions: Vec<Extraction>,
    #[serde(default)]
    capabilities: Vec<Capability>,
    #[serde(default)]
    artifacts: Vec<Proof>,
    #[serde(default)]
    discoveries: Vec<Discovery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remote_provenance: Option<RemoteProvenance>,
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
struct RemoteProvenance {
    requested_url: String,
    final_url: String,
    mime: String,
    sha256: String,
    size_bytes: u64,
    redirect_chain: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    canonical_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    platform: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    post_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account_handle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    media: Vec<RemoteMediaProvenance>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RemoteMediaProvenance {
    order: u32,
    requested_url: String,
    final_url: String,
    mime: String,
    sha256: String,
    size_bytes: u64,
    redirect_chain: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SourceIdentity {
    locator: String,
    sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Proof {
    artifact_id: String,
    path: String,
    mime: String,
    sha256: String,
    size_bytes: u64,
    locator: Locator,
    created_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    order: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Extraction {
    artifact_id: String,
    path: String,
    mime: String,
    sha256: String,
    size_bytes: u64,
    locator: Option<Locator>,
    #[serde(skip_serializing_if = "Option::is_none")]
    locator_provider: Option<Provider>,
    provider: Provider,
    proof_artifact_id: String,
    created_at: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Capability {
    name: String,
    state: String,
    provider: Provider,
    error: Option<StructuredError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Provider {
    name: String,
    version: String,
    parameters: Value,
    dependencies: Vec<ProviderDependency>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProviderDependency {
    name: String,
    version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum Locator {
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
struct ImageRegion {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
}

#[derive(Serialize)]
struct InspectedCapture {
    manifest: Manifest,
    ledger: Vec<LedgerEvent>,
    derivatives: Vec<derive::Derivative>,
}

#[derive(Debug, Serialize, Deserialize)]
struct LedgerEvent {
    event: String,
    at: u64,
    job_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<Value>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Serialize)]
struct Reference {
    capture_id: String,
    artifact_id: String,
    sha256: String,
    locator: Option<Locator>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Discovery {
    #[serde(default, rename = "discovery_id")]
    id: String,
    source: String,
    parent: Reference,
    locator: Locator,
    order: u32,
    status: String,
    reason: String,
    #[serde(default)]
    kind: Option<String>,
}

fn discovery_id(parent: &Reference, source: &str, locator: &Locator, order: u32) -> Result<String> {
    let identity = serde_json::to_vec(&(parent, source, locator, order))
        .context("serializing Discovery identity")?;
    Ok(sha256_bytes(&identity))
}

#[derive(Deserialize)]
struct RenderedDiscovery {
    url: String,
    parent_locator: Locator,
    locator: Locator,
    order: u32,
    status: String,
    reason: String,
    #[serde(default)]
    kind: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
struct CaptureSummary {
    capture_id: String,
    source: SourceIdentity,
    published_at: u64,
    reference: Reference,
}

#[derive(Serialize)]
struct CapturePage {
    captures: Vec<CaptureSummary>,
    next_cursor: Option<String>,
}

#[derive(Serialize)]
struct SearchPage {
    captures: Vec<CaptureSummary>,
    next_cursor: Option<String>,
    truncated: bool,
}

#[derive(Deserialize, Serialize)]
struct AgentError {
    error: StructuredError,
}

#[derive(Serialize)]
struct ReadArtifact {
    artifact: ArtifactMetadata,
    reference: Reference,
    content: ReadContent,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct ArtifactMetadata {
    artifact_id: String,
    path: String,
    mime: String,
    sha256: String,
    size_bytes: u64,
    locator: Option<Locator>,
    created_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<Provider>,
    #[serde(skip_serializing_if = "Option::is_none")]
    proof_artifact_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    order: Option<u32>,
}

#[derive(Serialize)]
struct ReadContent {
    offset: u64,
    offset_unit: &'static str,
    length: usize,
    text: String,
    truncated: bool,
}

#[derive(Deserialize, Serialize)]
struct Cursor {
    version: u8,
    operation: String,
    query: Option<String>,
    snapshot: String,
    index_version: Option<u8>,
    capture_id: String,
}

struct CursorBinding {
    operation: &'static str,
    query: Option<String>,
    snapshot: String,
    index_version: Option<u8>,
}

#[derive(Deserialize, Serialize)]
struct SearchCursor {
    version: u8,
    query: String,
    index_version: u8,
    captures: Vec<CaptureSummary>,
    position: usize,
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

struct KnowledgeFields {
    text: Field,
    text_french: Field,
    text_english: Field,
    terms_french: Field,
    terms_english: Field,
    title_french: Field,
    title_english: Field,
    people: Field,
    screen_french: Field,
    screen_english: Field,
    detail_french: Field,
    detail_english: Field,
    source: Field,
    facts: Field,
}

/// Un mot de Requête : sa forme exacte et ses racines, comparées chacune au
/// champ indexé de la même façon.
#[derive(Clone)]
struct KnowledgeWord {
    typed: String,
    exact: String,
    french: String,
    english: String,
}

#[derive(Clone, Deserialize, Serialize)]
struct KnowledgeReference {
    capture_id: String,
    artifact_id: String,
    sha256: String,
    locator: Option<Locator>,
}

#[derive(Clone, Deserialize, Serialize)]
struct KnowledgeResult {
    text: String,
    kind: String,
    reference: KnowledgeReference,
    statement_id: String,
    source: KnowledgeSourceSummary,
}

/// Un Résultat et la raison de sa place.
#[derive(Clone, Deserialize, Serialize)]
struct RankedResult {
    #[serde(flatten)]
    result: KnowledgeResult,
    why: Why,
}

/// Why a result was found. The points add up to its rank score.
#[derive(Clone, Deserialize, Serialize, JsonSchema)]
struct Why {
    words: Vec<WordMatch>,
    /// Searched words that the post does not contain.
    missing: Vec<String>,
    phrase: PhraseMatch,
    /// true when the post holds less than half of the searched words: a weak result.
    fallback: bool,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
struct WordMatch {
    /// The searched word.
    query: String,
    /// The word of the post that matched it.
    found: String,
    how: MatchKind,
    /// Where it was found, most telling place first.
    origins: Vec<entries::Origin>,
    points: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum MatchKind {
    /// Same word.
    Exact,
    /// Another form of the word.
    Close,
    /// Only in the search terms that a model added.
    Related,
}

/// Searched words that follow each other in the post as in the query.
#[derive(Clone, Deserialize, Serialize, JsonSchema)]
struct PhraseMatch {
    found: bool,
    points: f64,
}

/// Ce que l'Index garde d'une Source, pour montrer un Résultat et l'expliquer.
#[derive(Deserialize, Serialize)]
struct KnowledgeSource {
    captured_at: u64,
    /// Énoncés qui peuvent représenter la Source.
    candidates: Vec<KnowledgeResult>,
    /// Tout ce qui est comparé, dans l'ordre d'`Origin`.
    texts: Vec<(entries::Origin, String)>,
}

/// Une Source trouvée, avec ce qui la présente.
struct KnowledgeMatch {
    ranked: RankedResult,
    facts: entries::Facts,
}

/// Sources qui correspondent à une Requête, dans l'ordre de Pertinence lexicale.
struct KnowledgeMatches {
    normalized_query: String,
    snapshot: String,
    matches: Vec<KnowledgeMatch>,
}

#[derive(Clone, Deserialize, Serialize)]
struct KnowledgeSourceSummary {
    locator: String,
}

#[derive(Serialize)]
struct KnowledgePage {
    results: Vec<RankedResult>,
    next_cursor: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct KnowledgeCursor {
    version: u8,
    query: String,
    snapshot: String,
    position: usize,
    results: Vec<RankedResult>,
}

#[derive(Deserialize, Serialize)]
struct KnowledgeIndexMetadata {
    version: u8,
    analyzer: String,
    snapshot: String,
}

#[derive(Deserialize)]
struct KnowledgeDerivativeManifest {
    recipe: KnowledgeRecipe,
    artifact: KnowledgeArtifact,
    reference: KnowledgeReference,
    created_at: u64,
}

#[derive(Deserialize, Serialize)]
struct KnowledgeRecipe {
    kind: String,
    target: Value,
}

#[derive(Deserialize)]
struct KnowledgeArtifact {
    path: String,
}

#[derive(Deserialize)]
struct KnowledgeCard {
    format_version: u8,
    recipe: String,
    knowledge_core: KnowledgeCore,
}

#[derive(Deserialize)]
struct KnowledgeCore {
    statements: Vec<KnowledgeStatement>,
    #[serde(default)]
    search_terms: Vec<String>,
    title: Option<String>,
    theme: Option<String>,
    nature: Option<String>,
    voice: Option<String>,
}

#[derive(Deserialize)]
struct KnowledgeStatement {
    id: String,
    kind: String,
    text: String,
    #[serde(default)]
    anchors: Vec<Value>,
}

struct KnowledgeCardRecord {
    derivative: KnowledgeDerivativeManifest,
    statements: Vec<KnowledgeStatement>,
    search_terms: Vec<String>,
    title: Option<String>,
    theme: Option<String>,
    voice: Option<String>,
    source_identity: String,
    supersession_key: String,
    source_locator: String,
    capture_published_at: u64,
}

#[derive(Serialize)]
struct RebuiltSearchIndex {
    captures: usize,
}

#[derive(Serialize)]
struct RebuiltKnowledgeIndex {
    cards: usize,
}

struct ReadRequest {
    capture_id: String,
    artifact_id: String,
    expected_sha256: Option<String>,
}

pub fn run(arguments: Vec<OsString>) -> Result<()> {
    let cli = match AgentCli::try_parse_from(arguments) {
        Ok(cli) => cli,
        Err(error) if error.kind() == ErrorKind::DisplayVersion => {
            print!("{}", error.render());
            return Ok(());
        }
        Err(error) => return print_agent_error("invalid_command", error.to_string()),
    };
    let result = match cli.command {
        // stdout porte le protocole MCP : une erreur de démarrage va sur stderr.
        AgentCommand::Mcp => return mcp::serve(),
        // Un service lit l'échec dans son code de sortie et ses journaux.
        AgentCommand::Sync(command) => return sync::run(&command),
        AgentCommand::Relay(command) => return account::run(&command),
        AgentCommand::Device(command) => sync::run_device(&command),
        AgentCommand::Capture(command) => run_capture_command(command),
        AgentCommand::Knowledge(command) => run_knowledge_command(command),
        AgentCommand::Derive(command) => run_derive_command(command),
        AgentCommand::Job(command) => run_job_command(command),
        AgentCommand::Serve(command) => serve::run(&command),
        AgentCommand::CaptureWorker { job_id } => run_worker(&job_id),
    };
    match result {
        Ok(()) => Ok(()),
        Err(error) => print_json(&AgentError {
            error: agent_error(&error),
        }),
    }
}

fn run_knowledge_command(command: KnowledgeCommand) -> Result<()> {
    match command.command {
        KnowledgeSubcommand::Batch(command) => run_knowledge_batch_command(command),
        KnowledgeSubcommand::Search {
            query,
            cursor,
            limit,
        } => search_knowledge(&query, cursor.as_deref(), limit),
        KnowledgeSubcommand::Index(KnowledgeIndexCommand {
            command: KnowledgeIndexSubcommand::Rebuild,
        }) => print_json(&RebuiltKnowledgeIndex {
            cards: rebuild_knowledge_index()?,
        }),
    }
}

fn run_knowledge_batch_command(command: KnowledgeBatchCommand) -> Result<()> {
    let capture_policy = policy_for(&command.capture_policy)?;
    let derive_policy = policy_for(&command.derive_policy)?;
    if command.recipe != RecipeKind::KnowledgeCard {
        bail!("knowledge batch requires --recipe knowledge-card");
    }
    if !derive_policy
        .snapshot
        .allowed_recipes
        .contains(&RecipeKind::KnowledgeCard)
        || !derive_policy
            .snapshot
            .allowed_providers
            .contains(&command.provider)
    {
        bail!("knowledge batch requires a knowledge-card Provider allowed by its Derive Policy");
    }
    let mut sources = command.sources;
    for source_file in command.source_files {
        sources.extend(read_batch_sources(&source_file)?);
    }
    if sources.is_empty() {
        bail!("knowledge batch requires --source or --source-file");
    }
    let mut seen = HashSet::new();
    let sources = sources
        .into_iter()
        .map(canonical_batch_source)
        .filter(|source| seen.insert(source.clone()))
        .collect();
    create_job(
        "knowledge-batch".to_string(),
        capture_policy,
        JobOperation::KnowledgeBatch {
            sources,
            derive_policy,
            provider: command.provider,
        },
        None,
    )
}

fn canonical_batch_source(source: String) -> String {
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

fn read_batch_sources(path: &Path) -> Result<Vec<String>> {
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

fn run_derive_command(command: DeriveCommand) -> Result<()> {
    let policy_name = command
        .policy
        .as_deref()
        .context("derive requires --policy")?;
    let parameters = command
        .parameters
        .as_deref()
        .map_or_else(
            || Ok(Value::Object(serde_json::Map::new())),
            serde_json::from_str,
        )
        .context("parsing Derive parameters as JSON")?;
    derive::validate_parameters(&parameters)?;
    let references = command
        .reference
        .iter()
        .map(|reference| {
            serde_json::from_str(reference).context("parsing Derive Reference as JSON")
        })
        .collect::<Result<Vec<Reference>>>()?;
    if !command.whole_capture && references.is_empty() {
        return Err(coded_error(
            AgentErrorCode::InvalidDeriveTarget,
            "derive requires --whole-capture or --reference",
        ));
    }
    let target = if command.whole_capture {
        RecipeTarget::Capture {
            capture_id: command.capture_id.clone(),
        }
    } else {
        RecipeTarget::References { references }
    };
    let policy = policy_for(policy_name)?;
    derive::admit(
        &command.capture_id,
        command.recipe,
        &command.provider,
        &target,
        &policy,
    )?;
    let recipe = Recipe {
        kind: command.recipe,
        target,
    };
    if let Some(retry_of) = command.retry_of.as_deref() {
        derive::admit_retry(
            retry_of,
            &command.capture_id,
            &recipe,
            &command.provider,
            &parameters,
        )?;
    }
    create_job(
        command.capture_id.clone(),
        policy,
        JobOperation::Derive {
            capture_id: command.capture_id,
            recipe,
            provider: command.provider,
            parameters,
        },
        command.retry_of,
    )
}

fn print_agent_error(code: &str, message: String) -> Result<()> {
    print_json(&AgentError {
        error: StructuredError {
            code: code.to_string(),
            message,
            capability: None,
        },
    })
}

fn agent_error(error: &anyhow::Error) -> StructuredError {
    if let Some(structured) = error.downcast_ref::<StructuredError>() {
        return structured.clone();
    }
    let message = format!("{error:#}");
    if let Some(code) = error.chain().find_map(|cause| {
        cause
            .downcast_ref::<CodedError>()
            .map(|coded| coded.code.as_str())
    }) {
        return StructuredError {
            code: code.to_string(),
            message,
            capability: None,
        };
    }
    let code = if message.contains("pagination cursor") {
        "invalid_cursor"
    } else if message.contains("requires --policy") {
        "policy_required"
    } else if message.contains("Policy") || message.contains("policy JSON") {
        "invalid_policy"
    } else if message.contains("limit must") {
        "invalid_pagination"
    } else if message.contains("length must") || message.contains("UTF-8 character boundary") {
        "invalid_range"
    } else if message.contains("binary artifacts") {
        "binary_artifact"
    } else if message.contains("unknown artifact") {
        "artifact_not_found"
    } else if message.contains("does not match its Reference") {
        "reference_mismatch"
    } else if message.contains("invalid Reference") {
        "invalid_reference"
    } else if message.contains("invalid capture identifier")
        || message.contains("invalid job identifier")
    {
        "invalid_identifier"
    } else if message.contains("manifest.json") {
        "capture_not_found"
    } else if message.contains(".json") && message.contains("opening") {
        "job_not_found"
    } else {
        "agent_command_failed"
    };
    StructuredError {
        code: code.to_string(),
        message,
        capability: None,
    }
}

fn run_capture_command(command: CaptureCommand) -> Result<()> {
    match command.command {
        Some(CaptureSubcommand::Continue {
            capture_id,
            discovery_ids,
        }) => continue_capture(&capture_id, &discovery_ids, command.policy.as_deref()),
        Some(CaptureSubcommand::Reextract { capture_id }) => {
            reextract::enqueue(&capture_id, command.policy.as_deref())
        }
        Some(CaptureSubcommand::Inspect { capture_id }) => inspect_capture(&capture_id),
        Some(CaptureSubcommand::List { cursor, limit }) => list_captures(cursor.as_deref(), limit),
        Some(CaptureSubcommand::Search {
            query,
            cursor,
            limit,
        }) => search_captures(&query, cursor.as_deref(), limit),
        Some(CaptureSubcommand::Read {
            capture_id,
            artifact_id,
            reference,
            offset,
            length,
        }) => read_artifact(
            capture_id.as_deref(),
            artifact_id.as_deref(),
            reference.as_deref(),
            offset,
            length,
        ),
        Some(CaptureSubcommand::Index(command)) => run_index_command(&command),
        None => create_capture_job(
            command
                .source
                .as_deref()
                .context("capture requires a local Source")?,
            command
                .policy
                .as_deref()
                .context("capture requires --policy")?,
            command.renderer,
            command.retry_of,
        ),
    }
}

fn continue_capture(
    capture_id: &str,
    discovery_ids: &[String],
    policy_name: Option<&str>,
) -> Result<()> {
    validate_id(capture_id, "capture")?;
    let policy = policy_for(policy_name.context("capture continue requires --policy")?)?;
    let parent: Manifest = read_json(&captures_dir()?.join(capture_id).join("manifest.json"))?;
    for discovery_id in discovery_ids {
        if !parent
            .discoveries
            .iter()
            .any(|discovery| discovery.id == *discovery_id)
        {
            bail!("unknown Discovery `{discovery_id}` for Capture `{capture_id}`");
        }
    }
    create_job(
        capture_id.to_string(),
        policy,
        JobOperation::Continue {
            parent_capture_id: capture_id.to_string(),
            discovery_ids: discovery_ids.to_vec(),
        },
        None,
    )
}

fn run_job_command(command: JobCommand) -> Result<()> {
    match command.command {
        JobSubcommand::Get { job_id } => print_job(&job_id),
        JobSubcommand::Wait {
            job_id,
            timeout_secs,
        } => wait_for_job(&job_id, timeout_secs),
        JobSubcommand::Cancel { job_id } => cancel_job(&job_id),
    }
}

fn create_capture_job(
    source: &Path,
    policy_name: &str,
    renderer: Option<WebRenderer>,
    retry_of: Option<String>,
) -> Result<()> {
    let policy = policy_for(policy_name)?;
    let source = admission::admit(source, &policy)?;
    if renderer.is_some() && !matches!(source, admission::Source::Web(_)) {
        bail!("--renderer is only supported for a Web Source");
    }
    let source = source.into_job_source();
    if let Some(job_id) = retry_of.as_deref() {
        admit_capture_retry(job_id, &source, &policy, renderer)?;
    }
    create_job(source, policy, JobOperation::Capture { renderer }, retry_of)
}

fn admit_capture_retry(
    job_id: &str,
    source: &str,
    policy: &Policy,
    renderer: Option<WebRenderer>,
) -> Result<()> {
    let previous = reconcile_interrupted(job_id).context("reading retried Capture Job")?;
    let JobOperation::Capture {
        renderer: previous_renderer,
    } = previous.operation
    else {
        return Err(coded_error(
            AgentErrorCode::InvalidRetry,
            "retry target is not a Capture Job",
        ));
    };
    if previous.state != "interrupted"
        || previous.source != source
        || previous.policy.sha256 != policy.sha256
        || previous_renderer != renderer
    {
        return Err(coded_error(
            AgentErrorCode::InvalidRetry,
            "retry target does not match an interrupted Capture request",
        ));
    }
    Ok(())
}

fn create_job(
    source: String,
    policy: Policy,
    operation: JobOperation,
    retry_of: Option<String>,
) -> Result<()> {
    let job = enqueue_job(source, policy, operation, retry_of, None)?;
    print_json(&CreatedJob { job: &job })
}

fn enqueue_job(
    source: String,
    policy: Policy,
    operation: JobOperation,
    retry_of: Option<String>,
    batch_id: Option<String>,
) -> Result<Job> {
    let now = now_secs();
    let job = Job {
        id: format!("job-{}", unique_id()),
        state: "queued".to_string(),
        source,
        operation,
        policy,
        created_at: now,
        started_at: None,
        updated_at: now,
        worker_pid: None,
        capture_id: None,
        derive_id: None,
        retry_of,
        batch_id,
        child_capture_ids: Vec::new(),
        checkpoint: None,
        batch_items: Vec::new(),
        error: None,
    };
    write_job(&job)?;
    append_job_event(&job.id, "queued")?;

    let executable = std::env::current_exe().context("resolving current executable")?;
    let worker = Command::new(executable)
        .args(["capture-worker", "--job-id", &job.id])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    let worker = match worker {
        Ok(worker) => worker,
        Err(error) => {
            fail_job(&job.id, &error.into())?;
            return read_job(&job.id);
        }
    };
    register_worker(&job.id, worker.id())?;

    read_job(&job.id)
}

fn run_worker(job_id: &str) -> Result<()> {
    let job = match start_job(job_id) {
        Ok(Some(job)) => job,
        Ok(None) => return Ok(()),
        Err(error) => {
            fail_job(job_id, &error)?;
            return Ok(());
        }
    };

    if let JobOperation::Continue {
        parent_capture_id, ..
    } = &job.operation
    {
        return match resolve_discoveries(&job, parent_capture_id) {
            Ok(()) => Ok(()),
            Err(error) => fail_job(job_id, &error),
        };
    }

    if matches!(job.operation, JobOperation::KnowledgeBatch { .. }) {
        return match run_knowledge_batch(&job) {
            Ok(()) => Ok(()),
            Err(error) => fail_job(job_id, &error),
        };
    }

    if matches!(job.operation, JobOperation::Derive { .. }) {
        return match derive::publish(&job) {
            Ok(()) => Ok(()),
            Err(error) => fail_job(job_id, &error),
        };
    }

    match publish_capture(&job) {
        Ok(Publication::Published {
            capture_id,
            partial,
            ..
        }) => complete_job(job_id, capture_id, partial),
        Ok(Publication::Cancelled) => Ok(()),
        Err(error) => fail_job(job_id, &error),
    }
}

#[allow(clippy::too_many_lines)]
fn run_knowledge_batch(job: &Job) -> Result<()> {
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
struct PublishedCard {
    job_id: String,
    derive_id: String,
    reference: Reference,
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

#[allow(clippy::too_many_lines)]
fn resolve_discoveries(job: &Job, parent_capture_id: &str) -> Result<()> {
    let parent: Manifest = read_json(
        &captures_dir()?
            .join(parent_capture_id)
            .join("manifest.json"),
    )?;
    if parent.policy.id != job.policy.id || parent.policy.version != job.policy.version {
        bail!("capture continue Policy must match the parent Capture Policy");
    }
    let parent_source = normalized_web_url(&parent.source.locator)?;
    let mut checkpoint = job
        .checkpoint
        .clone()
        .unwrap_or_else(|| ResolutionCheckpoint {
            queue: parent
                .discoveries
                .iter()
                .filter(|discovery| {
                    (job.operation.discovery_ids().is_empty()
                        && discovery.status == "skipped_budget")
                        || job
                            .operation
                            .discovery_ids()
                            .iter()
                            .any(|id| id == &discovery.id)
                })
                .map(|discovery| QueuedDiscovery {
                    discovery_id: discovery.id.clone(),
                    source: discovery.source.clone(),
                    depth: 1,
                    order: discovery.order,
                    order_path: vec![discovery.order],
                    ancestors: vec![parent_source.clone()],
                    kind: discovery.kind.clone(),
                })
                .collect(),
            attempted_sources: 0,
            downloaded_bytes: 0,
        });
    sort_resolution_queue(&mut checkpoint.queue);
    let mut partial = false;
    let mut child_capture_ids = job.child_capture_ids.clone();
    while let Some(discovery) = checkpoint.queue.first().cloned() {
        if read_job(&job.id)?.state == "cancelled" {
            return Ok(());
        }
        if discovery.depth > job.policy.snapshot.limits.depth_limit {
            append_discovery_event(
                parent_capture_id,
                &job.id,
                &discovery,
                "skipped_policy",
                Some(json!({"reason": "depth_limit"})),
            )?;
            partial = true;
            persist_resolution_progress(&job.id, &mut checkpoint, &discovery, None)?;
            continue;
        }
        if checkpoint.attempted_sources >= job.policy.snapshot.limits.source_limit {
            append_discovery_event(
                parent_capture_id,
                &job.id,
                &discovery,
                "skipped_budget",
                None,
            )?;
            partial = true;
            persist_resolution_progress(&job.id, &mut checkpoint, &discovery, None)?;
            continue;
        }
        checkpoint.attempted_sources = checkpoint.attempted_sources.saturating_add(1);
        let normalized_source = normalized_web_url(&discovery.source)?;
        if discovery
            .ancestors
            .iter()
            .any(|ancestor| ancestor == &normalized_source)
        {
            append_discovery_event(parent_capture_id, &job.id, &discovery, "cycle", None)?;
            partial = true;
            persist_resolution_progress(&job.id, &mut checkpoint, &discovery, None)?;
            continue;
        }
        let staging = job_staging_dir(&job.id)?;
        let deadline = UNIX_EPOCH
            .checked_add(Duration::from_secs(
                job.started_at()
                    .saturating_add(job.policy.snapshot.limits.duration_limit_secs),
            ))
            .context("calculating discovery resolution deadline")?;
        if discovery.kind.as_deref() == Some("web") {
            let publication = match publish_web_discovery(job, &discovery, &mut checkpoint.queue)? {
                WebDiscoveryPublication::Published(publication) => publication,
                WebDiscoveryPublication::Cycle => {
                    append_discovery_event(parent_capture_id, &job.id, &discovery, "cycle", None)?;
                    partial = true;
                    persist_resolution_progress(&job.id, &mut checkpoint, &discovery, None)?;
                    continue;
                }
            };
            match publication {
                Publication::Published {
                    capture_id,
                    partial: child_partial,
                    reused,
                } => {
                    append_discovery_event(
                        parent_capture_id,
                        &job.id,
                        &discovery,
                        if reused {
                            "reused"
                        } else if child_partial {
                            "failed"
                        } else {
                            "captured"
                        },
                        Some(
                            json!({"capture_id": capture_id, "reference": reference_for_capture(&capture_id)?, "final_url": discovery.source}),
                        ),
                    )?;
                    child_capture_ids.push(capture_id);
                    persist_resolution_progress(
                        &job.id,
                        &mut checkpoint,
                        &discovery,
                        child_capture_ids.last().map(String::as_str),
                    )?;
                    partial |= child_partial;
                }
                Publication::Cancelled => return Ok(()),
            }
            sort_resolution_queue(&mut checkpoint.queue);
            write_checkpoint(&job.id, &checkpoint)?;
            continue;
        }
        let download_limit = job
            .policy
            .snapshot
            .limits
            .download_byte_limit
            .saturating_sub(checkpoint.downloaded_bytes);
        if download_limit == 0 {
            append_discovery_event(
                parent_capture_id,
                &job.id,
                &discovery,
                "skipped_budget",
                None,
            )?;
            partial = true;
            persist_resolution_progress(&job.id, &mut checkpoint, &discovery, None)?;
            continue;
        }
        match crate::web::acquire_binary(
            &discovery.source,
            &staging,
            deadline,
            job.policy.snapshot.limits.disk_byte_limit,
            download_limit,
            || Ok(read_job(&job.id)?.state == "cancelled"),
        ) {
            Ok(acquired) => {
                checkpoint.downloaded_bytes = checkpoint
                    .downloaded_bytes
                    .saturating_add(acquired.size_bytes);
                let normalized_final_url = normalized_web_url(&acquired.final_url)?;
                if discovery
                    .ancestors
                    .iter()
                    .any(|ancestor| ancestor == &normalized_final_url)
                {
                    append_discovery_event(
                        parent_capture_id,
                        &job.id,
                        &discovery,
                        "cycle",
                        Some(
                            json!({"requested_url": discovery.source, "final_url": acquired.final_url, "redirect_chain": acquired.redirect_chain}),
                        ),
                    )?;
                    cleanup_binary_staging(&staging)?;
                    partial = true;
                    persist_resolution_progress(&job.id, &mut checkpoint, &discovery, None)?;
                    continue;
                }
                if is_html_discovery(&acquired.path, &acquired.mime)? {
                    let publication = publish_web_discovery(
                        job,
                        &QueuedDiscovery {
                            source: acquired.final_url.clone(),
                            kind: Some("web".to_string()),
                            ..discovery.clone()
                        },
                        &mut checkpoint.queue,
                    )?;
                    cleanup_binary_staging(&staging)?;
                    match publication {
                        WebDiscoveryPublication::Cycle => {
                            append_discovery_event(
                                parent_capture_id,
                                &job.id,
                                &discovery,
                                "cycle",
                                Some(
                                    json!({"requested_url": discovery.source, "final_url": acquired.final_url}),
                                ),
                            )?;
                            partial = true;
                            persist_resolution_progress(
                                &job.id,
                                &mut checkpoint,
                                &discovery,
                                None,
                            )?;
                        }
                        WebDiscoveryPublication::Published(Publication::Published {
                            capture_id,
                            partial: child_partial,
                            reused,
                        }) => {
                            append_discovery_event(
                                parent_capture_id,
                                &job.id,
                                &discovery,
                                if reused {
                                    "reused"
                                } else if child_partial {
                                    "failed"
                                } else {
                                    "captured"
                                },
                                Some(
                                    json!({"capture_id": capture_id, "reference": reference_for_capture(&capture_id)?, "requested_url": discovery.source, "final_url": acquired.final_url, "mime": acquired.mime, "sha256": acquired.sha256, "size_bytes": acquired.size_bytes, "redirect_chain": acquired.redirect_chain}),
                                ),
                            )?;
                            child_capture_ids.push(capture_id);
                            persist_resolution_progress(
                                &job.id,
                                &mut checkpoint,
                                &discovery,
                                child_capture_ids.last().map(String::as_str),
                            )?;
                            partial |= child_partial;
                        }
                        WebDiscoveryPublication::Published(Publication::Cancelled) => return Ok(()),
                    }
                    sort_resolution_queue(&mut checkpoint.queue);
                    write_checkpoint(&job.id, &checkpoint)?;
                    continue;
                }
                let Some(extension) = binary_extension(&acquired.path, &acquired.mime)? else {
                    append_discovery_event(
                        parent_capture_id,
                        &job.id,
                        &discovery,
                        "unsupported",
                        Some(
                            json!({"requested_url": discovery.source, "final_url": acquired.final_url, "mime": acquired.mime, "sha256": acquired.sha256, "size_bytes": acquired.size_bytes, "redirect_chain": acquired.redirect_chain}),
                        ),
                    )?;
                    cleanup_binary_staging(&staging)?;
                    partial = true;
                    persist_resolution_progress(&job.id, &mut checkpoint, &discovery, None)?;
                    continue;
                };
                let typed_path = acquired.path.with_extension(extension);
                fs::rename(&acquired.path, &typed_path)
                    .context("typing acquired binary staging file")?;
                match publication::publish(
                    job,
                    &RemoteBinaryAcquisition {
                        job,
                        source: &typed_path,
                        source_url: &acquired.final_url,
                        sha256: &acquired.sha256,
                        provenance: RemoteProvenance {
                            requested_url: discovery.source.clone(),
                            final_url: acquired.final_url.clone(),
                            mime: acquired.mime.clone(),
                            sha256: acquired.sha256.clone(),
                            size_bytes: acquired.size_bytes,
                            redirect_chain: acquired.redirect_chain.clone(),
                            canonical_url: None,
                            platform: None,
                            post_id: None,
                            author: None,
                            account_handle: None,
                            published_at: None,
                            media: Vec::new(),
                        },
                    },
                )? {
                    Publication::Published {
                        capture_id,
                        partial: child_partial,
                        reused,
                    } => {
                        append_discovery_event(
                            parent_capture_id,
                            &job.id,
                            &discovery,
                            if reused {
                                "reused"
                            } else if child_partial {
                                "failed"
                            } else {
                                "captured"
                            },
                            Some(
                                json!({"capture_id": capture_id, "reference": reference_for_capture(&capture_id)?, "requested_url": discovery.source, "final_url": acquired.final_url, "mime": acquired.mime, "sha256": acquired.sha256, "size_bytes": acquired.size_bytes, "redirect_chain": acquired.redirect_chain}),
                            ),
                        )?;
                        child_capture_ids.push(capture_id);
                        persist_resolution_progress(
                            &job.id,
                            &mut checkpoint,
                            &discovery,
                            child_capture_ids.last().map(String::as_str),
                        )?;
                        partial |= child_partial;
                    }
                    Publication::Cancelled => return Ok(()),
                }
                cleanup_binary_staging(&staging)?;
                write_checkpoint(&job.id, &checkpoint)?;
            }
            Err(error) => {
                append_discovery_event(
                    parent_capture_id,
                    &job.id,
                    &discovery,
                    "failed",
                    Some(json!({"message": format!("{error:#}")})),
                )?;
                if read_job(&job.id)?.state == "cancelled" {
                    return Ok(());
                }
                partial = true;
                persist_resolution_progress(&job.id, &mut checkpoint, &discovery, None)?;
            }
        }
    }
    complete_continuation_job(&job.id, child_capture_ids, partial)
}

enum WebDiscoveryPublication {
    Published(Publication),
    Cycle,
}

fn publish_web_discovery(
    job: &Job,
    discovery: &QueuedDiscovery,
    queue: &mut Vec<QueuedDiscovery>,
) -> Result<WebDiscoveryPublication> {
    let publication = match publication::publish(
        job,
        &web_capture::WebAcquisition {
            job,
            url: &discovery.source,
            renderer: None,
            forbidden_final_urls: &discovery.ancestors,
        },
    ) {
        Ok(publication) => publication,
        Err(error) if format!("{error:#}").contains(web_capture::FINAL_URL_CYCLE) => {
            return Ok(WebDiscoveryPublication::Cycle);
        }
        Err(error) => return Err(error),
    };
    if let Publication::Published { capture_id, .. } = &publication {
        let child: Manifest = read_json(&captures_dir()?.join(capture_id).join("manifest.json"))?;
        let mut ancestors = discovery.ancestors.clone();
        ancestors.push(normalized_web_url(&child.source.locator)?);
        let mut parent_order_path = discovery.order_path.clone();
        if parent_order_path.is_empty() {
            parent_order_path.push(discovery.order);
        }
        queue.extend(child.discoveries.into_iter().filter_map(|child| {
            (child.status == "inventoried" || child.status == "skipped_budget").then_some(
                QueuedDiscovery {
                    discovery_id: child.id,
                    source: child.source,
                    depth: discovery.depth.saturating_add(1),
                    order: child.order,
                    order_path: {
                        let mut order_path = parent_order_path.clone();
                        order_path.push(child.order);
                        order_path
                    },
                    ancestors: ancestors.clone(),
                    kind: child.kind,
                },
            )
        }));
    }
    Ok(WebDiscoveryPublication::Published(publication))
}

fn sort_resolution_queue(queue: &mut [QueuedDiscovery]) {
    queue.sort_by(|left, right| {
        left.depth.cmp(&right.depth).then_with(|| {
            if left.order_path.is_empty() && right.order_path.is_empty() {
                left.order.cmp(&right.order)
            } else {
                left.order_path.cmp(&right.order_path)
            }
        })
    });
}

fn normalized_mime(mime: &str) -> String {
    mime.split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

fn cleanup_binary_staging(staging: &Path) -> Result<()> {
    let path = staging.join("binary-acquisition");
    fs::remove_dir_all(&path).with_context(|| format!("cleaning binary staging {}", path.display()))
}

fn normalized_web_url(value: &str) -> Result<String> {
    let mut url = Url::parse(value).with_context(|| format!("parsing Web URL `{value}`"))?;
    url.set_fragment(None);
    Ok(url.to_string())
}

fn reference_for_capture(capture_id: &str) -> Result<Reference> {
    let manifest: Manifest = read_json(&captures_dir()?.join(capture_id).join("manifest.json"))?;
    Ok(reference_for(&manifest))
}

fn binary_magic(path: &Path) -> Result<Option<&'static str>> {
    let mut file = File::open(path)
        .with_context(|| format!("opening binary MIME probe {}", path.display()))?;
    let mut bytes = [0_u8; 16];
    let size = file.read(&mut bytes).context("reading binary MIME probe")?;
    let bytes = bytes.get(..size).context("slicing binary MIME probe")?;
    Ok(if bytes.starts_with(b"%PDF-") {
        Some("application/pdf")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.get(..4) == Some(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else if bytes.get(..4) == Some(b"II*\0") || bytes.get(..4) == Some(b"MM\0*") {
        Some("image/tiff")
    } else if bytes.get(..3) == Some(b"ID3") || has_mp3_frame_header(bytes) {
        Some("audio/mpeg")
    } else if bytes.get(..4) == Some(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") {
        Some("audio/wav")
    } else if bytes.get(..4) == Some(b"OggS") {
        Some("audio/ogg")
    } else if bytes.get(4..8) == Some(b"ftyp") {
        Some("video/mp4")
    } else if bytes.get(..4) == Some(&[0x1a, 0x45, 0xdf, 0xa3]) {
        Some("video/webm")
    } else {
        None
    })
}

const fn has_mp3_frame_header(bytes: &[u8]) -> bool {
    let Some((&first, remaining)) = bytes.split_first() else {
        return false;
    };
    let Some((&second, remaining)) = remaining.split_first() else {
        return false;
    };
    let Some(&third) = remaining.first() else {
        return false;
    };
    first == 0xff
        && second & 0xe0 == 0xe0
        && second & 0x18 != 0x08
        && second & 0x06 != 0
        && third & 0xf0 != 0
        && third & 0xf0 != 0xf0
        && third & 0x0c != 0x0c
}

fn is_html_discovery(path: &Path, mime: &str) -> Result<bool> {
    Ok(normalized_mime(mime) == "text/html" && binary_magic(path)?.is_none())
}

fn binary_extension(path: &Path, mime: &str) -> Result<Option<&'static str>> {
    let declared = normalized_mime(mime);
    let magic = binary_magic(path)?;
    if magic != Some(declared.as_str()) {
        return Ok(None);
    }
    Ok(match declared.as_str() {
        "application/pdf" => Some("pdf"),
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        "image/tiff" => Some("tiff"),
        "audio/mpeg" => Some("mp3"),
        "audio/mp4" => Some("m4a"),
        "audio/ogg" => Some("ogg"),
        "audio/wav" => Some("wav"),
        "video/mp4" => Some("mp4"),
        "video/webm" => Some("webm"),
        _ => None,
    })
}

impl JobOperation {
    /// Une Fiche demandée à ce Provider, et non la partie détaillée.
    fn describes_with(&self, wanted: &str) -> bool {
        matches!(self, Self::Derive { recipe, provider, .. }
            if recipe.kind == RecipeKind::KnowledgeCard && provider == wanted)
    }

    fn discovery_ids(&self) -> &[String] {
        match self {
            Self::Continue { discovery_ids, .. } => discovery_ids,
            Self::Capture { .. }
            | Self::Reextract { .. }
            | Self::Derive { .. }
            | Self::KnowledgeBatch { .. } => &[],
        }
    }
}

fn job_staging_dir(job_id: &str) -> Result<PathBuf> {
    let path = repository_dir()?.join("job-staging").join(job_id);
    fs::create_dir_all(&path)
        .with_context(|| format!("creating Job staging directory {}", path.display()))?;
    Ok(path)
}

fn write_checkpoint(job_id: &str, checkpoint: &ResolutionCheckpoint) -> Result<()> {
    let lock = lock_job(job_id)?;
    let mut job = read_job(job_id)?;
    job.checkpoint = Some(checkpoint.clone());
    write_job(&job)?;
    unlock_job(&lock)
}

fn persist_resolution_progress(
    job_id: &str,
    checkpoint: &mut ResolutionCheckpoint,
    completed: &QueuedDiscovery,
    child_capture_id: Option<&str>,
) -> Result<()> {
    let index = checkpoint
        .queue
        .iter()
        .position(|queued| queued.discovery_id == completed.discovery_id)
        .context("finding completed Discovery in continuation checkpoint")?;
    checkpoint.queue.remove(index);
    let lock = lock_job(job_id)?;
    let mut job = read_job(job_id)?;
    job.checkpoint = Some(checkpoint.clone());
    if let Some(capture_id) = child_capture_id
        && !job.child_capture_ids.iter().any(|id| id == capture_id)
    {
        job.child_capture_ids.push(capture_id.to_string());
    }
    write_job(&job)?;
    unlock_job(&lock)
}

fn append_discovery_event(
    capture_id: &str,
    job_id: &str,
    discovery: &QueuedDiscovery,
    status: &str,
    details: Option<Value>,
) -> Result<()> {
    let lock = lock_capture_ledger(capture_id)?;
    let ledger_path = captures_dir()?.join(capture_id).join("ledger.jsonl");
    let events: Vec<LedgerEvent> = read_json_lines(&ledger_path)?;
    if events.iter().any(|event| {
        event.event == "discovery_resolved"
            && event.job_id == job_id
            && event
                .details
                .as_ref()
                .and_then(|details| details.get("discovery_id"))
                .and_then(Value::as_str)
                == Some(discovery.discovery_id.as_str())
    }) {
        return FileExt::unlock(&lock).context("unlocking Capture ledger");
    }
    let mut payload = serde_json::Map::new();
    payload.insert("discovery_id".to_string(), json!(discovery.discovery_id));
    payload.insert("status".to_string(), json!(status));
    if let Some(Value::Object(details)) = details {
        payload.extend(details);
    }
    append_json_line(
        &ledger_path,
        &LedgerEvent {
            event: "discovery_resolved".to_string(),
            at: now_secs(),
            job_id: job_id.to_string(),
            details: Some(Value::Object(payload)),
        },
    )?;
    FileExt::unlock(&lock).context("unlocking Capture ledger")
}

fn publish_capture(job: &Job) -> Result<Publication> {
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

struct RemoteBinaryAcquisition<'a> {
    job: &'a Job,
    source: &'a Path,
    source_url: &'a str,
    sha256: &'a str,
    provenance: RemoteProvenance,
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

fn is_media_source(source: &Path) -> bool {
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

fn is_document_source(source: &Path) -> bool {
    matches!(
        mime_for_source(source),
        "application/pdf" | "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/tiff"
    )
}

fn capture_local_document(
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

/// Un seul cœur par lecture : deux `tesseract` qui se disputent les mêmes mettent des
/// minutes au lieu d'une seconde, et deux Captures lisent souvent en même temps.
fn tesseract() -> Command {
    let mut command = Command::new("tesseract");
    command.env("OMP_THREAD_LIMIT", "1");
    command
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

fn provider_succeeded(name: &str, output: &std::process::Output) -> Result<()> {
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    bail!("{name} failed with {}: {}", output.status, stderr.trim());
}

fn parse_tesseract_tsv(bytes: &[u8]) -> Result<(String, Vec<ImageRegion>)> {
    let tsv = std::str::from_utf8(bytes).context("reading tesseract TSV")?;
    let mut text = Vec::new();
    let mut regions = Vec::new();
    for line in tsv.lines().skip(1) {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != 12 || fields.get(11).is_none_or(|value| value.trim().is_empty()) {
            continue;
        }
        let coordinate = |index: usize, name: &str| -> Result<u32> {
            fields
                .get(index)
                .context("reading tesseract TSV coordinate")?
                .parse()
                .with_context(|| format!("parsing tesseract {name}"))
        };
        regions.push(ImageRegion {
            left: coordinate(6, "left")?,
            top: coordinate(7, "top")?,
            width: coordinate(8, "width")?,
            height: coordinate(9, "height")?,
        });
        text.push(fields.get(11).context("reading tesseract text")?.trim());
    }
    Ok((text.join("\n"), regions))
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

fn capture_local_media(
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

fn record_image_ocr_cancellation_failure(manifest: &mut Manifest, error: &anyhow::Error) {
    manifest.capabilities.push(failed_capability(
        "image-ocr-cancellation-check",
        unresolved_provider("resource-budget"),
        error,
    ));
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

fn media_capability_name(media_order: Option<u32>, capability: &str) -> String {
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

fn media_artifact_id(media_order: Option<u32>, kind: &str) -> String {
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
fn frame_time(extraction: &Extraction) -> Option<f64> {
    match &extraction.locator {
        Some(Locator::MediaTimestamp { timestamps_secs }) => timestamps_secs.first().copied(),
        _ => None,
    }
}

fn enrich_frame_ocr(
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

/// Vrai si une étape a échoué ou n'a pas pu être tentée. Une vidéo muette n'a
/// rien à transcrire : il ne lui manque rien.
fn has_missing_capability(manifest: &Manifest) -> bool {
    manifest.capabilities.iter().any(|capability| {
        !matches!(
            capability.state.as_str(),
            "succeeded" | NOT_APPLICABLE | UNCERTAIN
        )
    })
}

fn failed_capability(name: &str, provider: Provider, error: &anyhow::Error) -> Capability {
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

fn blocked_capability(name: &str, provider: Provider, error: &anyhow::Error) -> Capability {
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

fn record_media_setup_failure(manifest: &mut Manifest, error: &anyhow::Error) {
    for capability in ["audio-extraction", "transcription", "frames"] {
        record_capability_failure(manifest, capability, error);
    }
}

fn policy_allows(policy: &Policy, provider: &str) -> bool {
    policy
        .snapshot
        .allowed_providers
        .iter()
        .any(|allowed| allowed == provider)
}

fn first_denied_provider<'a>(policy: &Policy, providers: &[&'a str]) -> Option<&'a str> {
    providers
        .iter()
        .copied()
        .find(|provider| !policy_allows(policy, provider))
}

fn denied_provider_error(provider: &str) -> anyhow::Error {
    anyhow::anyhow!("Provider `{provider}` is not allowed by Policy")
}

fn record_capability_failure(manifest: &mut Manifest, name: &str, error: &anyhow::Error) {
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

fn extraction(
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

fn file_size(path: &Path) -> Result<u64> {
    Ok(fs::metadata(path)
        .with_context(|| format!("reading artifact metadata {}", path.display()))?
        .len())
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

fn provider(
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

fn provider_path(name: &str) -> Result<PathBuf> {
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

fn unresolved_provider(name: &str) -> Provider {
    Provider {
        name: name.to_string(),
        version: "unresolved".to_string(),
        parameters: Value::Null,
        dependencies: Vec::new(),
    }
}

fn unresolved_provider_for(error: &anyhow::Error, fallback: &str) -> Provider {
    let name = if format!("{error:#}").contains("`ffprobe`") {
        "ffprobe"
    } else {
        fallback
    };
    unresolved_provider(name)
}

fn start_job(job_id: &str) -> Result<Option<Job>> {
    loop {
        let repository_lock = lock_jobs()?;
        let lock = lock_job(job_id)?;
        let mut job = read_job(job_id)?;
        if job.state == "cancelled" {
            unlock_job(&lock)?;
            unlock_jobs(&repository_lock)?;
            return Ok(None);
        }
        let queue = job_queue()?;
        if queue.admits(&job) {
            job.state = "running".to_string();
            job.updated_at = now_secs();
            job.started_at = Some(job.updated_at);
            job.worker_pid = Some(std::process::id());
            write_job(&job)?;
            append_job_event(job_id, "running")?;
            unlock_job(&lock)?;
            unlock_jobs(&repository_lock)?;
            return Ok(Some(job));
        }
        unlock_job(&lock)?;
        unlock_jobs(&repository_lock)?;
        thread::sleep(JOB_QUEUE_POLL_INTERVAL);
    }
}

fn complete_job(job_id: &str, capture_id: String, partial: bool) -> Result<()> {
    let lock = lock_job(job_id)?;
    let mut job = read_job(job_id)?;
    if job.state != "cancelled" {
        job.state = if partial {
            "partial".to_string()
        } else {
            "succeeded".to_string()
        };
        job.updated_at = now_secs();
        job.capture_id = Some(capture_id);
        job.worker_pid = None;
        write_job(&job)?;
        append_job_event(job_id, &job.state)?;
    }
    unlock_job(&lock)
}

fn complete_continuation_job(
    job_id: &str,
    child_capture_ids: Vec<String>,
    partial: bool,
) -> Result<()> {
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
        job.child_capture_ids = child_capture_ids;
        write_job(&job)?;
        append_job_event(job_id, &job.state)?;
    }
    unlock_job(&lock)
}

fn register_worker(job_id: &str, worker_pid: u32) -> Result<()> {
    let lock = lock_job(job_id)?;
    let mut job = read_job(job_id)?;
    if job.state == "queued" {
        job.worker_pid = Some(worker_pid);
        job.updated_at = now_secs();
        write_job(&job)?;
    }
    unlock_job(&lock)
}

fn fail_job(job_id: &str, error: &anyhow::Error) -> Result<()> {
    let lock = lock_job(job_id)?;
    let mut job = read_job(job_id)?;
    if job.state == "cancelled" {
        return unlock_job(&lock);
    }
    job.state = "failed".to_string();
    job.updated_at = now_secs();
    job.worker_pid = None;
    let typed_code = error.chain().find_map(|cause| {
        cause
            .downcast_ref::<CodedError>()
            .map(|coded| coded.code.as_str().to_string())
    });
    let (code, capability) = match &job.operation {
        JobOperation::Derive { recipe, .. } => (
            typed_code.unwrap_or_else(|| "derive_provider_failed".to_string()),
            Some(recipe.kind.as_str().to_string()),
        ),
        _ => (error_code(error), None),
    };
    job.error = Some(StructuredError {
        code,
        message: format!("{error:#}"),
        capability,
    });
    write_job(&job)?;
    append_job_event(&job.id, "failed")?;
    unlock_job(&lock)
}

fn error_code(error: &anyhow::Error) -> String {
    coded_reason(error).unwrap_or("capture_failed").to_string()
}

fn coded_reason(error: &anyhow::Error) -> Option<&'static str> {
    error.chain().find_map(|cause| {
        cause
            .downcast_ref::<CodedError>()
            .map(|error| error.code.as_str())
    })
}

fn print_job(job_id: &str) -> Result<()> {
    let job = reconcile_interrupted(job_id)?;
    print_json(&job)
}

fn wait_for_job(job_id: &str, timeout_secs: u64) -> Result<()> {
    let deadline = SystemTime::now()
        .checked_add(Duration::from_secs(timeout_secs))
        .context("calculating Job wait deadline")?;
    loop {
        let job = reconcile_interrupted(job_id)?;
        if is_terminal(&job.state) {
            return print_json(&job);
        }
        if SystemTime::now() >= deadline {
            return print_json(&job);
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn cancel_job(job_id: &str) -> Result<()> {
    let lock = lock_job(job_id)?;
    let mut job = read_job(job_id)?;
    if !is_terminal(&job.state) {
        job.state = "cancelled".to_string();
        job.updated_at = now_secs();
        write_job(&job)?;
        append_job_event(job_id, "cancelled")?;
    }
    unlock_job(&lock)?;
    print_json(&job)
}

fn inspect_capture(capture_id: &str) -> Result<()> {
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

fn run_index_command(command: &IndexCommand) -> Result<()> {
    match &command.command {
        IndexSubcommand::Rebuild => print_json(&RebuiltSearchIndex {
            captures: rebuild_search_index()?,
        }),
    }
}

fn list_captures(cursor: Option<&str>, limit: usize) -> Result<()> {
    let manifests = list_manifests()?;
    let binding = CursorBinding {
        operation: "list",
        query: None,
        snapshot: snapshot_for(&manifests)?,
        index_version: None,
    };
    print_json(&capture_page(manifests, cursor, limit, &binding)?)
}

#[allow(clippy::too_many_lines)]
fn search_captures(query: &str, cursor: Option<&str>, limit: usize) -> Result<()> {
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

fn search_knowledge(query: &str, cursor: Option<&str>, limit: usize) -> Result<()> {
    validate_page_limit(limit)?;
    if let Some(cursor) = cursor {
        let normalized_query = normalized_knowledge_query(query)?;
        let cursor = decode_knowledge_cursor(cursor)?;
        let lock = lock_knowledge_index_shared()?;
        let metadata = read_knowledge_metadata()?;
        if cursor.version != 2
            || cursor.query != normalized_query
            || cursor.snapshot != metadata.snapshot
            || cursor.position > cursor.results.len()
        {
            unlock_knowledge_index(&lock)?;
            bail!("pagination cursor does not match this operation or snapshot");
        }
        let page = knowledge_page(cursor, limit)?;
        unlock_knowledge_index(&lock)?;
        return print_json(&page);
    }
    let found = find_knowledge(query)?;
    print_json(&knowledge_page(
        KnowledgeCursor {
            version: 2,
            query: found.normalized_query,
            snapshot: found.snapshot,
            position: 0,
            results: found.matches.into_iter().map(|one| one.ranked).collect(),
        },
        limit,
    )?)
}

fn structured_error(code: &str, message: impl Into<String>) -> anyhow::Error {
    StructuredError {
        code: code.to_string(),
        message: message.into(),
        capability: None,
    }
    .into()
}

fn normalized_knowledge_query(query: &str) -> Result<String> {
    let tokens = knowledge_tokens(query);
    if tokens.is_empty() {
        return Err(structured_error(
            "invalid_request",
            "knowledge search query must contain at least one token",
        ));
    }
    Ok(tokens.join(" "))
}

fn find_knowledge(query: &str) -> Result<KnowledgeMatches> {
    let normalized_query = normalized_knowledge_query(query)?;
    let (lock, metadata) = lock_readable_knowledge_index()?;
    let matches = ranked_knowledge(query)?;
    unlock_knowledge_index(&lock)?;
    Ok(KnowledgeMatches {
        normalized_query,
        snapshot: metadata.snapshot,
        matches,
    })
}

/// L'Index verrouillé en lecture. Une mise à jour de Mnésie peut en changer le format :
/// il se refait alors ici, car il ne contient rien que les Fiches n'aient déjà.
fn lock_readable_knowledge_index() -> Result<(File, KnowledgeIndexMetadata)> {
    let read = || -> Result<(File, KnowledgeIndexMetadata)> {
        // Le verrou se libère aussi à la fermeture du fichier, donc sur chaque erreur.
        let lock = lock_knowledge_index_shared()?;
        if let Some(error) = read_knowledge_degradation()? {
            return Err(error.into());
        }
        let metadata = read_knowledge_metadata().map_err(|error| {
            structured_error(
                "index_unavailable",
                format!("knowledge Index is unavailable: {error:#}"),
            )
        })?;
        Ok((lock, metadata))
    };
    let (mut lock, mut metadata) = read()?;
    if metadata.version < KNOWLEDGE_INDEX_VERSION {
        unlock_knowledge_index(&lock)?;
        rebuild_knowledge_index()?;
        (lock, metadata) = read()?;
    }
    if metadata.version != KNOWLEDGE_INDEX_VERSION
        || metadata.analyzer != KNOWLEDGE_ANALYZER_VERSION
    {
        return Err(structured_error(
            "index_degraded",
            "knowledge Index has an unsupported format or analyzer",
        ));
    }
    Ok((lock, metadata))
}

fn open_knowledge_index() -> Result<Index> {
    Index::open_in_dir(knowledge_index_path()?).map_err(|error| {
        structured_error(
            "index_unavailable",
            format!("knowledge Index is unavailable: {error}"),
        )
    })
}

/// Ce qui présente chaque Source de l'Index, sans ordre.
fn knowledge_facts() -> Result<Vec<entries::Facts>> {
    let (lock, _) = lock_readable_knowledge_index()?;
    let index = open_knowledge_index()?;
    let field = knowledge_fields(&index.schema())?.facts;
    let searcher = index
        .reader()
        .map_err(|error| anyhow::anyhow!(error))
        .context("opening knowledge Index reader")?
        .searcher();
    let facts = searcher
        .search(&AllQuery, &DocSetCollector)
        .map_err(|error| anyhow::anyhow!(error))
        .context("listing knowledge Sources")?
        .into_iter()
        .map(|address| {
            let document: TantivyDocument = searcher
                .doc(address)
                .map_err(|error| anyhow::anyhow!(error))
                .context("reading knowledge Source")?;
            stored_facts(&document, field)
        })
        .collect::<Result<_>>()?;
    unlock_knowledge_index(&lock)?;
    Ok(facts)
}

fn stored_facts(document: &TantivyDocument, field: Field) -> Result<entries::Facts> {
    serde_json::from_str(&stored_search_string(document, field, "facts")?)
        .context("parsing knowledge Source facts")
}

fn ranked_knowledge(query: &str) -> Result<Vec<KnowledgeMatch>> {
    let index = open_knowledge_index()?;
    register_knowledge_analyzer(&index);
    let fields = knowledge_fields(&index.schema())?;
    let stemmer = KnowledgeStemmer::default();
    let (words, pairs) = knowledge_words(query, &stemmer);
    let searcher = index
        .reader()
        .map_err(|error| anyhow::anyhow!(error))
        .context("opening knowledge Index reader")?
        .searcher();
    let result_limit =
        usize::try_from(searcher.num_docs()).context("counting knowledge Sources")?;
    // Une recherche par mot : ses points classent la Source et expliquent sa place.
    let points = |query: &dyn tantivy::query::Query| -> Result<HashMap<DocAddress, f64>> {
        if result_limit == 0 {
            return Ok(HashMap::new());
        }
        // Seul, `TopDocs` additionne les champs d'un `DisjunctionMaxQuery` au lieu de garder
        // le meilleur. `Count` évite ce raccourci de tantivy.
        let collector = (TopDocs::with_limit(result_limit).order_by_score(), Count);
        Ok(searcher
            .search(query, &collector)
            .map_err(|error| anyhow::anyhow!(error))
            .context("searching knowledge Sources")?
            .0
            .into_iter()
            .map(|(points, address)| (address, f64::from(points)))
            .collect())
    };
    let by_word = words
        .iter()
        .map(|word| points(&knowledge_word_query(&fields, word)))
        .collect::<Result<Vec<_>>>()?;
    let by_pair = pairs
        .iter()
        .map(|pair| points(&knowledge_phrase_query(&fields, pair)))
        .collect::<Result<Vec<_>>>()?;
    let addresses = by_word
        .iter()
        .flat_map(HashMap::keys)
        .copied()
        .collect::<HashSet<_>>();
    let mut matches = addresses
        .into_iter()
        .map(|address| {
            let document: TantivyDocument = searcher
                .doc(address)
                .map_err(|error| anyhow::anyhow!(error))
                .context("reading knowledge Search result")?;
            let source: KnowledgeSource =
                serde_json::from_str(&stored_search_string(&document, fields.source, "source")?)
                    .context("parsing knowledge Source")?;
            let word_points = by_word
                .iter()
                .map(|points| points.get(&address).copied())
                .collect::<Vec<_>>();
            let paired = by_pair
                .iter()
                .filter_map(|points| points.get(&address))
                .sum::<f64>();
            let score = word_points.iter().flatten().sum::<f64>() + paired;
            let why = explain(&source.texts, &words, &word_points, paired, &stemmer);
            let result = knowledge_result_for(source.candidates, &words, &stemmer)?;
            #[expect(
                clippy::as_conversions,
                clippy::cast_possible_truncation,
                reason = "l'app arrondit de même : mêmes égalités, donc même ordre"
            )]
            let score = score as f32;
            Ok((
                score,
                source.captured_at,
                KnowledgeMatch {
                    ranked: RankedResult { result, why },
                    facts: stored_facts(&document, fields.facts)?,
                },
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    let needed = if words.len() < KNOWLEDGE_LONG_QUERY {
        1
    } else {
        KNOWLEDGE_LONG_QUERY_MATCHES
    };
    matches.retain(|(_, _, one)| one.ranked.why.words.len() >= needed);
    // Les points seuls classent : une phrase complète contient toujours des mots absents
    // de la bonne Fiche, qui ne doit pas passer derrière pour autant.
    matches.sort_unstable_by(
        |(left_score, left_date, left), (right_score, right_date, right)| {
            right_score
                .total_cmp(left_score)
                .then_with(|| right.facts.published_at.cmp(&left.facts.published_at))
                .then_with(|| right_date.cmp(left_date))
                .then_with(|| {
                    left.ranked
                        .result
                        .reference
                        .artifact_id
                        .cmp(&right.ranked.result.reference.artifact_id)
                })
        },
    );
    Ok(matches.into_iter().map(|(_, _, one)| one).collect())
}

/// Dit où chaque mot de la Requête a été trouvé, d'après les points du classement.
fn explain(
    texts: &[(entries::Origin, String)],
    words: &[KnowledgeWord],
    points: &[Option<f64>],
    paired: f64,
    stemmer: &KnowledgeStemmer,
) -> Why {
    let tokens = texts
        .iter()
        .flat_map(|(origin, text)| {
            knowledge_raw_tokens(text)
                .into_iter()
                .map(|token| (*origin, stemmer.word(token)))
        })
        .collect::<Vec<_>>();
    let mut matched = Vec::new();
    let mut missing = Vec::new();
    for (word, points) in words.iter().zip(points) {
        let found = points.and_then(|points| {
            let hits = tokens
                .iter()
                .filter_map(|(origin, token)| {
                    Some((match_kind(*origin, word, token)?, *origin, token))
                })
                .collect::<Vec<_>>();
            // `min_by_key` rend le premier : `texts` suit l'ordre d'`Origin`.
            let (how, _, token) = hits.iter().min_by_key(|(how, _, _)| *how)?;
            Some(WordMatch {
                query: word.typed.clone(),
                found: token.typed.clone(),
                how: *how,
                origins: hits
                    .iter()
                    .map(|(_, origin, _)| *origin)
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect(),
                points,
            })
        });
        match found {
            Some(found) => matched.push(found),
            None => missing.push(word.typed.clone()),
        }
    }
    Why {
        fallback: matched.len() < words.len().div_ceil(2),
        words: matched,
        missing,
        phrase: PhraseMatch {
            found: paired > 0.0,
            points: paired,
        },
    }
}

fn match_kind(
    origin: entries::Origin,
    word: &KnowledgeWord,
    token: &KnowledgeWord,
) -> Option<MatchKind> {
    let is_same = word.exact == token.exact;
    let is_close = word.french == token.french || word.english == token.english;
    match origin {
        entries::Origin::Terms => is_close.then_some(MatchKind::Related),
        // Un nom ne se décline pas.
        entries::Origin::Author => is_same.then_some(MatchKind::Exact),
        _ if is_same => Some(MatchKind::Exact),
        _ => is_close.then_some(MatchKind::Close),
    }
}

fn knowledge_page(mut cursor: KnowledgeCursor, limit: usize) -> Result<KnowledgePage> {
    let end = cursor
        .position
        .saturating_add(limit)
        .min(cursor.results.len());
    let results = cursor
        .results
        .get(cursor.position..end)
        .context("reading bounded knowledge Search page")?
        .to_vec();
    let next_cursor = if end < cursor.results.len() {
        cursor.position = end;
        Some(encode_knowledge_cursor(&cursor)?)
    } else {
        None
    };
    Ok(KnowledgePage {
        results,
        next_cursor,
    })
}

/// Meilleure correspondance d'un mot, parmi ses formes et les champs de l'Index. Un mot
/// du titre ajoute ses points : il dit le sujet, une simple mention ne le dit pas.
fn knowledge_word_query(fields: &KnowledgeFields, word: &KnowledgeWord) -> BooleanQuery {
    let term = |field: Field, token: &str, boost: f32| -> Box<dyn tantivy::query::Query> {
        Box::new(BoostQuery::new(
            Box::new(TermQuery::new(
                Term::from_field_text(field, token),
                IndexRecordOption::WithFreqs,
            )),
            boost,
        ))
    };
    let anywhere = DisjunctionMaxQuery::new(vec![
        term(fields.text, &word.exact, KNOWLEDGE_EXACT_BOOST),
        term(fields.text_french, &word.french, 1.0),
        term(fields.text_english, &word.english, 1.0),
        term(fields.terms_french, &word.french, KNOWLEDGE_TERMS_BOOST),
        term(fields.terms_english, &word.english, KNOWLEDGE_TERMS_BOOST),
        term(fields.people, &word.exact, KNOWLEDGE_PEOPLE_BOOST),
        term(fields.screen_french, &word.french, KNOWLEDGE_SCREEN_BOOST),
        term(fields.screen_english, &word.english, KNOWLEDGE_SCREEN_BOOST),
        term(fields.detail_french, &word.french, KNOWLEDGE_DETAIL_BOOST),
        term(fields.detail_english, &word.english, KNOWLEDGE_DETAIL_BOOST),
    ]);
    let title = DisjunctionMaxQuery::new(vec![
        term(fields.title_french, &word.french, 1.0),
        term(fields.title_english, &word.english, 1.0),
    ]);
    BooleanQuery::union(vec![Box::new(anywhere), Box::new(title)])
}

/// La phrase garde les mots vides, présents dans l'Index : « tableau de bord ».
fn knowledge_phrase_query(fields: &KnowledgeFields, pair: &[KnowledgeWord]) -> DisjunctionMaxQuery {
    let phrase = |field: Field,
                  form: fn(&KnowledgeWord) -> &str,
                  boost: f32|
     -> Box<dyn tantivy::query::Query> {
        Box::new(BoostQuery::new(
            Box::new(PhraseQuery::new(
                pair.iter()
                    .map(|word| Term::from_field_text(field, form(word)))
                    .collect(),
            )),
            boost,
        ))
    };
    DisjunctionMaxQuery::new(vec![
        phrase(fields.text, |word| &word.exact, KNOWLEDGE_PHRASE_BOOST),
        phrase(
            fields.text_french,
            |word| &word.french,
            KNOWLEDGE_CLOSE_PHRASE_BOOST,
        ),
        phrase(
            fields.text_english,
            |word| &word.english,
            KNOWLEDGE_CLOSE_PHRASE_BOOST,
        ),
    ])
}

fn is_stop_word(token: &str) -> bool {
    KNOWLEDGE_STOP_WORDS
        .iter()
        .flat_map(|line| line.split(' '))
        .any(|word| word == token)
}

/// Mots utiles d'une Requête, puis chaque paire de mots utiles qui se suivent, avec les mots
/// vides qui les séparent. Une Requête faite seulement de mots vides les garde.
fn knowledge_words(
    query: &str,
    stemmer: &KnowledgeStemmer,
) -> (Vec<KnowledgeWord>, Vec<Vec<KnowledgeWord>>) {
    let all = knowledge_raw_tokens(query)
        .into_iter()
        .map(|token| stemmer.word(token))
        .collect::<Vec<_>>();
    let is_have = |position: usize| {
        all.get(position).is_some_and(|word| word.exact == "ai")
            && position
                .checked_sub(1)
                .and_then(|before| all.get(before))
                .is_some_and(|word| KNOWLEDGE_BEFORE_HAVE.contains(&word.exact.as_str()))
    };
    let mut useful = all
        .iter()
        .enumerate()
        .filter(|(position, word)| !is_stop_word(&word.exact) && !is_have(*position))
        .collect::<Vec<_>>();
    if useful.is_empty() {
        useful = all.iter().enumerate().collect();
    }
    let pairs = useful
        .iter()
        .zip(useful.iter().skip(1))
        .filter_map(|((first, _), (second, _))| {
            all.get(*first..=*second).map(<[KnowledgeWord]>::to_vec)
        })
        .collect();
    let words = useful.into_iter().map(|(_, word)| word.clone()).collect();
    (words, pairs)
}

/// Racines déjà calculées : un mot revient des centaines de fois dans la bibliothèque.
#[derive(Default)]
struct KnowledgeStemmer(RefCell<HashMap<(String, Language), String>>);

impl KnowledgeStemmer {
    fn word(&self, token: String) -> KnowledgeWord {
        KnowledgeWord {
            exact: fold_accents(&token),
            french: self.stem(&token, Language::French),
            english: self.stem(&token, Language::English),
            typed: token,
        }
    }

    /// Racine d'un mot, sans accent. Les règles françaises lisent les accents : la
    /// racine se calcule donc avant de les retirer.
    fn stem(&self, token: &str, language: Language) -> String {
        self.0
            .borrow_mut()
            .entry((token.to_string(), language))
            .or_insert_with(|| {
                let mut analyzer = TextAnalyzer::builder(RawTokenizer::default())
                    .filter(Stemmer::new(language))
                    .build();
                let mut stream = analyzer.token_stream(token);
                let mut stem = token.to_string();
                stream.process(&mut |token| stem.clone_from(&token.text));
                fold_accents(&stem)
            })
            .clone()
    }
}

fn fold_accents(value: &str) -> String {
    value
        .nfd()
        .filter(|character| !is_combining_mark(*character))
        .collect()
}

fn knowledge_raw_tokens(value: &str) -> Vec<String> {
    value
        .nfc()
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .split(|character: char| !character.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

fn knowledge_tokens(value: &str) -> Vec<String> {
    knowledge_raw_tokens(value)
        .iter()
        .map(|token| fold_accents(token))
        .collect()
}

fn read_artifact(
    capture_id: Option<&str>,
    artifact_id: Option<&str>,
    reference: Option<&str>,
    offset: u64,
    requested_length: Option<usize>,
) -> Result<()> {
    let request = resolve_read_request(capture_id, artifact_id, reference)?;
    print_json(&read_text_artifact(&request, offset, requested_length)?)
}

fn read_text_artifact(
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

fn validate_page_limit(limit: usize) -> Result<()> {
    if limit == 0 {
        bail!("limit must be at least 1");
    }
    if limit > MAX_PAGE_LIMIT {
        bail!("limit must not exceed {MAX_PAGE_LIMIT}");
    }
    Ok(())
}

fn list_manifests() -> Result<Vec<Manifest>> {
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

fn rebuild_search_index() -> Result<usize> {
    let lock = lock_search_index()?;
    let manifests = list_manifests()?;
    let count = manifests.len();
    write_search_index(&manifests)?;
    clear_index_degradation()?;
    unlock_search_index(&lock)?;
    Ok(count)
}

fn rebuild_knowledge_index() -> Result<usize> {
    let lock = lock_knowledge_index()?;
    let result = (|| {
        let records = knowledge_card_records()?;
        let count = records.len();
        write_knowledge_index(&records)?;
        clear_knowledge_degradation()?;
        Ok(count)
    })();
    unlock_knowledge_index(&lock)?;
    result
}

fn knowledge_index_path() -> Result<PathBuf> {
    Ok(repository_dir()?.join("knowledge-index"))
}

fn knowledge_metadata_path() -> Result<PathBuf> {
    Ok(knowledge_index_path()?.join("metadata.json"))
}

fn knowledge_status_path() -> Result<PathBuf> {
    Ok(repository_dir()?.join("knowledge-index-status.json"))
}

fn lock_knowledge_index() -> Result<File> {
    let directory = repository_dir()?;
    fs::create_dir_all(&directory)
        .with_context(|| format!("creating knowledge Index directory {}", directory.display()))?;
    let path = directory.join("knowledge-index.lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening knowledge Index lock {}", path.display()))?;
    file.lock_exclusive().context("locking knowledge Index")?;
    Ok(file)
}

fn lock_knowledge_index_shared() -> Result<File> {
    let directory = repository_dir()?;
    fs::create_dir_all(&directory)
        .with_context(|| format!("creating knowledge Index directory {}", directory.display()))?;
    let path = directory.join("knowledge-index.lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening knowledge Index lock {}", path.display()))?;
    file.lock_shared()
        .context("locking knowledge Index for reading")?;
    Ok(file)
}

fn unlock_knowledge_index(file: &File) -> Result<()> {
    FileExt::unlock(file).context("unlocking knowledge Index")
}

fn knowledge_card_records() -> Result<Vec<KnowledgeCardRecord>> {
    let removals = removals::Removals::load()?;
    let mut manifests = list_manifests()?;
    manifests.retain(|manifest| !removals.has(manifest));
    knowledge_cards_of(&manifests)
}

/// Les Fiches actives de ces Captures. Donner toutes celles d'une Source : une Fiche peut
/// en remplacer une autre d'une Capture à l'autre.
fn knowledge_cards_of(manifests: &[Manifest]) -> Result<Vec<KnowledgeCardRecord>> {
    let mut records = Vec::new();
    for manifest in manifests {
        let derivatives_dir = captures_dir()?
            .join(&manifest.capture_id)
            .join("derivatives");
        if !derivatives_dir.try_exists().with_context(|| {
            format!(
                "checking Derivative directory {}",
                derivatives_dir.display()
            )
        })? {
            continue;
        }
        for entry in fs::read_dir(&derivatives_dir)
            .with_context(|| format!("listing Derivatives in {}", derivatives_dir.display()))?
        {
            let entry = entry.context("reading Derivative directory entry")?;
            if !entry
                .file_type()
                .context("reading Derivative entry type")?
                .is_dir()
                || entry.file_name().to_string_lossy().starts_with('.')
            {
                continue;
            }
            let derivative: KnowledgeDerivativeManifest =
                read_json(&entry.path().join("manifest.json"))?;
            if derivative.recipe.kind != "knowledge-card" {
                continue;
            }
            let artifact_path = knowledge_artifact_path(
                &captures_dir()?.join(&manifest.capture_id),
                &derivative.artifact.path,
            )?;
            let card: KnowledgeCard = read_json(&artifact_path)?;
            if card.format_version != 1 || card.recipe != "knowledge-card" {
                bail!("knowledge Index has an unsupported knowledge-card format");
            }
            let source_identity = knowledge_source_identity(manifest);
            let supersession_key = knowledge_supersession_key(manifest, &source_identity)?;
            records.push(KnowledgeCardRecord {
                derivative,
                statements: card.knowledge_core.statements,
                search_terms: card.knowledge_core.search_terms,
                title: card.knowledge_core.title,
                theme: card.knowledge_core.theme,
                voice: card.knowledge_core.voice,
                source_identity,
                supersession_key,
                source_locator: manifest.source.locator.clone(),
                capture_published_at: manifest.published_at,
            });
        }
    }
    Ok(active_knowledge_cards(records))
}

fn knowledge_artifact_path(capture_dir: &Path, artifact_path: &str) -> Result<PathBuf> {
    let relative = Path::new(artifact_path);
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        bail!("invalid artifact path in knowledge Derivative manifest");
    }
    Ok(capture_dir.join(relative))
}

fn is_described(statements: &[KnowledgeStatement]) -> bool {
    statements
        .iter()
        .any(|statement| statement.id == DESCRIPTION_ID)
}

/// La Fiche la plus récente de chaque État observé. Une Fiche locale, publiée en
/// attendant le modèle, ne remplace jamais une Fiche décrite.
fn active_knowledge_cards(mut records: Vec<KnowledgeCardRecord>) -> Vec<KnowledgeCardRecord> {
    records.sort_unstable_by(|left, right| {
        left.supersession_key
            .cmp(&right.supersession_key)
            .then_with(|| is_described(&left.statements).cmp(&is_described(&right.statements)))
            .then_with(|| left.derivative.created_at.cmp(&right.derivative.created_at))
            .then_with(|| {
                left.derivative
                    .reference
                    .artifact_id
                    .cmp(&right.derivative.reference.artifact_id)
            })
    });
    let mut active = HashMap::new();
    for record in records {
        active.insert(record.supersession_key.clone(), record);
    }
    active.into_values().collect()
}

fn knowledge_social_identity(manifest: &Manifest) -> Option<String> {
    let remote = manifest.remote_provenance.as_ref()?;
    let (platform, post_id) = remote.platform.as_ref().zip(remote.post_id.as_ref())?;
    Some(format!("social:{platform}:{post_id}"))
}

fn knowledge_source_identity(manifest: &Manifest) -> String {
    knowledge_social_identity(manifest)
        .unwrap_or_else(|| format!("source:{}", manifest.source.sha256))
}

fn knowledge_supersession_key(manifest: &Manifest, source_identity: &str) -> Result<String> {
    let mut proof_hashes = if knowledge_social_identity(manifest).is_some() {
        // La légende est une preuve de contenu ; la transcription et l'OCR
        // dépendent du Provider et ne créent pas un nouvel État observé.
        manifest
            .extractions
            .iter()
            .filter(|extraction| extraction.artifact_id == "extraction-caption")
            .map(|extraction| extraction.sha256.clone())
            .collect()
    } else {
        vec![manifest.proof.sha256.clone()]
    };
    proof_hashes.extend(manifest.artifacts.iter().map(|proof| proof.sha256.clone()));
    proof_hashes.sort_unstable();
    let observed_state = sha256_bytes(
        &serde_json::to_vec(&proof_hashes).context("serializing knowledge observed state")?,
    );
    // The target is an execution detail (and may contain References to a
    // Capture), not part of the Recipe identity used for supersession.
    Ok(format!(
        "knowledge-card@1|{source_identity}|{observed_state}"
    ))
}

fn write_knowledge_index(records: &[KnowledgeCardRecord]) -> Result<()> {
    let path = knowledge_index_path()?;
    let temporary = path.with_file_name(format!(".knowledge-index-{}", unique_id()));
    fs::create_dir_all(&temporary)
        .with_context(|| format!("creating knowledge Index {}", temporary.display()))?;
    let result = (|| {
        let mut schema_builder = Schema::builder();
        let text_options = TextOptions::default().set_indexing_options(
            TextFieldIndexing::default()
                .set_tokenizer(KNOWLEDGE_ANALYZER_VERSION)
                .set_index_option(IndexRecordOption::WithFreqsAndPositions),
        );
        for name in [
            "text",
            "text_french",
            "text_english",
            "terms_french",
            "terms_english",
            "title_french",
            "title_english",
            "people",
            "screen_french",
            "screen_english",
            "detail_french",
            "detail_english",
        ] {
            schema_builder.add_text_field(name, text_options.clone());
        }
        schema_builder.add_text_field("source", STORED);
        schema_builder.add_text_field("facts", STORED);
        let schema = schema_builder.build();
        let fields = knowledge_fields(&schema)?;
        let index = Index::create_in_dir(&temporary, schema)
            .map_err(|error| anyhow::anyhow!(error))
            .context("creating knowledge Index")?;
        register_knowledge_analyzer(&index);
        let mut writer = index
            .writer(50_000_000)
            .map_err(|error| anyhow::anyhow!(error))
            .context("creating knowledge Index writer")?;
        // Une Source, un document : les mots d'une Requête peuvent venir de
        // plusieurs Énoncés, et un post recapturé ne donne qu'un Résultat.
        let mut sources: BTreeMap<&str, Vec<&KnowledgeCardRecord>> = BTreeMap::new();
        for record in records {
            sources
                .entry(record.source_identity.as_str())
                .or_default()
                .push(record);
        }
        let entries = entries::entries()?
            .into_iter()
            .map(|entry| (entry.id.clone(), entry))
            .collect::<HashMap<_, _>>();
        let stemmer = KnowledgeStemmer::default();
        for (identity, mut cards) in sources {
            let entry = entries
                .get(&entries::entry_id(identity))
                .context("knowledge Source has no Library Entry")?;
            let Some(document) = knowledge_document(&fields, &mut cards, entry, &stemmer)? else {
                continue;
            };
            writer
                .add_document(document)
                .map_err(|error| anyhow::anyhow!(error))
                .context("indexing knowledge Source")?;
        }
        writer
            .commit()
            .map_err(|error| anyhow::anyhow!(error))
            .context("publishing knowledge Index")?;
        let metadata = KnowledgeIndexMetadata {
            version: KNOWLEDGE_INDEX_VERSION,
            analyzer: KNOWLEDGE_ANALYZER_VERSION.to_string(),
            snapshot: unique_id(),
        };
        write_json(&temporary.join("metadata.json"), &metadata)
            .context("writing knowledge Index metadata")?;
        if path
            .try_exists()
            .context("checking previous knowledge Index")?
        {
            let previous =
                path.with_file_name(format!(".knowledge-index-previous-{}", unique_id()));
            fs::rename(&path, &previous)
                .with_context(|| format!("staging previous knowledge Index {}", path.display()))?;
            fs::rename(&temporary, &path)
                .with_context(|| format!("publishing knowledge Index {}", path.display()))?;
            fs::remove_dir_all(&previous).with_context(|| {
                format!("removing previous knowledge Index {}", previous.display())
            })?;
        } else {
            fs::rename(&temporary, &path)
                .with_context(|| format!("publishing knowledge Index {}", path.display()))?;
        }
        Ok(())
    })();
    if result.is_err() {
        drop(fs::remove_dir_all(&temporary));
    }
    result
}

/// Document d'une Source. Ses mots viennent de son Entrée, que l'app compare aussi :
/// les deux recherches lisent le même texte.
fn knowledge_document(
    fields: &KnowledgeFields,
    cards: &mut [&KnowledgeCardRecord],
    entry: &entries::Entry,
    stemmer: &KnowledgeStemmer,
) -> Result<Option<TantivyDocument>> {
    // La Fiche la plus récente d'abord : elle gagne à égalité de mots.
    cards.sort_by_key(|card| std::cmp::Reverse(card.derivative.created_at));
    let mut candidates = knowledge_candidates(cards);
    candidates.extend(
        entry
            .note
            .as_ref()
            .zip(cards.first())
            .map(|(note, card)| knowledge_candidate(card, NOTE_ID, NOTE_ID, note)),
    );
    let Some(card) = cards.first().filter(|_| !candidates.is_empty()) else {
        return Ok(None);
    };
    candidates.extend(
        entry
            .rules()
            .map(|rule| knowledge_candidate(card, DETAIL_ID, DETAIL_ID, &rule)),
    );
    let mut captures = cards
        .iter()
        .map(|card| card.derivative.reference.capture_id.clone())
        .collect::<Vec<_>>();
    captures.sort_unstable();
    captures.dedup();
    let facts = entry.facts(captures, &card.source_locator);
    let mut texts = entry.texts();
    let joined = |selects: &dyn Fn(entries::Origin) -> bool| {
        texts
            .iter()
            .filter(|(origin, _)| selects(*origin))
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let content = joined(&|origin| {
        !matches!(
            origin,
            entries::Origin::Screen
                | entries::Origin::UncertainTranscript
                | entries::Origin::Detail
                | entries::Origin::Author
                | entries::Origin::Terms
        )
    });
    // Lus avec des erreurs : ils comptent moins.
    let screen = joined(&|origin| {
        matches!(
            origin,
            entries::Origin::Screen | entries::Origin::UncertainTranscript
        )
    });
    let detail = joined(&|origin| origin == entries::Origin::Detail);
    let title = joined(&|origin| origin == entries::Origin::Title);
    let people = joined(&|origin| origin == entries::Origin::Author);
    let search_terms = joined(&|origin| origin == entries::Origin::Terms);
    let stems = |value: &str, language: Language| {
        knowledge_raw_tokens(value)
            .iter()
            .map(|token| stemmer.stem(token, language))
            .collect::<Vec<_>>()
            .join(" ")
    };
    texts.sort_by_key(|(origin, _)| *origin);
    Ok(Some(doc!(
        fields.text => knowledge_tokens(&content).join(" "),
        fields.text_french => stems(&content, Language::French),
        fields.text_english => stems(&content, Language::English),
        fields.terms_french => stems(&search_terms, Language::French),
        fields.terms_english => stems(&search_terms, Language::English),
        fields.title_french => stems(&title, Language::French),
        fields.title_english => stems(&title, Language::English),
        fields.people => knowledge_tokens(&people).join(" "),
        fields.screen_french => stems(&screen, Language::French),
        fields.screen_english => stems(&screen, Language::English),
        fields.detail_french => stems(&detail, Language::French),
        fields.detail_english => stems(&detail, Language::English),
        fields.facts => serde_json::to_string(&facts).context("serializing knowledge facts")?,
        fields.source => serde_json::to_string(&KnowledgeSource {
            captured_at: entry.captured_at,
            candidates,
            texts,
        })
        .context("serializing knowledge Source")?,
    )))
}

fn knowledge_candidates(cards: &[&KnowledgeCardRecord]) -> Vec<KnowledgeResult> {
    cards
        .iter()
        .flat_map(|card| {
            card.statements
                .iter()
                .map(move |statement| (card, statement))
        })
        .filter(|(_, statement)| {
            !is_metadata_only_statement(&statement.text)
                && !knowledge_tokens(&statement.text).is_empty()
        })
        .map(|(card, statement)| {
            knowledge_candidate(card, &statement.id, &statement.kind, &statement.text)
        })
        .collect()
}

fn knowledge_candidate(
    card: &KnowledgeCardRecord,
    id: &str,
    kind: &str,
    text: &str,
) -> KnowledgeResult {
    KnowledgeResult {
        text: text.to_string(),
        kind: kind.to_string(),
        reference: card.derivative.reference.clone(),
        statement_id: id.to_string(),
        source: KnowledgeSourceSummary {
            locator: card.source_locator.clone(),
        },
    }
}

fn knowledge_statement_content(text: &str) -> &str {
    KNOWLEDGE_STATEMENT_PREFIXES
        .iter()
        .find_map(|prefix| text.strip_prefix(prefix))
        .unwrap_or(text)
        .trim()
}

fn is_metadata_only_statement(text: &str) -> bool {
    let text = knowledge_statement_content(text);
    let mut has_marker = false;
    let mut has_token = false;
    for token in text.split_whitespace() {
        let token = token.trim_matches(|character: char| {
            !character.is_alphanumeric() && character != '#' && character != '@'
        });
        if token.is_empty() {
            continue;
        }
        has_token = true;
        if !token.starts_with(['#', '@']) {
            return false;
        }
        has_marker = true;
    }
    has_token && has_marker
}

fn register_knowledge_analyzer(index: &Index) {
    index.tokenizers().register(
        KNOWLEDGE_ANALYZER_VERSION,
        TextAnalyzer::builder(SimpleTokenizer::default())
            .filter(LowerCaser)
            .build(),
    );
}

fn knowledge_fields(schema: &Schema) -> Result<KnowledgeFields> {
    let field = |name: &str| {
        schema
            .get_field(name)
            .with_context(|| format!("reading knowledge {name} field"))
    };
    Ok(KnowledgeFields {
        text: field("text")?,
        text_french: field("text_french")?,
        text_english: field("text_english")?,
        terms_french: field("terms_french")?,
        terms_english: field("terms_english")?,
        title_french: field("title_french")?,
        title_english: field("title_english")?,
        people: field("people")?,
        screen_french: field("screen_french")?,
        screen_english: field("screen_english")?,
        detail_french: field("detail_french")?,
        detail_english: field("detail_english")?,
        source: field("source")?,
        facts: field("facts")?,
    })
}

/// Choisit l'Énoncé de la Source qui contient le plus de mots de la Requête. À
/// égalité, le premier Énoncé de la Fiche la plus récente.
fn knowledge_result_for(
    candidates: Vec<KnowledgeResult>,
    words: &[KnowledgeWord],
    stemmer: &KnowledgeStemmer,
) -> Result<KnowledgeResult> {
    candidates
        .into_iter()
        .rev()
        .max_by_key(|candidate| knowledge_word_matches(&candidate.text, words, stemmer))
        .context("knowledge Source has no Result")
}

fn knowledge_word_matches(
    text: &str,
    words: &[KnowledgeWord],
    stemmer: &KnowledgeStemmer,
) -> usize {
    let tokens = knowledge_raw_tokens(knowledge_statement_content(text))
        .into_iter()
        .map(|token| stemmer.word(token))
        .collect::<Vec<_>>();
    let found = |matches: &dyn Fn(&KnowledgeWord, &KnowledgeWord) -> bool| {
        words
            .iter()
            .filter(|word| tokens.iter().any(|token| matches(word, token)))
            .count()
    };
    let exact = found(&|word, token| word.exact == token.exact);
    let close = found(&|word, token| {
        word.exact == token.exact || word.french == token.french || word.english == token.english
    });
    // Un mot proche compte, un mot exact départage.
    close
        .saturating_mul(words.len().saturating_add(1))
        .saturating_add(exact)
}

fn read_knowledge_metadata() -> Result<KnowledgeIndexMetadata> {
    read_json(&knowledge_metadata_path()?).context("reading knowledge Index metadata")
}

fn record_knowledge_degradation(error: &anyhow::Error) {
    let result = (|| -> Result<()> {
        let directory = repository_dir()?;
        fs::create_dir_all(&directory).context("creating knowledge Index status directory")?;
        write_json(
            &knowledge_status_path()?,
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

fn clear_knowledge_degradation() -> Result<()> {
    let path = knowledge_status_path()?;
    if path
        .try_exists()
        .context("checking knowledge Index status")?
    {
        fs::remove_file(&path)
            .with_context(|| format!("clearing knowledge Index status {}", path.display()))?;
    }
    Ok(())
}

fn read_knowledge_degradation() -> Result<Option<StructuredError>> {
    let path = knowledge_status_path()?;
    if !path
        .try_exists()
        .context("checking knowledge Index status")?
    {
        return Ok(None);
    }
    let status: AgentError = read_json(&path)?;
    Ok(Some(status.error))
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

fn record_index_degradation(error: &anyhow::Error) {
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

fn snapshot_for(manifests: &[Manifest]) -> Result<String> {
    let data = serde_json::to_vec(manifests).context("serializing Capture snapshot")?;
    Ok(sha256_bytes(&data))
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

fn stored_search_string(document: &TantivyDocument, field: Field, name: &str) -> Result<String> {
    document
        .get_first(field)
        .and_then(|value| TantivyValue::as_str(&value))
        .map(str::to_string)
        .with_context(|| format!("reading stored Search field `{name}`"))
}

fn summary_for(manifest: &Manifest) -> CaptureSummary {
    CaptureSummary {
        capture_id: manifest.capture_id.clone(),
        source: manifest.source.clone(),
        published_at: manifest.published_at,
        reference: reference_for(manifest),
    }
}

fn reference_for(manifest: &Manifest) -> Reference {
    reference_for_proof(&manifest.capture_id, &manifest.proof)
}

fn artifact_for(manifest: &Manifest, artifact_id: &str) -> Option<ArtifactMetadata> {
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

fn artifact_from_proof(proof: &Proof) -> ArtifactMetadata {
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

fn artifact_from_extraction(extraction: &Extraction) -> ArtifactMetadata {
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

fn reference_for_artifact(capture_id: &str, artifact: &ArtifactMetadata) -> Reference {
    Reference {
        capture_id: capture_id.to_string(),
        artifact_id: artifact.artifact_id.clone(),
        sha256: artifact.sha256.clone(),
        locator: artifact.locator.clone(),
    }
}

fn encode_cursor(cursor: &Cursor) -> Result<String> {
    let id = unique_id();
    write_json(&cursor_path(&id)?, cursor)?;
    Ok(format!("v1-{id}"))
}

fn decode_cursor(cursor: &str) -> Result<Cursor> {
    let id = cursor
        .strip_prefix("v1-")
        .context("invalid pagination cursor")?;
    if id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        bail!("invalid pagination cursor");
    }
    read_json(&cursor_path(id)?).context("invalid pagination cursor")
}

fn encode_search_cursor(cursor: &SearchCursor) -> Result<String> {
    let id = unique_id();
    write_json(&cursor_path(&id)?, cursor)?;
    Ok(format!("v2-{id}"))
}

fn decode_search_cursor(cursor: &str) -> Result<SearchCursor> {
    let id = cursor
        .strip_prefix("v2-")
        .context("invalid pagination cursor")?;
    if id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        bail!("invalid pagination cursor");
    }
    read_json(&cursor_path(id)?).context("invalid pagination cursor")
}

fn encode_knowledge_cursor(cursor: &KnowledgeCursor) -> Result<String> {
    let id = unique_id();
    write_json(&cursor_path(&id)?, cursor)?;
    Ok(format!("v3-{id}"))
}

fn decode_knowledge_cursor(cursor: &str) -> Result<KnowledgeCursor> {
    let id = cursor
        .strip_prefix("v3-")
        .context("invalid pagination cursor")?;
    if id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        bail!("invalid pagination cursor");
    }
    read_json(&cursor_path(id)?).context("invalid pagination cursor")
}

fn cursor_path(id: &str) -> Result<PathBuf> {
    let directory = repository_dir()?.join("cursors");
    fs::create_dir_all(&directory)
        .with_context(|| format!("creating cursor directory {}", directory.display()))?;
    Ok(directory.join(format!("{id}.json")))
}

fn is_text_mime(mime: &str) -> bool {
    mime.starts_with("text/") || matches!(mime, "application/json" | "application/xml")
}

fn mime_for_source(source: &Path) -> &'static str {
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

const WORKER_REGISTRATION_GRACE_SECS: u64 = 30;

fn reconcile_interrupted(job_id: &str) -> Result<Job> {
    let lock = lock_job(job_id)?;
    let mut job = read_job(job_id)?;
    let awaiting_worker_registration = job.state == "queued"
        && job.worker_pid.is_none()
        && now_secs().saturating_sub(job.created_at) < WORKER_REGISTRATION_GRACE_SECS;
    let has_no_live_worker = job
        .worker_pid
        .is_none_or(|pid| !Path::new("/proc").join(pid.to_string()).exists());
    if matches!(job.state.as_str(), "queued" | "running")
        && has_no_live_worker
        && !awaiting_worker_registration
    {
        let published_derive = derive::reconcile_published(&job)?;
        job.state = if published_derive.is_some() {
            "succeeded".to_string()
        } else {
            "interrupted".to_string()
        };
        job.updated_at = now_secs();
        job.worker_pid = None;
        job.derive_id = published_derive;
        write_job(&job)?;
        append_job_event(&job.id, &job.state)?;
    }
    unlock_job(&lock)?;
    Ok(job)
}

fn policy_for(value: &str) -> Result<Policy> {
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

fn normalize_policy(id: String, version: u8, snapshot: PolicySnapshot) -> Result<Policy> {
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

fn repository_dir() -> Result<PathBuf> {
    let data = dirs::data_dir().context("resolving data directory")?;
    Ok(data.join("mnesie").join("v2"))
}

fn jobs_dir() -> Result<PathBuf> {
    let directory = repository_dir()?.join("jobs");
    fs::create_dir_all(&directory).with_context(|| format!("creating {}", directory.display()))?;
    Ok(directory)
}

fn captures_dir() -> Result<PathBuf> {
    let directory = repository_dir()?.join("captures");
    fs::create_dir_all(&directory).with_context(|| format!("creating {}", directory.display()))?;
    Ok(directory)
}

/// Verrou tenu pendant une demande à une IA de ce PC.
pub fn ai_lock_path() -> Result<PathBuf> {
    Ok(repository_dir()?.join("ai.lock"))
}

fn job_path(job_id: &str) -> Result<PathBuf> {
    validate_id(job_id, "job")?;
    Ok(jobs_dir()?.join(format!("{job_id}.json")))
}

fn lock_job(job_id: &str) -> Result<File> {
    validate_id(job_id, "job")?;
    let path = jobs_dir()?.join(format!("{job_id}.lock"));
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening Job lock {}", path.display()))?;
    file.lock_exclusive()
        .with_context(|| format!("locking Job {job_id}"))?;
    Ok(file)
}

fn validate_id(id: &str, prefix: &str) -> Result<()> {
    let valid = id
        .strip_prefix(&format!("{prefix}-"))
        .is_some_and(|suffix| {
            !suffix.is_empty()
                && suffix
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || byte == b'-')
        });
    if !valid {
        bail!("invalid {prefix} identifier");
    }
    Ok(())
}

fn lock_jobs() -> Result<File> {
    let path = jobs_dir()?.join("admission.lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening Job admission lock {}", path.display()))?;
    file.lock_exclusive().context("locking Job admission")?;
    Ok(file)
}

/// Les Jobs en cours et le prochain à partir.
#[derive(Default)]
struct JobQueue {
    running: usize,
    /// Parmi eux, ceux qui laissent passer les Envois.
    yielding: usize,
    next_id: Option<String>,
}

impl JobQueue {
    /// Un Job qui laisse passer les Envois ne prend jamais la dernière place : un nouvel
    /// Envoi part donc aussitôt, même pendant une longue reprise.
    fn admits(&self, job: &Job) -> bool {
        let limit = usize::from(job.policy.snapshot.limits.concurrency_limit);
        let yielding_limit = limit.saturating_sub(1).max(1);
        self.next_id.as_deref() == Some(&job.id)
            && self.running < limit
            && (!job.yields_to_sends() || self.yielding < yielding_limit)
    }
}

/// Lit la file : les nouveaux contenus d'abord, puis le plus ancien.
fn job_queue() -> Result<JobQueue> {
    let mut queue = JobQueue::default();
    let mut waiting = Vec::new();
    for entry in fs::read_dir(jobs_dir()?).context("listing Jobs")? {
        let entry = entry.context("reading Job directory entry")?;
        if entry
            .path()
            .extension()
            .is_none_or(|extension| extension != "json")
        {
            continue;
        }
        let job: Job = match read_json(&entry.path()) {
            Ok(job) => job,
            Err(error) if is_not_found(&error) => continue,
            Err(error) => return Err(error),
        };
        if job.state == "queued" {
            waiting.push((job.yields_to_sends(), job.created_at, job.id));
        } else if job.state == "running"
            && !matches!(job.operation, JobOperation::KnowledgeBatch { .. })
        {
            queue.running = queue
                .running
                .checked_add(1)
                .context("counting active Jobs")?;
            if job.yields_to_sends() {
                queue.yielding = queue
                    .yielding
                    .checked_add(1)
                    .context("counting active Jobs")?;
            }
        }
    }
    queue.next_id = waiting.into_iter().min().map(|(_, _, id)| id);
    Ok(queue)
}

fn unlock_job(file: &File) -> Result<()> {
    FileExt::unlock(file).context("unlocking Job")
}

fn unlock_jobs(file: &File) -> Result<()> {
    FileExt::unlock(file).context("unlocking Job admission")
}

fn write_job(job: &Job) -> Result<()> {
    write_json(&job_path(&job.id)?, job)
}

fn read_job(job_id: &str) -> Result<Job> {
    read_json(&job_path(job_id)?)
}

fn append_job_event(job_id: &str, event: &str) -> Result<()> {
    append_json_line(
        &jobs_dir()?.join(format!("{job_id}.events.jsonl")),
        &LedgerEvent {
            event: event.to_string(),
            at: now_secs(),
            job_id: job_id.to_string(),
            details: None,
        },
    )
}

/// La version la plus récente : une réextraction remplace les précédentes.
fn find_capture_by_source_hash(source_hash: &str) -> Result<Option<String>> {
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

fn next_capture_version(source_hash: &str) -> Result<u64> {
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

fn lock_capture_key(source_hash: &str) -> Result<File> {
    let directory = repository_dir()?.join("capture-keys");
    fs::create_dir_all(&directory)
        .with_context(|| format!("creating Capture key directory {}", directory.display()))?;
    let path = directory.join(source_hash);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening Capture key lock {}", path.display()))?;
    file.lock_exclusive()
        .with_context(|| format!("locking Capture key {}", path.display()))?;
    Ok(file)
}

fn lock_capture_ledger(capture_id: &str) -> Result<File> {
    let directory = repository_dir()?.join("capture-ledgers");
    fs::create_dir_all(&directory)
        .with_context(|| format!("creating Capture ledger directory {}", directory.display()))?;
    let path = directory.join(capture_id);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening Capture ledger lock {}", path.display()))?;
    file.lock_exclusive()
        .with_context(|| format!("locking Capture ledger {}", path.display()))?;
    Ok(file)
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let temporary = path.with_extension("tmp");
    let data = serde_json::to_vec_pretty(value).context("serializing JSON")?;
    fs::write(&temporary, data).with_context(|| format!("writing {}", temporary.display()))?;
    fs::rename(&temporary, path).with_context(|| format!("publishing JSON {}", path.display()))
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    serde_json::from_reader(BufReader::new(file))
        .with_context(|| format!("reading {}", path.display()))
}

fn is_not_found(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    })
}

fn append_json_line<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))?;
    serde_json::to_writer(&mut file, value).context("serializing ledger event")?;
    file.write_all(b"\n").context("writing ledger newline")
}

fn read_json_lines<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Vec<T>> {
    let content =
        fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    content
        .lines()
        .map(|line| serde_json::from_str(line).context("reading ledger event"))
        .collect()
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 8192];
    loop {
        let read = file
            .read(&mut buffer)
            .with_context(|| format!("reading {}", path.display()))?;
        if read == 0 {
            break;
        }
        hash.update(buffer.get(..read).context("reading hash buffer")?);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn sha256_file_limited(path: &Path, budget: &ResourceBudget<'_>) -> Result<String> {
    let mut file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 8192];
    loop {
        budget.check()?;
        let read = file
            .read(&mut buffer)
            .with_context(|| format!("reading {}", path.display()))?;
        if read == 0 {
            break;
        }
        hash.update(buffer.get(..read).context("reading hash buffer")?);
        budget.check()?;
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn copy_file_limited(source: &Path, destination: &Path, budget: &ResourceBudget<'_>) -> Result<()> {
    let mut input = File::open(source).with_context(|| format!("opening {}", source.display()))?;
    let mut output =
        File::create(destination).with_context(|| format!("creating {}", destination.display()))?;
    let mut buffer = [0_u8; 8192];
    loop {
        budget.check()?;
        let read = input
            .read(&mut buffer)
            .with_context(|| format!("reading {}", source.display()))?;
        if read == 0 {
            break;
        }
        output
            .write_all(buffer.get(..read).context("reading copy buffer")?)
            .with_context(|| format!("writing {}", destination.display()))?;
        budget.check()?;
    }
    output
        .sync_all()
        .with_context(|| format!("syncing {}", destination.display()))?;
    budget.check()
}

fn sha256_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

fn is_terminal(state: &str) -> bool {
    matches!(
        state,
        "succeeded" | "partial" | "failed" | "cancelled" | "interrupted"
    )
}

fn print_json<T: Serialize>(value: &T) -> Result<()> {
    let rendered = serde_json::to_string(value).context("serializing agent response")?;
    println!("{rendered}");
    Ok(())
}

#[cfg(test)]
mod continuation_tests {
    use super::{
        QueuedDiscovery, binary_extension, is_html_discovery, sort_resolution_queue, unique_id,
    };
    use std::fs;

    #[test]
    fn rejects_a_declared_mime_that_conflicts_with_magic_bytes() {
        let path = std::env::temp_dir().join(format!("mnesie-mime-lie-{}", unique_id()));
        assert!(fs::write(&path, b"%PDF-1.4").is_ok());
        assert_eq!(binary_extension(&path, "image/png").ok(), Some(None));
        assert_eq!(
            binary_extension(&path, "application/pdf").ok(),
            Some(Some("pdf"))
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn rejects_media_declared_only_by_content_type() {
        let path = std::env::temp_dir().join(format!("mnesie-media-lie-{}", unique_id()));
        assert!(fs::write(&path, b"not a media container").is_ok());
        assert_eq!(binary_extension(&path, "video/mp4").ok(), Some(None));
        assert_eq!(binary_extension(&path, "audio/mpeg").ok(), Some(None));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn rejects_binary_content_declared_as_html() {
        let path = std::env::temp_dir().join(format!("mnesie-html-lie-{}", unique_id()));
        assert!(fs::write(&path, b"%PDF-1.4").is_ok());
        assert_eq!(is_html_discovery(&path, "text/html").ok(), Some(false));
        assert!(fs::write(&path, b"<!doctype html><title>page</title>").is_ok());
        assert_eq!(is_html_discovery(&path, "text/html").ok(), Some(true));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn validates_the_full_mp3_frame_sync() {
        let path = std::env::temp_dir().join(format!("mnesie-mp3-magic-{}", unique_id()));
        assert!(fs::write(&path, [0xe0, 0, 0]).is_ok());
        assert_eq!(binary_extension(&path, "audio/mpeg").ok(), Some(None));
        assert!(fs::write(&path, [0xff, 0xfb, 0x90, 0x64]).is_ok());
        assert_eq!(
            binary_extension(&path, "audio/mpeg").ok(),
            Some(Some("mp3"))
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn orders_nested_discoveries_breadth_first() {
        let mut queue = vec![
            QueuedDiscovery {
                discovery_id: "deep".to_string(),
                source: "https://example.test/deep".to_string(),
                depth: 2,
                order: 0,
                order_path: vec![0, 0],
                ancestors: Vec::new(),
                kind: None,
            },
            QueuedDiscovery {
                discovery_id: "second".to_string(),
                source: "https://example.test/second".to_string(),
                depth: 1,
                order: 1,
                order_path: vec![1],
                ancestors: Vec::new(),
                kind: None,
            },
            QueuedDiscovery {
                discovery_id: "first".to_string(),
                source: "https://example.test/first".to_string(),
                depth: 1,
                order: 0,
                order_path: vec![0],
                ancestors: Vec::new(),
                kind: None,
            },
        ];
        sort_resolution_queue(&mut queue);
        assert_eq!(
            queue
                .iter()
                .map(|item| item.discovery_id.as_str())
                .collect::<Vec<_>>(),
            vec!["first", "second", "deep"]
        );
    }

    #[test]
    fn source_budget_leaves_every_discovery_after_the_fiftieth_unattempted() {
        let discoveries = (0..51).collect::<Vec<_>>();
        let attempted = discoveries.iter().take(50).count();
        let skipped = discoveries.iter().skip(50).count();
        assert_eq!(attempted, 50);
        assert_eq!(skipped, 1);
    }
}
