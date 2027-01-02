//! Reprise des descriptions : une Source dont le modèle distant n'a pas répondu garde
//! sa Fiche locale, et seule sa description est redemandée, sans nouvelle Capture.
//!
//! Tout se lit dans les Jobs : un arrêt du PC ne perd aucune reprise.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::time::SystemTime;

use anyhow::{Context, Result};
use fs2::FileExt;
use serde::Serialize;

use super::{
    AgentErrorCode, DescriptionState, Job, JobOperation, Manifest, REMOTE_DERIVE_PROVIDER,
    captures_dir, derive, is_not_found, is_terminal, jobs_dir, now_secs, read_json, repository_dir,
    sends, transcriptions,
};
use crate::config::Config;

/// Délai après chaque échec, compté depuis la demande de la personne. Ensuite, la
/// Fiche locale reste, et un nouveau partage relance la description.
const RETRY_DELAYS_SECS: [u64; 7] = [60, 600, 3_600, 21_600, 86_400, 86_400, 86_400];
/// Un Worker arrêté sans prévenir ne change pas le dossier des Jobs.
const RECHECK_SECS: u64 = 60;

/// Évite de relire tous les Jobs tant que rien n'a changé.
#[derive(Default)]
pub(super) struct Descriptions {
    /// Date du dossier des Jobs à la dernière lecture.
    seen: Option<SystemTime>,
    /// Prochaine lecture utile. `None` s'il n'y a rien à reprendre.
    next_at: Option<u64>,
    /// Captures refusées avant leur Job : les redemander échouerait à chaque passage.
    refused: HashSet<String>,
}

impl Descriptions {
    /// Relance au plus une description. Un échec attend le prochain passage : il ne
    /// doit arrêter ni les échanges ni l'app.
    pub(super) fn resume(&mut self) {
        if let Err(error) = self.try_resume() {
            eprintln!("reprise des descriptions : {error:#}");
            self.next_at = Some(now_secs().saturating_add(RECHECK_SECS));
        }
    }

    fn try_resume(&mut self) -> Result<()> {
        let now = now_secs();
        // Lu avant les Jobs : un changement pendant la lecture sera vu ensuite.
        let modified = fs::metadata(jobs_dir()?)
            .and_then(|metadata| metadata.modified())
            .context("reading the date of the Jobs directory")?;
        let is_due = self.next_at.is_some_and(|next_at| next_at <= now);
        if self.seen == Some(modified) && !is_due {
            return Ok(());
        }
        self.seen = Some(modified);
        self.next_at = None;
        let Some(ai) = Config::load()?.remote_derive else {
            return Ok(());
        };
        // `sync` et `serve` tournent souvent ensemble : un seul relance à la fois.
        let lock = File::create(repository_dir()?.join("descriptions.lock"))
            .context("opening the descriptions lock")?;
        if lock.try_lock_exclusive().is_err() {
            self.next_at = Some(now.saturating_add(RECHECK_SECS));
            return Ok(());
        }
        let jobs = sends::jobs()?;
        if jobs
            .iter()
            .any(|job| is_description(job) && !is_terminal(&job.state))
        {
            self.next_at = Some(now.saturating_add(RECHECK_SECS));
            return Ok(());
        }
        for attempt in attempts(&jobs) {
            if self.refused.contains(attempt.capture_id) {
                continue;
            }
            if attempt.due_at > now {
                self.next_at = Some(attempt.due_at);
                break;
            }
            match describe_again(&attempt, ai.sends_documents) {
                Ok(true) => {
                    self.next_at = Some(now.saturating_add(RECHECK_SECS));
                    break;
                }
                Ok(false) => {}
                Err(error) => {
                    eprintln!("description de {} refusée : {error:#}", attempt.capture_id);
                    self.refused.insert(attempt.capture_id.to_string());
                }
            }
        }
        Ok(())
    }
}

