//! Vidéos reçues avant le Modèle de transcription : une fois qu'il est là, leurs
//! paroles sont lues depuis les médias conservés, puis leur Fiche est refaite.
//!
//! Tout se lit dans les Captures et les Jobs : un arrêt du PC ne perd rien.

use std::collections::HashMap;
use std::fs::{self, File};
use std::thread;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};
use fs2::FileExt;

use super::{
    Job, JobOperation, LOCAL_DERIVE_PROVIDER, MODEL_MISSING, Manifest, REMOTE_DERIVE_PROVIDER,
    is_terminal, jobs_dir, knowledge_social_identity, list_manifests, now_secs, repository_dir,
    sends,
};
use crate::config::Config;
use crate::model::Download;

/// Quand rien n'attend, ou après un échec.
const IDLE_DELAY: Duration = Duration::from_secs(30);
/// Pendant qu'une vidéo est reprise.
const BUSY_DELAY: Duration = Duration::from_secs(5);
const RETRY_DELAYS_SECS: [u64; 2] = [60, 600];

/// Va chercher le Modèle, puis reprend les vidéos qui l'attendaient. Ne rend pas la
/// main : l'app et `mnesie sync` lui donnent chacun un fil.
pub(super) fn keep_up(download: &Download) {
    download.finish();
    let mut seen = None;
    loop {
        let delay = match resume(&mut seen) {
            Ok(true) => BUSY_DELAY,
            Ok(false) => IDLE_DELAY,
            Err(error) => {
                eprintln!("reprise des transcriptions : {error:#}");
                IDLE_DELAY
            }
        };
        thread::sleep(delay);
    }
}

/// Lance au plus une étape. `true` si une autre doit suivre bientôt.
fn resume(seen: &mut Option<SystemTime>) -> Result<bool> {
    // Lu avant les Jobs : un changement pendant la lecture sera vu ensuite.
    let modified = fs::metadata(jobs_dir()?)
        .and_then(|metadata| metadata.modified())
        .context("reading the date of the Jobs directory")?;
    let config = Config::load()?;
    if *seen == Some(modified) || !config.model_path().exists() {
        return Ok(false);
    }
    // `sync` et `serve` tournent souvent ensemble : un seul reprend à la fois.
    let lock = File::create(repository_dir()?.join("transcriptions.lock"))
        .context("opening the transcriptions lock")?;
    if lock.try_lock_exclusive().is_err() {
        return Ok(true);
    }
    let silents = silents(&list_manifests()?);
    let step = if silents.is_empty() {
        Step::Done
    } else {
        next(
            &sends::jobs()?,
            &silents,
            config.remote_derive.is_some(),
            now_secs(),
        )
    };
    match step {
        Step::Done => {
            *seen = Some(modified);
            return Ok(false);
        }
        Step::Later => return Ok(false),
        Step::Wait => {}
        Step::Transcribe(capture_id) => sends::transcribe_again(&capture_id)?,
        Step::Describe {
            capture_id,
            provider,
            retry_of,
        } => sends::describe_again(&capture_id, provider, retry_of.as_deref())?,
    }
    Ok(true)
}

/// Une publication dont les paroles attendent le Modèle.
struct Silent {
    capture_id: String,
    /// Rien de plus récent sur ce PC pour la même publication.
    is_latest: bool,
}

