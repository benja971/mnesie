//! La file des Jobs : les créer, les faire tourner l'un après l'autre, et dire où ils en sont.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};
use std::{fs, thread};

use anyhow::{Context, Result, bail};
use serde::Serialize;

use super::batches::run_knowledge_batch;
use super::discoveries::resolve_discoveries;
use super::local_capture::publish_capture;
use super::model::{Job, JobOperation, LedgerEvent, Manifest, StructuredError, WebRenderer};
use super::policy::{Policy, policy_for};
use super::publication::Publication;
use super::storage::{
    append_json_line, captures_dir, is_not_found, job_path, jobs_dir, lock_job, lock_jobs,
    now_secs, read_json, unlock_job, unlock_jobs, validate_id, write_json,
};
use super::{AgentErrorCode, CodedError, admission, coded_error, derive, print_json};
use crate::unique_id::unique_id;

pub(super) const JOB_QUEUE_POLL_INTERVAL: Duration = Duration::from_millis(25);

#[derive(Serialize)]
struct CreatedJob<'a> {
    job: &'a Job,
}

pub(super) fn continue_capture(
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

pub(super) fn create_capture_job(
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

pub(super) fn create_job(
    source: String,
    policy: Policy,
    operation: JobOperation,
    retry_of: Option<String>,
) -> Result<()> {
    let job = enqueue_job(source, policy, operation, retry_of, None)?;
    print_json(&CreatedJob { job: &job })
}

pub(super) fn enqueue_job(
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

pub(super) fn run_worker(job_id: &str) -> Result<()> {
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

pub(super) fn complete_continuation_job(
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

pub(super) fn coded_reason(error: &anyhow::Error) -> Option<&'static str> {
    error.chain().find_map(|cause| {
        cause
            .downcast_ref::<CodedError>()
            .map(|error| error.code.as_str())
    })
}

pub(super) fn print_job(job_id: &str) -> Result<()> {
    let job = reconcile_interrupted(job_id)?;
    print_json(&job)
}

pub(super) fn wait_for_job(job_id: &str, timeout_secs: u64) -> Result<()> {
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

pub(super) fn cancel_job(job_id: &str) -> Result<()> {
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

const WORKER_REGISTRATION_GRACE_SECS: u64 = 30;

pub(super) fn reconcile_interrupted(job_id: &str) -> Result<Job> {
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

pub(super) fn write_job(job: &Job) -> Result<()> {
    write_json(&job_path(&job.id)?, job)
}

pub(super) fn read_job(job_id: &str) -> Result<Job> {
    read_json(&job_path(job_id)?)
}

pub(super) fn append_job_event(job_id: &str, event: &str) -> Result<()> {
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

pub(super) fn is_terminal(state: &str) -> bool {
    matches!(
        state,
        "succeeded" | "partial" | "failed" | "cancelled" | "interrupted"
    )
}