/// Pourquoi une Source n'a pas de description. Quand ses Captures diffèrent, la première
/// de ces raisons l'emporte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Undescribed {
    /// Aucun modèle distant n'est configuré.
    NoModel,
    /// Demandée, ou à redemander toute seule.
    Waiting,
    /// Le modèle a échoué, et plus rien ne la redemande.
    Failed,
    NotAsked,
}

/// Ce que les Jobs disent des descriptions, lu une fois pour toute la bibliothèque.
pub(super) struct Progress {
    has_model: bool,
    /// Où en est la description de chaque Capture à qui on l'a demandée.
    reasons: HashMap<String, Undescribed>,
}

impl Progress {
    pub(super) fn load() -> Result<Self> {
        // Une configuration illisible ne dit pas qu'il n'y a pas de modèle.
        let (has_model, sends_documents) = Config::load()
            .inspect_err(|error| eprintln!("modèle distant inconnu : {error:#}"))
            .map_or((true, true), |config| {
                let ai = config.remote_derive;
                (ai.is_some(), ai.is_some_and(|ai| ai.sends_documents))
            });
        let jobs = if has_model {
            sends::jobs_as_written()?
        } else {
            Vec::new()
        };
        // Dans le doute, la reprise est encore prévue.
        let may_leave = |capture_id: &str| {
            may_leave(capture_id, sends_documents)
                .inspect_err(|error| eprintln!("Capture {capture_id} illisible : {error:#}"))
                .unwrap_or(true)
        };
        Ok(Self::of(has_model, &jobs, may_leave))
    }

    /// `jobs` va du plus récent au plus ancien. `may_leave` dit si une Capture peut partir vers
    /// l'IA.
    fn of(has_model: bool, jobs: &[Job], may_leave: impl Fn(&str) -> bool) -> Self {
        let mut reasons = HashMap::new();
        for (capture_id, reason) in jobs.iter().flat_map(asked) {
            let known = reasons.entry(capture_id.to_string()).or_insert(reason);
            // Un lot en cours n'a pas encore laissé la place aux reprises.
            if reason == Undescribed::Waiting {
                *known = reason;
            }
        }
        for attempt in attempts(jobs) {
            reasons.insert(attempt.capture_id.to_string(), Undescribed::Waiting);
        }
        // Un document que la personne garde désormais ici n'attend plus rien.
        reasons
            .retain(|capture_id, reason| *reason == Undescribed::NotAsked || may_leave(capture_id));
        let transcribed = reasons
            .keys()
            .filter_map(|capture_id| {
                let replacement = transcriptions::replacement(jobs, capture_id)?;
                Some((capture_id.clone(), replacement))
            })
            .collect::<Vec<_>>();
        for (capture_id, replacement) in transcribed {
            // Seule la version transcrite compte encore.
            reasons.remove(&capture_id);
            if transcriptions::will_describe(jobs, replacement) {
                reasons.insert(replacement.to_string(), Undescribed::Waiting);
            }
        }
        Self { has_model, reasons }
    }

    /// `captures` sont celles d'une même Source, sans description.
    pub(super) fn why<'a>(&self, captures: impl Iterator<Item = &'a str>) -> Undescribed {
        if !self.has_model {
            return Undescribed::NoModel;
        }
        captures
            .filter_map(|capture_id| self.reasons.get(capture_id))
            .min()
            .copied()
            .unwrap_or(Undescribed::NotAsked)
    }
}

/// Les Captures dont ce Job a demandé la description, et où il en est.
fn asked(job: &Job) -> Vec<(&str, Undescribed)> {
    let state = |is_missing: bool| match job.state.as_str() {
        state if !is_terminal(state) => Undescribed::Waiting,
        "cancelled" => Undescribed::NotAsked,
        _ if is_missing => Undescribed::Failed,
        _ => Undescribed::NotAsked,
    };
    if is_description(job) {
        let reason = if was_kept_here(job) {
            Undescribed::NotAsked
        } else {
            state(job.state != "succeeded")
        };
        return vec![(&job.source, reason)];
    }
    job.batch_items
        .iter()
        .filter_map(|item| {
            let is_missing = item.description? != DescriptionState::Published;
            Some((item.capture_id.as_deref()?, state(is_missing)))
        })
        .collect()
}

