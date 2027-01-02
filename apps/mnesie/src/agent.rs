use std::collections::HashSet;
use std::ffi::OsString;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::error::ErrorKind;
use clap::{Args, Parser, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::unique_id::unique_id;

mod account;
mod additions;
mod admission;
mod assistants;
mod autostart;
mod background;
mod batches;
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
mod jobs;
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

use batches::{PublishedCard, canonical_batch_source, read_batch_sources};
use capabilities::{failed_capability, has_missing_capability, provider_path};
use captures::{
    ReadRequest, RenderedDiscovery, artifact_for, artifact_from_extraction, artifact_from_proof,
    find_capture_by_source_hash, inspect_capture, is_text_mime, list_captures, list_manifests,
    next_capture_version, read_artifact, read_text_artifact, reference_for_artifact,
};
use cursor::{DEFAULT_PAGE_LIMIT, validate_page_limit};
use documents::enrich_image_ocr;
pub use error::{AgentErrorCode, CodedError, coded_error};
use jobs::{
    append_job_event, cancel_job, continue_capture, create_capture_job, create_job, enqueue_job,
    is_terminal, print_job, read_job, reconcile_interrupted, run_worker, wait_for_job, write_job,
};
use knowledge_index::{
    KnowledgeCard, KnowledgeCardRecord, KnowledgeStatement, RebuiltKnowledgeIndex, is_described,
    is_metadata_only_statement, knowledge_cards_of, knowledge_social_identity,
    knowledge_source_identity, knowledge_statement_content, rebuild_knowledge_index,
    record_knowledge_degradation,
};
use knowledge_search::{RankedResult, Why, find_knowledge, knowledge_facts, search_knowledge};
use media::{capture_local_media, media_artifact_id, media_capability_name};
use model::{
    ArtifactMetadata, Capability, DescriptionState, Discovery, Extraction, Job, JobOperation,
    LOCAL_DERIVE_PROVIDER, LedgerEvent, Locator, MODEL_MISSING, Manifest, Proof, Provider,
    ProviderDependency, REMOTE_DERIVE_PROVIDER, Recipe, RecipeKind, RecipeTarget, Reference,
    RemoteMediaProvenance, RemoteProvenance, SourceIdentity, StructuredError, WebRenderer,
    discovery_id,
};
use policy::{
    POLICY_NAME, Policy, REMOTE_DERIVE_POLICY_NAME, normalize_policy, policy_allows, policy_for,
};
use publication::{Acquisition, AcquisitionResult, PreparedCapture};
pub use storage::ai_lock_path;
use storage::{
    append_json_line, captures_dir, file_size, is_not_found, jobs_dir, lock_capture_key,
    lock_capture_ledger, lock_job, now_secs, read_json, read_json_lines, repository_dir,
    sha256_bytes, sha256_file, unlock_job, validate_id, write_json,
};
use text_search::{
    RebuiltSearchIndex, rebuild_search_index, record_index_degradation, search_captures,
};
use words::{fold_accents, knowledge_tokens};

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

fn print_json<T: Serialize>(value: &T) -> Result<()> {
    let rendered = serde_json::to_string(value).context("serializing agent response")?;
    println!("{rendered}");
    Ok(())
}
