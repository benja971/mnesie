//! Envois : les Sources confiées à `knowledge batch`, lues depuis ses Jobs.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::{Value, json};

use super::publication::REFRESH;
use super::{
    DescriptionState, Job, JobOperation, LOCAL_DERIVE_PROVIDER, POLICY_NAME, Policy,
    REMOTE_DERIVE_POLICY_NAME, REMOTE_DERIVE_PROVIDER, RecipeKind, StructuredError, additions,
    derive, entries, is_terminal, jobs_dir, now_secs, policy_for, read_json, reconcile_interrupted,
    repository_dir, validate_id,
};
use crate::config::Config;

const CAPTURE_POLICY: &str = "safe-web@1";
const FILE_CAPTURE_POLICY: &str = "safe-local@1";
/// Qui écrit la Fiche, et la Policy qui le permet.
const BY_AI: (&str, &str) = (REMOTE_DERIVE_PROVIDER, REMOTE_DERIVE_POLICY_NAME);
const HERE: (&str, &str) = (LOCAL_DERIVE_PROVIDER, POLICY_NAME);
const MAX_SENDS: usize = 100;

#[derive(Debug, Serialize)]
pub(super) struct Send {
    job_id: String,
    /// Rang de la Source dans son lot.
    position: usize,
    /// Source du lot : une adresse, ou le chemin d'un fichier partagé.
    #[serde(skip)]
    pub(super) source: String,
    /// `None` pour un fichier.
    url: Option<String>,
    /// Nom d'un fichier.
    title: Option<String>,
    pub(super) state: SendState,
    pub(super) entry_id: Option<String>,
    pub(super) capture_id: Option<String>,
    pub(super) error: Option<StructuredError>,
    pub(super) sent_at: u64,
    /// La personne a demandé de relire cette page, déjà gardée.
    is_reread: bool,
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

/// Les Envois à montrer dans l'app : tous, sauf les échecs oubliés.
pub(super) fn shown() -> Result<Vec<Send>> {
    let directory = forgotten_dir()?;
    let mut sends = list()?;
    sends.retain(|send| {
        send.state != SendState::Failed
            || !directory
                .join(forgotten_name(&send.job_id, send.position))
                .exists()
    });
    Ok(sends)
}

/// Ne montre plus un échec. Son Job reste, et un nouvel Envoi du même lien se voit de nouveau.
pub(super) fn forget(job_id: &str, position: usize) -> Result<()> {
    validate_id(job_id, "job")?;
    let directory = forgotten_dir()?;
    std::fs::create_dir_all(&directory)
        .with_context(|| format!("creating {}", directory.display()))?;
    let path = directory.join(forgotten_name(job_id, position));
    std::fs::write(&path, []).with_context(|| format!("writing {}", path.display()))
}

/// Un fichier vide par échec oublié : deux oublis en même temps ne se gênent pas.
fn forgotten_dir() -> Result<PathBuf> {
    Ok(repository_dir()?.join("forgotten-sends"))
}

fn forgotten_name(job_id: &str, position: usize) -> String {
    format!("{job_id}-{position}")
}

fn send(batch: &Job, position: usize, source: &str, jobs: &[Job]) -> Send {
    let item = batch.batch_items.get(position);
    // Un lot arrêté ne décrit plus rien : sa Fiche locale est là, et la description
    // sera reprise à part.
    let is_describing = !is_terminal(&batch.state)
        && batch
            .batch_items
            .last()
            .is_some_and(|item| item.description == Some(DescriptionState::Pending));
    let (state, capture_id, error) = match item {
        Some(item) if is_describing && item.description == Some(DescriptionState::Pending) => {
            (SendState::Describing, item.capture_id.clone(), None)
        }
        Some(item) if item.reference.is_some() => (SendState::Done, item.capture_id.clone(), None),
        Some(item) => (
            SendState::Failed,
            item.capture_id.clone(),
            item.error.clone(),
        ),
        None if is_terminal(&batch.state) => (SendState::Failed, None, batch.error.clone()),
        None if batch.state == "queued" || is_describing || position > batch.batch_items.len() => {
            (SendState::Queued, None, None)
        }
        None => running(batch, source, jobs),
    };
    let path = Path::new(source).is_absolute().then(|| Path::new(source));
    Send {
        job_id: batch.id.clone(),
        position,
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
        is_reread: batch.policy.snapshot.duplicate_mode == REFRESH,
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
pub(super) fn jobs() -> Result<Vec<Job>> {
    jobs_by(current_job)
}

/// Comme `jobs`, sans rien verrouiller ni corriger : un Worker qui tient le verrou de son
/// Job peut l'appeler.
pub(super) fn jobs_as_written() -> Result<Vec<Job>> {
    jobs_by(read_json)
}

fn jobs_by(read: fn(&Path) -> Result<Job>) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    for entry in std::fs::read_dir(jobs_dir()?).context("listing Jobs")? {
        let path = entry.context("reading Job entry")?.path();
        if path.extension().and_then(std::ffi::OsStr::to_str) != Some("json") {
            continue;
        }
        match read(&path) {
            Ok(job) => jobs.push(job),
            Err(error) => eprintln!("Job illisible ignoré, {} : {error:#}", path.display()),
        }
    }
    jobs.sort_unstable_by(|left, right| {
        right
            .created_at
            .cmp(&left.created_at)
            .then_with(|| launched(right).cmp(launched(left)))
    });
    Ok(jobs)
}

/// Fin de l'identifiant d'un Job : son instant exact. Le PID qui la précède ne suit pas
/// l'ordre des lancements.
fn launched(job: &Job) -> &str {
    job.id.rsplit('-').next().unwrap_or_default()
}

fn current_job(path: &Path) -> Result<Job> {
    let job: Job = read_json(path)?;
    if is_terminal(&job.state) {
        return Ok(job);
    }
    reconcile_interrupted(&job.id)
}

/// Ce que devient un lien que la personne enregistre.
pub(super) enum Started {
    /// Sa Fiche est déjà là : rien n'est relancé.
    Known(String),
    /// Son Envoi est en route, depuis cette date.
    InProgress(u64),
}

/// Confie un lien que la personne enregistre.
pub(super) fn start(url: &str) -> Result<Started> {
    let source = entries::shared_source(url)
        .map_err(anyhow::Error::msg)?
        .into_url();
    additions::claim_link(&source)?;
    if let Some(entry_id) = entries::finished(&source)? {
        return Ok(Started::Known(entry_id));
    }
    if let Some(sent_at) = active_since(&source)? {
        return Ok(Started::InProgress(sent_at));
    }
    let now = now_secs();
    start_unclaimed(&source)?;
    Ok(Started::InProgress(now))
}

/// Date de l'Envoi de ce lien qui n'est pas encore fini.
pub(super) fn active_since(source: &str) -> Result<Option<u64>> {
    Ok(list()?
        .iter()
        .find(|send| {
            send.source == source && !matches!(send.state, SendState::Done | SendState::Failed)
        })
        .map(|send| send.sent_at))
}

/// Confie un lien à `knowledge batch`, avec le modèle distant s'il est configuré, sans dire
/// que la personne l'a voulu.
pub(super) fn start_unclaimed(source: &str) -> Result<()> {
    start_with(source, CAPTURE_POLICY)
}

fn start_with(source: &str, capture_policy: &str) -> Result<()> {
    let (provider, policy) = if Config::load()?.remote_derive.is_some() {
        BY_AI
    } else {
        HERE
    };
    launch(&[source.to_string()], capture_policy, provider, policy)
}

/// Relit la page d'une Entrée, sauf si c'est déjà en route. Rend la date de l'Envoi.
pub(super) fn read_again(entry_id: &str) -> Result<u64> {
    let source = entries::page_source(entry_id)?;
    if let Some(sent_at) = active_since(&source)? {
        return Ok(sent_at);
    }
    let Policy {
        id,
        version,
        mut snapshot,
        ..
    } = policy_for(CAPTURE_POLICY)?;
    snapshot.duplicate_mode = REFRESH.to_string();
    let policy = json!({"id": id, "version": version, "snapshot": snapshot});
    let now = now_secs();
    start_with(&source, &policy.to_string())?;
    Ok(now)
}

/// Confie un fichier partagé.
pub(super) fn start_file(path: &str) -> Result<()> {
    additions::claim_file(path)?;
    start_files(&[path.to_string()])
}

/// Confie plusieurs fichiers en un lot, qui les prend un par un. Ils peuvent être personnels :
/// leur texte ne part vers l'IA que si la personne l'a permis.
pub(super) fn start_files(paths: &[String]) -> Result<()> {
    let leaves = Config::load()?
        .remote_derive
        .is_some_and(|ai| ai.sends_documents);
    let (provider, policy) = if leaves { BY_AI } else { HERE };
    launch(paths, FILE_CAPTURE_POLICY, provider, policy)
}

/// Confie la note d'un Agent, qui l'a déjà titrée et classée : elle reste sur ce PC.
pub(super) fn start_note(path: &str) -> Result<()> {
    let (provider, policy) = HERE;
    launch(&[path.to_string()], FILE_CAPTURE_POLICY, provider, policy)
}

fn launch(sources: &[String], capture_policy: &str, provider: &str, policy: &str) -> Result<()> {
    run_mnesie(
        Command::new(std::env::current_exe().context("resolving current executable")?)
            .args(["knowledge", "batch"])
            .args(sources.iter().flat_map(|source| ["--source", source]))
            .args(["--capture-policy", capture_policy])
            .args(["--derive-policy", policy])
            .args(["--recipe", "knowledge-card", "--provider", provider]),
    )
}

/// Demande une Fiche de plus à une Capture déjà publiée, sans la refaire.
pub(super) fn describe_again(
    capture_id: &str,
    provider: &str,
    retry_of: Option<&str>,
) -> Result<()> {
    let policy = if provider == REMOTE_DERIVE_PROVIDER {
        REMOTE_DERIVE_POLICY_NAME
    } else {
        POLICY_NAME
    };
    let mut command =
        Command::new(std::env::current_exe().context("resolving current executable")?);
    command
        .args(["derive", capture_id, "--whole-capture"])
        .args(["--policy", policy])
        .args(["--recipe", "knowledge-card"])
        .args(["--provider", provider]);
    if let Some(retry_of) = retry_of {
        command.args(["--retry-of", retry_of]);
    }
    run_mnesie(&mut command)
}

/// Ce que devient une partie détaillée demandée et pas encore là.
#[derive(Debug, Serialize)]
pub(super) struct PendingDetail {
    capture_id: String,
    /// `None` tant que le modèle l'écrit.
    error: Option<StructuredError>,
}

/// Les parties détaillées en cours ou manquées, d'après la dernière demande de chaque Capture.
pub(super) fn pending_details() -> Result<Vec<PendingDetail>> {
    let mut seen = HashSet::new();
    Ok(jobs()?
        .into_iter()
        .filter(|job| is_detail(job) && seen.insert(job.source.clone()))
        .filter(|job| !matches!(job.state.as_str(), "succeeded" | "cancelled"))
        .map(|job| PendingDetail {
            error: is_terminal(&job.state).then(|| {
                job.error.unwrap_or_else(|| StructuredError {
                    code: "interrupted".to_string(),
                    message: "Le PC s'est arrêté avant la fin.".to_string(),
                    capability: None,
                })
            }),
            capture_id: job.source,
        })
        .collect())
}

fn is_detail(job: &Job) -> bool {
    matches!(&job.operation, JobOperation::Derive { recipe, .. } if recipe.kind == RecipeKind::Detail)
}

/// Demande la partie détaillée d'une Capture, sauf si elle est déjà en route.
pub(super) fn detail(capture_id: &str) -> Result<()> {
    let Some(ai) = Config::load()?.remote_derive else {
        bail!("Aucune IA n'est branchée.");
    };
    let (_, manifest) = entries::capture(capture_id)?;
    if !derive::may_leave(&manifest, ai.sends_documents) {
        bail!("Tes documents restent sur ce PC. Leur envoi se règle dans Paramètres, IA.");
    }
    if jobs()?
        .iter()
        .any(|job| is_detail(job) && job.source == capture_id && !is_terminal(&job.state))
    {
        return Ok(());
    }
    run_mnesie(
        Command::new(std::env::current_exe().context("resolving current executable")?)
            .args(["derive", capture_id, "--whole-capture"])
            .args(["--policy", REMOTE_DERIVE_POLICY_NAME])
            .args(["--recipe", crate::detail_derive::RECIPE])
            .args(["--provider", REMOTE_DERIVE_PROVIDER]),
    )
}

/// Refait la transcription d'une publication, depuis ses médias conservés.
pub(super) fn transcribe_again(capture_id: &str) -> Result<()> {
    run_mnesie(
        Command::new(std::env::current_exe().context("resolving current executable")?)
            .args(["capture", "reextract", capture_id])
            .args(["--policy", POLICY_NAME]),
    )
}

/// Passe par la commande publique : le Worker n'est pas un enfant du serveur, qui
/// peut donc s'arrêter sans l'interrompre.
fn run_mnesie(command: &mut Command) -> Result<()> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .context("launching mnesie")?;
    let response: Value =
        serde_json::from_slice(&output.stdout).context("parsing mnesie response")?;
    if let Some(message) = response.pointer("/error/message").and_then(Value::as_str) {
        bail!("mnesie refused the request: {message}");
    }
    Ok(())
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "un test doit échouer bruyamment")]
mod tests {
    use serde_json::json;