struct Attempt<'a> {
    capture_id: &'a str,
    retry_of: Option<&'a str>,
    due_at: u64,
}

/// La personne gardait ses documents ici : les envoyer plus tard demande un nouveau partage.
fn was_kept_here(job: &Job) -> bool {
    job.error
        .as_ref()
        .is_some_and(|error| error.code == AgentErrorCode::DocumentKeptHere.as_str())
}

fn is_description(job: &Job) -> bool {
    job.operation.describes_with(REMOTE_DERIVE_PROVIDER)
}

/// Les reprises, de la plus proche à la plus lointaine. `jobs` va du plus récent au plus ancien : le dernier
/// lot de chaque Capture décide.
fn attempts(jobs: &[Job]) -> Vec<Attempt<'_>> {
    let mut seen = HashSet::new();
    let mut attempts = Vec::new();
    for batch in jobs {
        let JobOperation::KnowledgeBatch { provider, .. } = &batch.operation else {
            continue;
        };
        if provider != REMOTE_DERIVE_PROVIDER {
            continue;
        }
        for item in &batch.batch_items {
            let Some(capture_id) = item.capture_id.as_deref() else {
                continue;
            };
            if !seen.insert(capture_id)
                || !is_terminal(&batch.state)
                || batch.state == "cancelled"
                // Sans Fiche locale, l'Envoi a échoué : il se relance en entier.
                || item.reference.is_none()
                // Sa version transcrite a sa propre description, qu'une plus tardive
                // cacherait.
                || transcriptions::replacement(jobs, capture_id).is_some()
                || !matches!(
                    item.description,
                    Some(DescriptionState::Pending | DescriptionState::Failed)
                )
            {
                continue;
            }
            let Some((retry_of, due_at)) = schedule(jobs, capture_id, batch.created_at) else {
                continue;
            };
            attempts.push(Attempt {
                capture_id,
                retry_of,
                due_at,
            });
        }
    }
    attempts.sort_by_key(|attempt| attempt.due_at);
    attempts
}

/// `false` si cette Capture ne doit pas repartir seule vers le modèle distant.
fn describe_again(attempt: &Attempt<'_>, sends_documents: bool) -> Result<bool> {
    if !may_leave(attempt.capture_id, sends_documents)? {
        return Ok(false);
    }
    sends::describe_again(attempt.capture_id, REMOTE_DERIVE_PROVIDER, attempt.retry_of)?;
    Ok(true)
}

/// Tentative précédente et date de la suivante. `None` si la description est là, a été
/// annulée, ou a trop échoué.
fn schedule<'a>(jobs: &'a [Job], capture_id: &str, since: u64) -> Option<(Option<&'a str>, u64)> {
    let attempts = jobs
        .iter()
        .filter(|job| is_description(job) && job.source == capture_id && job.created_at >= since)
        .collect::<Vec<_>>();
    if attempts
        .iter()
        .any(|job| matches!(job.state.as_str(), "succeeded" | "cancelled") || was_kept_here(job))
    {
        return None;
    }
    let Some(last) = attempts.first() else {
        // Le PC s'est arrêté entre la Fiche locale et la demande au modèle.
        return Some((None, since));
    };
    let delay = RETRY_DELAYS_SECS.get(attempts.len().checked_sub(1)?)?;
    Some((Some(&last.id), last.updated_at.saturating_add(*delay)))
}

