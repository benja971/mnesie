//! Envois : les Sources confiées à `knowledge batch`, lues depuis ses Jobs.

use std::collections::HashSet;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::Value;

use super::{
    Job, JobOperation, LOCAL_DERIVE_PROVIDER, POLICY_NAME, REMOTE_DERIVE_POLICY_NAME,
    REMOTE_DERIVE_PROVIDER, StructuredError, entries, is_terminal, jobs_dir, read_json,
    reconcile_interrupted,
};
use crate::config::Config;

const CAPTURE_POLICY: &str = "safe-web@1";
const FILE_CAPTURE_POLICY: &str = "safe-local@1";
const MAX_SENDS: usize = 100;

#[derive(Debug, Serialize)]
pub(super) struct Send {
    job_id: String,
    /// Source du lot : une adresse, ou le chemin d'un fichier partagé.
    #[serde(skip)]
    pub(super) source: String,
    /// `None` pour un fichier.
    url: Option<String>,
    /// Nom d'un fichier.
    title: Option<String>,
    pub(super) state: SendState,
    pub(super) entry_id: Option<String>,
    capture_id: Option<String>,
    pub(super) error: Option<StructuredError>,
    pub(super) sent_at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SendState {
    Queued,
    Capturing,
    Describing,
    Done,
    Failed,
}

/// Le dernier Envoi de chaque lien, du plus récent au plus ancien.
pub(super) fn list() -> Result<Vec<Send>> {
    let jobs = jobs()?;
    let mut seen = HashSet::new();
    let mut sends = Vec::new();
    for batch in &jobs {
        let JobOperation::KnowledgeBatch { sources, .. } = &batch.operation else {
            continue;
        };
        for (position, source) in sources.iter().enumerate() {
            if sends.len() == MAX_SENDS {
                return Ok(sends);
            }
            if seen.insert(source.clone()) {
                sends.push(send(batch, position, source, &jobs));
            }
        }
    }
    Ok(sends)
}

fn send(batch: &Job, position: usize, source: &str, jobs: &[Job]) -> Send {
    let item = batch.batch_items.get(position);
    let (state, capture_id, error) = match item {
        Some(item) if item.reference.is_some() => (SendState::Done, item.capture_id.clone(), None),
        Some(item) => (
            SendState::Failed,
            item.capture_id.clone(),
            item.error.clone(),
        ),
        None if is_terminal(&batch.state) => (SendState::Failed, None, batch.error.clone()),
        None if batch.state == "queued" || position > batch.batch_items.len() => {
            (SendState::Queued, None, None)
        }
        None => running(batch, source, jobs),
    };
    let path = Path::new(source).is_absolute().then(|| Path::new(source));
    Send {
        job_id: batch.id.clone(),
        source: source.to_string(),
        url: path.is_none().then(|| source.to_string()),
        title: path
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned()),
        state,
        entry_id: entries::entry_id_for_send(source, capture_id.as_deref()),
        capture_id,
        error,
        sent_at: batch.created_at,
    }
}

/// Étape en cours : le lot n'enregistre une Source qu'une fois terminée, donc
/// l'étape se lit dans le Job de Capture qu'il a lancé.
fn running(
    batch: &Job,
    source: &str,
    jobs: &[Job],
) -> (SendState, Option<String>, Option<StructuredError>) {
    let capture = jobs.iter().find(|job| {
        matches!(job.operation, JobOperation::Capture { .. })
            && job.created_at >= batch.created_at
            && job.source == source
    });
    match capture {
        Some(job) if is_terminal(&job.state) => {
            (SendState::Describing, job.capture_id.clone(), None)
        }
        _ => (SendState::Capturing, None, None),
    }
}

/// Tous les Jobs, du plus récent au plus ancien. Un Job actif sans Worker vivant
/// est d'abord marqué interrompu.
fn jobs() -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    for entry in std::fs::read_dir(jobs_dir()?).context("listing Jobs")? {
        let path = entry.context("reading Job entry")?.path();
        if path.extension().and_then(std::ffi::OsStr::to_str) != Some("json") {
            continue;
        }
        match current_job(&path) {
            Ok(job) => jobs.push(job),
            Err(error) => eprintln!("Job illisible ignoré, {} : {error:#}", path.display()),
        }
    }
    jobs.sort_unstable_by(|left, right| {
        right
            .created_at
            .cmp(&left.created_at)
            .then_with(|| right.id.cmp(&left.id))
    });
    Ok(jobs)
}

fn current_job(path: &Path) -> Result<Job> {
    let job: Job = read_json(path)?;
    if is_terminal(&job.state) {
        return Ok(job);
    }
    reconcile_interrupted(&job.id)
}

/// Confie un lien à `knowledge batch`, avec le modèle distant s'il est configuré.
pub(super) fn start(url: &str) -> Result<()> {
    let source = entries::shared_source(url)
        .map_err(anyhow::Error::msg)?
        .into_url();
    let (provider, policy) = if Config::load()?.remote_derive.is_some() {
        (REMOTE_DERIVE_PROVIDER, REMOTE_DERIVE_POLICY_NAME)
    } else {
        (LOCAL_DERIVE_PROVIDER, POLICY_NAME)
    };
    launch(&source, CAPTURE_POLICY, provider, policy)
}

/// Confie un fichier partagé. Son texte reste sur ce PC : il n'est pas envoyé au
/// modèle distant, car il peut être personnel.
pub(super) fn start_file(path: &str) -> Result<()> {
    launch(
        path,
        FILE_CAPTURE_POLICY,
        LOCAL_DERIVE_PROVIDER,
        POLICY_NAME,
    )
}

/// Passe par la commande publique : le Worker n'est pas un enfant du serveur, qui
/// peut donc s'arrêter sans l'interrompre.
fn launch(source: &str, capture_policy: &str, provider: &str, policy: &str) -> Result<()> {
    let output = Command::new(std::env::current_exe().context("resolving current executable")?)
        .args(["knowledge", "batch", "--source", source])
        .args(["--capture-policy", capture_policy])
        .args(["--derive-policy", policy])
        .args(["--recipe", "knowledge-card", "--provider", provider])
        .stdin(Stdio::null())
        .output()
        .context("launching knowledge batch")?;
    let response: Value =
        serde_json::from_slice(&output.stdout).context("parsing knowledge batch response")?;
    if let Some(message) = response.pointer("/error/message").and_then(Value::as_str) {
        bail!("knowledge batch refused the Source: {message}");
    }
    Ok(())
}