fn silents(manifests: &[Manifest]) -> Vec<Silent> {
    let age = |manifest: &Manifest| (manifest.published_at, manifest.capture_version);
    let mut latest: HashMap<String, &Manifest> = HashMap::new();
    for manifest in manifests {
        if let Some(identity) = knowledge_social_identity(manifest) {
            let known = latest.entry(identity).or_insert(manifest);
            if age(known) < age(manifest) {
                *known = manifest;
            }
        }
    }
    let mut waiting = manifests
        .iter()
        .filter(|manifest| {
            manifest.capabilities.iter().any(|capability| {
                capability
                    .error
                    .as_ref()
                    .is_some_and(|error| error.code == MODEL_MISSING)
            })
        })
        .filter_map(|manifest| Some((manifest, knowledge_social_identity(manifest)?)))
        .collect::<Vec<_>>();
    // La dernière partagée est sans doute la plus attendue.
    waiting.sort_by_key(|(manifest, _)| std::cmp::Reverse(manifest.published_at));
    waiting
        .into_iter()
        .map(|(manifest, identity)| Silent {
            capture_id: manifest.capture_id.clone(),
            is_latest: latest
                .get(&identity)
                .is_some_and(|latest| latest.capture_id == manifest.capture_id),
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Done,
    /// Un Job n'a pas fini.
    Wait,
    /// Un échec attend sa prochaine tentative.
    Later,
    Transcribe(String),
    Describe {
        capture_id: String,
        provider: &'static str,
        retry_of: Option<String>,
    },
}

/// `jobs` va du plus récent au plus ancien.
fn next(jobs: &[Job], silents: &[Silent], has_remote: bool, now: u64) -> Step {
    let mut result = Step::Done;
    for silent in silents {
        match plan(jobs, silent, has_remote, now) {
            Step::Done => {}
            Step::Later => result = Step::Later,
            Step::Wait => return Step::Wait,
            // Un nouveau partage passe avant une reprise.
            _ if jobs.iter().any(|job| {
                matches!(job.operation, JobOperation::KnowledgeBatch { .. })
                    && !is_terminal(&job.state)
            }) =>
            {
                return Step::Wait;
            }
            step => return step,
        }
    }
    result
}

fn plan(jobs: &[Job], silent: &Silent, has_remote: bool, now: u64) -> Step {
    let capture_id = silent.capture_id.as_str();
    let Some(capture_id) = replacement(jobs, capture_id) else {
        let runs = jobs
            .iter()
            .filter(|job| is_transcription_of(job, capture_id))
            .collect::<Vec<_>>();
        if runs.is_empty() && !silent.is_latest {
            return Step::Done;
        }
        return attempt(&runs, now, |_| Step::Transcribe(capture_id.to_string()));
    };
    // Refait les Fiches demandées au partage, par les mêmes Providers.
    let Some(asked) = jobs.iter().find_map(|job| match &job.operation {
        JobOperation::KnowledgeBatch { provider, .. }
            if job
                .batch_items
                .iter()
                .any(|item| item.capture_id.as_deref() == Some(silent.capture_id.as_str())) =>
        {
            Some(provider)
        }
        _ => None,
    }) else {
        return Step::Done;
    };
    let mut result = Step::Done;
    for provider in [LOCAL_DERIVE_PROVIDER, REMOTE_DERIVE_PROVIDER] {
        if provider == REMOTE_DERIVE_PROVIDER && (asked != provider || !has_remote) {
            continue;
        }
        let runs = jobs
            .iter()
            .filter(|job| job.source == capture_id && job.operation.describes_with(provider))
            .collect::<Vec<_>>();
        if runs.iter().any(|job| job.state == "succeeded") {
            continue;
        }
        let step = attempt(&runs, now, |retry_of| Step::Describe {
            capture_id: capture_id.to_string(),
            provider,
            retry_of,
        });
        match step {
            Step::Done => {}
            Step::Later => result = Step::Later,
            step => return step,
        }
    }
    result
}

/// La tentative suivante, d'après les précédentes, de la plus récente à la plus ancienne.
fn attempt(runs: &[&Job], now: u64, launch: impl Fn(Option<String>) -> Step) -> Step {
    let Some(last) = runs.first() else {
        return launch(None);
    };
    if !is_terminal(&last.state) {
        return Step::Wait;
    }
    let delay = runs
        .len()
        .checked_sub(1)
        .and_then(|rank| RETRY_DELAYS_SECS.get(rank));
    match delay {
        Some(_) if last.state == "cancelled" => Step::Done,
        Some(delay) if last.updated_at.saturating_add(*delay) > now => Step::Later,
        Some(_) => launch(Some(last.id.clone())),
        None => Step::Done,
    }
}

fn is_transcription_of(job: &Job, capture_id: &str) -> bool {
    matches!(&job.operation, JobOperation::Reextract { capture_id: parent } if parent == capture_id)
}

/// La Capture qui a remplacé celle-ci, avec ses paroles.
pub(super) fn replacement<'a>(jobs: &'a [Job], capture_id: &str) -> Option<&'a str> {
    jobs.iter()
        .filter(|job| is_transcription_of(job, capture_id))
        .find_map(|job| job.capture_id.as_deref())
}

/// Vrai si la description de cette Capture transcrite est en route, ou à redemander.
pub(super) fn will_describe(jobs: &[Job], capture_id: &str) -> bool {
    let runs = jobs
        .iter()
        .filter(|job| {
            job.source == capture_id && job.operation.describes_with(REMOTE_DERIVE_PROVIDER)
        })
        .collect::<Vec<_>>();
    !runs.iter().any(|job| job.state == "succeeded")
        && attempt(&runs, now_secs(), |_| Step::Wait) != Step::Done
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "un test doit échouer bruyamment")]
mod tests {
    use serde_json::{Value, json};

    use super::{
        Job, LOCAL_DERIVE_PROVIDER, REMOTE_DERIVE_PROVIDER, RETRY_DELAYS_SECS, Silent, Step, next,
    };

    fn job(state: &str, at: u64, source: &str, operation: &Value, capture_id: Option<&str>) -> Job {
        serde_json::from_value(json!({
            "job_id": format!("job-{at}"), "state": state, "source": source,
            "operation": operation, "policy": super::super::policy_for("safe-local@1").unwrap(),
            "created_at": at, "updated_at": at, "worker_pid": null, "capture_id": capture_id,
            "batch_items": [], "error": null,
        }))
        .unwrap()
    }