/// Une Capture effacée n'est plus à décrire.
fn may_leave(capture_id: &str, sends_documents: bool) -> Result<bool> {
    let path = captures_dir()?.join(capture_id).join("manifest.json");
    match read_json::<Manifest>(&path) {
        Ok(manifest) => Ok(derive::may_leave(&manifest, sends_documents)),
        Err(error) if is_not_found(&error) => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "un test doit échouer bruyamment")]
mod tests {
    use serde_json::{Value, json};

    use super::{Job, Progress, RETRY_DELAYS_SECS, Undescribed, attempts};

    const CAPTURE: &str = "capture-1";
    const TRANSCRIBED: &str = "capture-2";

    fn job(id: &str, state: &str, created_at: u64, operation: &Value, items: &Value) -> Job {
        serde_json::from_value(json!({
            "job_id": id, "state": state, "source": CAPTURE, "operation": operation,
            "policy": super::super::policy_for("remote-derive@1").unwrap(),
            "created_at": created_at, "updated_at": created_at, "worker_pid": null,
            "capture_id": null, "batch_items": items, "error": null,
        }))
        .unwrap()
    }

    fn batch(state: &str, description: &str, created_at: u64) -> Job {
        let reference = json!({
            "capture_id": CAPTURE, "artifact_id": "a", "sha256": "0", "locator": null,
        });
        job(
            &format!("lot-{created_at}"),
            state,
            created_at,
            &json!({
                "kind": "knowledge_batch", "sources": ["https://example.com/"],
                "derive_policy": super::super::policy_for("remote-derive@1").unwrap(),
                "provider": "mnesie-remote-derive",
            }),
            &json!([{
                "source": "https://example.com/", "capture_job_id": null, "capture_id": CAPTURE,
                "derive_job_id": null, "derive_id": null, "reference": reference,
                "description": description, "error": null,
            }]),
        )
    }

    fn description(state: &str, created_at: u64) -> Job {
        job(
            &format!("description-{created_at}"),
            state,
            created_at,
            &json!({
                "kind": "derive", "capture_id": CAPTURE, "provider": "mnesie-remote-derive",
                "recipe": {
                    "kind": "knowledge-card",
                    "target": {"kind": "capture", "capture_id": CAPTURE},
                },
                "parameters": {},
            }),
            &json!([]),
        )
    }

    /// Pourquoi la Capture n'est pas décrite, d'après des Jobs donnés dans l'ordre du temps.
    fn why(jobs: Vec<Job>) -> Undescribed {
        let jobs = jobs.into_iter().rev().collect::<Vec<_>>();
        Progress::of(true, &jobs, |_| true).why([CAPTURE, TRANSCRIBED].iter().copied())
    }

    #[test]
    fn a_running_batch_keeps_its_failed_description_waiting() {
        let jobs = vec![batch("running", "pending", 0), description("failed", 1)];

        assert_eq!(why(jobs), Undescribed::Waiting);
    }

    #[test]
    fn a_document_that_stays_here_waits_for_nothing() {
        let jobs = [description("failed", 1), batch("partial", "failed", 0)];
        let progress = Progress::of(true, &jobs, |_| false);

        assert_eq!(
            progress.why(std::iter::once(CAPTURE)),
            Undescribed::NotAsked
        );
    }

    #[test]
    fn the_transcribed_version_of_a_post_has_its_own_attempts() {
        let transcription = || {
            let mut job = job(
                "transcription",
                "succeeded",
                100,
                &json!({"kind": "reextract", "capture_id": CAPTURE}),
                &json!([]),
            );
            job.capture_id = Some(TRANSCRIBED.to_string());
            job
        };
        let failure = |at: u64| {
            let mut job = description("failed", at);
            job.source = TRANSCRIBED.to_string();
            job
        };
        let after = |failures: &[u64]| {
            let mut jobs = (1..=8)
                .map(|at| description("failed", at))
                .collect::<Vec<_>>();
            jobs.insert(0, batch("partial", "failed", 0));
            jobs.push(transcription());
            jobs.extend(failures.iter().copied().map(failure));
            why(jobs)
        };

        assert_eq!(after(&[]), Undescribed::Waiting);
        assert_eq!(after(&[101]), Undescribed::Waiting);
        assert_eq!(after(&[101, 102, 103]), Undescribed::Failed);
    }

