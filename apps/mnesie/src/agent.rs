use std::collections::HashSet;
use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};
use std::{fs, thread};

use anyhow::{Context, Result, bail};
use clap::error::ErrorKind;
use clap::{Args, Parser, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::unique_id::unique_id;

mod account;
mod additions;
mod admission;
mod assistants;
mod autostart;
mod background;
mod caller;
mod capabilities;
mod captures;
mod cursor;
mod derive;
mod descriptions;
mod devices;
mod dictations;
mod discoveries;
mod documents;
mod dropped_files;
mod entries;
mod error;
mod instagram_profile;
mod key_images;
mod knowledge_index;
mod knowledge_search;
mod library;
mod local_capture;
mod mcp;
mod media;
mod model;
mod ocr;
mod own_ai;
mod pairing;
mod policy;
mod publication;
mod reextract;
mod removals;
mod sends;
mod serve;
mod sessions;
mod shared_file;
mod social_capture;
mod storage;
mod sync;
mod text_search;
mod titles;
mod transcriptions;
mod web_capture;
mod words;
mod youtube_capture;
mod youtube_post;

use capabilities::{failed_capability, has_missing_capability, provider_path};
use captures::{
    ReadRequest, RenderedDiscovery, artifact_for, artifact_from_extraction, artifact_from_proof,
    find_capture_by_source_hash, inspect_capture, is_text_mime, list_captures, list_manifests,
    next_capture_version, read_artifact, read_text_artifact, reference_for_artifact,
};
use cursor::{DEFAULT_PAGE_LIMIT, validate_page_limit};
use discoveries::resolve_discoveries;
use documents::enrich_image_ocr;
pub use error::{AgentErrorCode, CodedError, coded_error};
use knowledge_index::{
    KnowledgeCard, KnowledgeCardRecord, KnowledgeStatement, RebuiltKnowledgeIndex, is_described,
    is_metadata_only_statement, knowledge_cards_of, knowledge_social_identity,
    knowledge_source_identity, knowledge_statement_content, rebuild_knowledge_index,
    record_knowledge_degradation,
};
use knowledge_search::{RankedResult, Why, find_knowledge, knowledge_facts, search_knowledge};
use local_capture::publish_capture;
use media::{capture_local_media, media_artifact_id, media_capability_name};
use model::{
    ArtifactMetadata, BatchItem, Capability, DescriptionState, Discovery, Extraction, Job,
    JobOperation, LOCAL_DERIVE_PROVIDER, LedgerEvent, Locator, MODEL_MISSING, Manifest, Proof,
    Provider, ProviderDependency, REMOTE_DERIVE_PROVIDER, Recipe, RecipeKind, RecipeTarget,
    Reference, RemoteMediaProvenance, RemoteProvenance, SourceIdentity, StructuredError,
    WebRenderer, discovery_id,
};
use policy::{
    POLICY_NAME, Policy, REMOTE_DERIVE_POLICY_NAME, normalize_policy, policy_allows, policy_for,
};
use publication::{Acquisition, AcquisitionResult, PreparedCapture, Publication};
pub use storage::ai_lock_path;
use storage::{
    append_json_line, captures_dir, file_size, is_not_found, job_path, jobs_dir, lock_capture_key,
    lock_capture_ledger, lock_job, lock_jobs, now_secs, read_json, read_json_lines, repository_dir,
    sha256_bytes, sha256_file, unlock_job, unlock_jobs, validate_id, write_json,
};
use text_search::{
    RebuiltSearchIndex, rebuild_search_index, record_index_degradation, search_captures,
};
use words::{fold_accents, knowledge_tokens};

const JOB_QUEUE_POLL_INTERVAL: Duration = Duration::from_millis(25);
const MAX_BATCH_SOURCE_FILE_BYTES: u64 = 1024 * 1024;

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

#[derive(Serialize)]
struct CreatedJob<'a> {
    job: &'a Job,
}

#[derive(Deserialize, Serialize)]
struct AgentError {
    error: StructuredError,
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

fn run_index_command(command: &IndexCommand) -> Result<()> {
    match &command.command {
        IndexSubcommand::Rebuild => print_json(&RebuiltSearchIndex {
            captures: rebuild_search_index()?,
        }),
    }
}

fn structured_error(code: &str, message: impl Into<String>) -> anyhow::Error {
    StructuredError {
        code: code.to_string(),
        message: message.into(),
        capability: None,
    }
    .into()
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