    fn batch(state: &str, provider: &str) -> Job {
        let policy = super::super::policy_for("safe-local@1").unwrap();
        let mut batch = job(
            state,
            1,
            "knowledge-batch",
            &json!({
                "kind": "knowledge_batch", "sources": ["https://example.com/"],
                "derive_policy": policy, "provider": provider,
            }),
            None,
        );
        batch.batch_items = serde_json::from_value(json!([{
            "source": "https://example.com/", "capture_job_id": null, "capture_id": "old",
            "derive_job_id": null, "derive_id": null, "reference": null, "error": null,
        }]))
        .unwrap();
        batch
    }

    fn transcription(state: &str, at: u64) -> Job {
        let capture_id = (state == "succeeded").then_some("new");
        let operation = json!({"kind": "reextract", "capture_id": "old"});
        job(state, at, "old", &operation, capture_id)
    }

    fn description(state: &str, at: u64, provider: &str) -> Job {
        let target = json!({"kind": "capture", "capture_id": "new"});
        let operation = json!({
            "kind": "derive", "capture_id": "new", "provider": provider,
            "recipe": {"kind": "knowledge-card", "target": target}, "parameters": {},
        });
        job(state, at, "new", &operation, None)
    }

    /// L'étape suivante, d'après des Jobs donnés dans l'ordre du temps.
    fn step(jobs: Vec<Job>, now: u64) -> Step {
        let jobs = jobs.into_iter().rev().collect::<Vec<_>>();
        let old = Silent {
            capture_id: "old".to_string(),
            is_latest: true,
        };
        next(&jobs, &[old], true, now)
    }

    fn describe(provider: &'static str, retry_of: Option<&str>) -> Step {
        Step::Describe {
            capture_id: "new".to_string(),
            provider,
            retry_of: retry_of.map(str::to_string),
        }
    }

    #[test]
    fn a_silent_video_is_transcribed_then_described_like_at_first() {
        let (local, remote) = (LOCAL_DERIVE_PROVIDER, REMOTE_DERIVE_PROVIDER);
        let shared = |provider| batch("succeeded", provider);
        let old = || Step::Transcribe("old".to_string());
        assert_eq!(step(vec![shared(remote)], 10), old());
        assert_eq!(
            step(vec![shared(remote), transcription("running", 2)], 10),
            Step::Wait
        );
        let heard = || vec![shared(remote), transcription("succeeded", 2)];
        assert_eq!(step(heard(), 10), describe(local, None));
        let mut jobs = heard();
        jobs.push(description("succeeded", 3, local));
        assert_eq!(step(jobs, 10), describe(remote, None));
        let mut jobs = heard();
        jobs.push(description("succeeded", 3, local));
        jobs.push(description("succeeded", 4, remote));
        assert_eq!(step(jobs, 10), Step::Done);

        // Un partage décrit sur ce PC ne part pas vers le modèle distant.
        let jobs = vec![
            shared(local),
            transcription("succeeded", 2),
            description("succeeded", 3, local),
        ];
        assert_eq!(step(jobs, 10), Step::Done);
        // Une Capture faite sans Fiche n'en reçoit pas.
        assert_eq!(step(vec![transcription("succeeded", 2)], 10), Step::Done);
    }

    #[test]
    fn a_new_share_goes_first_and_an_older_version_is_left_alone() {
        let running = batch("running", LOCAL_DERIVE_PROVIDER);
        assert_eq!(step(vec![running], 10), Step::Wait);
        let older = Silent {
            capture_id: "old".to_string(),
            is_latest: false,
        };
        assert_eq!(next(&[], &[older], true, 10), Step::Done);
    }

    #[test]
    fn a_failure_is_retried_a_few_times() {
        let failed = |count: u64| {
            (0..count)
                .map(|rank| transcription("failed", 100 + rank))
                .collect::<Vec<_>>()
        };
        for (count, delay) in (1..).zip(RETRY_DELAYS_SECS) {
            let due = 99 + count + delay;
            assert_eq!(step(failed(count), due - 1), Step::Later);
            assert_eq!(step(failed(count), due), Step::Transcribe("old".into()));
        }
        assert_eq!(step(failed(3), 1_000_000), Step::Done);
        assert_eq!(
            step(vec![transcription("cancelled", 1)], 1_000_000),
            Step::Done
        );

        let jobs = vec![
            batch("succeeded", LOCAL_DERIVE_PROVIDER),
            transcription("succeeded", 2),
            description("failed", 3, LOCAL_DERIVE_PROVIDER),
        ];
        assert_eq!(
            step(jobs, 1_000),
            describe(LOCAL_DERIVE_PROVIDER, Some("job-3"))
        );
    }
}