    #[test]
    fn a_description_waits_until_its_last_attempt_fails() {
        let failures = |count: u64| {
            std::iter::once(batch("partial", "failed", 0))
                .chain((1..=count).map(|rank| description("failed", rank)))
                .collect::<Vec<_>>()
        };
        let all = u64::try_from(RETRY_DELAYS_SECS.len()).unwrap();

        assert_eq!(why(Vec::new()), Undescribed::NotAsked);
        assert_eq!(
            why(vec![batch("running", "pending", 0)]),
            Undescribed::Waiting
        );
        assert_eq!(why(failures(1)), Undescribed::Waiting);
        assert_eq!(why(failures(all)), Undescribed::Waiting);
        assert_eq!(why(failures(all + 1)), Undescribed::Failed);

        // La dernière demande est en cours.
        let mut asked_again = failures(all + 1);
        asked_again.push(description("running", 100));
        assert_eq!(why(asked_again), Undescribed::Waiting);
        assert_eq!(
            why(vec![batch("cancelled", "pending", 0)]),
            Undescribed::NotAsked
        );
    }

    /// Date de la prochaine tentative, d'après des Jobs donnés dans l'ordre du temps.
    fn due_at(jobs: Vec<Job>) -> Option<u64> {
        let jobs = jobs.into_iter().rev().collect::<Vec<_>>();
        attempts(&jobs).first().map(|attempt| attempt.due_at)
    }

    #[test]
    fn each_failure_waits_longer_until_the_last_attempt() {
        let failed = |count: u64| {
            std::iter::once(batch("partial", "failed", 100))
                .chain((0..count).map(|rank| description("failed", 101 + rank)))
                .collect::<Vec<_>>()
        };
        for (count, delay) in (1..).zip(RETRY_DELAYS_SECS) {
            assert_eq!(due_at(failed(count)), Some(100 + count + delay), "{count}");
        }
        let too_many = u64::try_from(RETRY_DELAYS_SECS.len()).unwrap() + 1;
        assert_eq!(due_at(failed(too_many)), None);

        // Un nouveau partage redonne toutes les tentatives.
        let mut shared_again = failed(too_many);
        shared_again.push(batch("partial", "failed", 200));
        shared_again.push(description("failed", 201));
        assert_eq!(due_at(shared_again), Some(201 + RETRY_DELAYS_SECS[0]));
    }

    #[test]
    fn a_shutdown_before_or_during_the_description_is_resumed() {
        assert_eq!(
            due_at(vec![batch("interrupted", "pending", 100)]),
            Some(100)
        );
        let cut = vec![
            batch("interrupted", "pending", 100),
            description("interrupted", 101),
        ];
        assert_eq!(due_at(cut), Some(101 + RETRY_DELAYS_SECS[0]));
    }

    #[test]
    fn a_finished_running_or_cancelled_description_is_not_resumed() {
        for (state, item, last) in [
            ("succeeded", "published", "succeeded"),
            ("partial", "failed", "succeeded"),
            ("partial", "failed", "cancelled"),
            ("running", "pending", "running"),
            ("cancelled", "pending", "failed"),
        ] {
            let jobs = vec![batch(state, item, 100), description(last, 101)];
            assert_eq!(due_at(jobs), None, "{state} {item} {last}");
        }
        // Le dernier lot décide, même si un ancien avait échoué.
        let jobs = vec![
            batch("partial", "failed", 100),
            description("failed", 101),
            batch("succeeded", "published", 200),
        ];
        assert_eq!(due_at(jobs), None);
    }
}