    use super::{Job, SendState, send};

    #[test]
    fn a_local_card_is_not_the_end_of_a_send_while_the_model_works() {
        let sources = ["https://example.com/a", "https://example.com/b"];
        let states = |batch_state: &str, description: &str| {
            let policy = super::super::policy_for("remote-derive@1").unwrap();
            let batch: Job = serde_json::from_value(json!({
                "job_id": "job-1", "state": batch_state, "source": "knowledge-batch",
                "operation": {
                    "kind": "knowledge_batch", "sources": sources, "derive_policy": policy,
                    "provider": "mnesie-remote-derive",
                },
                "policy": policy, "created_at": 1, "updated_at": 1, "worker_pid": null,
                "capture_id": null, "error": null,
                "batch_items": [{
                    "source": sources[0], "capture_job_id": null, "capture_id": "capture-1",
                    "derive_job_id": null, "derive_id": null, "description": description,
                    "reference": {
                        "capture_id": "capture-1", "artifact_id": "a", "sha256": "0",
                        "locator": null,
                    },
                    "error": (description == "failed")
                        .then(|| json!({"code": "derive_provider_failed", "message": "panne"})),
                }],
            }))
            .unwrap();
            let sends = [(0, sources[0]), (1, sources[1])]
                .map(|(position, source)| send(&batch, position, source, &[]));
            // Une fiche est là : l'app n'a pas d'échec à montrer.
            assert!(sends[0].error.is_none());
            sends.map(|send| send.state)
        };
        assert_eq!(
            states("running", "pending"),
            [SendState::Describing, SendState::Queued]
        );
        for description in ["published", "failed"] {
            assert_eq!(
                states("running", description),
                [SendState::Done, SendState::Capturing]
            );
        }
        // Le PC s'est arrêté : la fiche locale suffit, la description suivra.
        assert_eq!(
            states("interrupted", "pending"),
            [SendState::Done, SendState::Failed]
        );
    }
}
