//! Appel d'un service avec `curl`, et cause d'un appel refusé.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use fs2::FileExt;
use serde_json::Value;

use super::{anthropic, route};
use crate::agent::{AgentErrorCode, ai_lock_path, coded_error};
use crate::config::{AiService, RemoteDeriveConfig};

/// Un modèle qui tourne sur un PC ordinaire écrit quelques jetons par seconde.
const LOCAL_LIMIT_SECS: &str = "900";
const REMOTE_LIMIT_SECS: &str = "180";
const CURL_TIMED_OUT: i32 = 28;
const CURL_NAME_UNKNOWN: i32 = 6;
const CURL_CONNECTION_REFUSED: i32 = 7;
/// `time_connect` de `curl` quand aucune connexion ne s'est faite.
const NEVER_CONNECTED: &str = "0.000000";
const RETRY_DELAY: Duration = Duration::from_secs(1);
/// Ces 429 d'`OpenAI` durent jusqu'à ce que la personne paie ou change sa limite.
const EXHAUSTED: [&str; 6] = [
    "insufficient_quota",
    "credit_balance_exhausted",
    "organization_spend_limit_exceeded",
    "project_spend_limit_exceeded",
    "api_key_spend_limit_exceeded",
    "organization_usage_limit_exceeded",
];

/// Un appel qui n'a pas donné de réponse.
struct Failure {
    curl_status: Option<i32>,
    http_status: String,
    /// Vrai si la machine n'a jamais répondu, même lentement.
    is_unconnected: bool,
    response: String,
    message: String,
}

pub(super) fn post(config: &RemoteDeriveConfig, body: &Value, scratch: &Path) -> Result<Vec<u8>> {
    let key = read_key(config)?;
    let _turn = match config.service {
        AiService::Ollama => Some(local_turn()?),
        AiService::Openai | AiService::Anthropic | AiService::Compatible => None,
    };
    let body_path = scratch.join("body.json");
    fs::write(
        &body_path,
        serde_json::to_vec(body).context("serializing remote Derive request")?,
    )
    .context("writing remote Derive request")?;
    let mut answer = send(config, key.as_deref(), &body_path, scratch)?;
    if let Err(failure) = &answer
        && failure.was_not_processed()
    {
        eprintln!("nouvel essai après : {}", failure.message.trim());
        thread::sleep(RETRY_DELAY);
        answer = send(config, key.as_deref(), &body_path, scratch)?;
    }
    answer.map_err(|failure| match failure.cause() {
        Some(code) => coded_error(code, failure.message),
        None => anyhow!(failure.message),
    })
}

/// Attend son tour : ce PC ne fait tourner qu'un modèle, et une demande en attente dans Ollama
/// userait son délai. Le verrou vaut entre processus et tombe avec le fichier.
fn local_turn() -> Result<File> {
    let lock = File::create(ai_lock_path()?).context("opening the local AI lock")?;
    lock.lock_exclusive().context("waiting for the local AI")?;
    Ok(lock)
}

/// La clé passe par stdin : elle n'apparaît ni dans les arguments du processus, ni dans un
/// fichier, ni dans une erreur.
fn send(
    config: &RemoteDeriveConfig,
    key: Option<&str>,
    body: &Path,
    scratch: &Path,
) -> Result<Result<Vec<u8>, Failure>> {
    let address = config.address()?;
    let response_path = scratch.join("response.json");
    // Une réponse d'un premier essai ne doit pas passer pour celle-ci.
    fs::write(&response_path, "").context("clearing remote model response")?;
    let (path, limit) = match config.service {
        AiService::Openai | AiService::Compatible => ("chat/completions", REMOTE_LIMIT_SECS),
        AiService::Anthropic => ("messages", REMOTE_LIMIT_SECS),
        AiService::Ollama => ("api/chat", LOCAL_LIMIT_SECS),
    };
    let mut command = Command::new("curl");
    command
        // `-q` d'abord : ignore un ~/.curlrc qui changerait la destination.
        .args(["-q", "--silent", "--show-error", "--fail-with-body"])
        .args(route::arguments(&address)?)
        .args(["--connect-timeout", "20", "--max-time", limit])
        .args(["--header", "Content-Type: application/json"]);
    if config.service == AiService::Anthropic {
        command
            .arg("--header")
            .arg(format!("anthropic-version: {}", anthropic::VERSION));
    }
    let mut child = command
        .arg("--data-binary")
        .arg(format!("@{}", body.display()))
        .arg("--output")
        .arg(&response_path)
        .args(["--write-out", "%{http_code} %{time_connect}"])
        .args(["--config", "-"])
        .arg(format!("{}/{path}", address.as_str().trim_end_matches('/')))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("launching curl")?;
    let mut input = child
        .stdin
        .take()
        .context("opening curl configuration input")?;
    if let Some(key) = key {
        let header = match config.service {
            AiService::Anthropic => format!("header = \"x-api-key: {key}\"\n"),
            AiService::Openai | AiService::Ollama | AiService::Compatible => {
                format!("header = \"Authorization: Bearer {key}\"\n")
            }
        };
        input
            .write_all(header.as_bytes())
            .context("sending curl configuration")?;
    }
    drop(input);
    let result = child.wait_with_output().context("waiting for curl")?;
    let response = fs::read(&response_path).unwrap_or_default();
    if result.status.success() {
        return Ok(Ok(response));
    }
    let response = String::from_utf8_lossy(&response).into_owned();
    let mut detail = response.chars().take(500).collect::<String>();
    if let Some(key) = key {
        detail = detail.replace(key, "[clé masquée]");
    }
    let report = String::from_utf8_lossy(&result.stdout);
    let (http_status, connected_after) = report.split_once(' ').unwrap_or((&report, ""));
    Ok(Err(Failure {
        curl_status: result.status.code(),
        http_status: http_status.trim().to_string(),
        is_unconnected: connected_after.trim() == NEVER_CONNECTED,
        message: format!(
            "remote model call failed: {} {detail}",
            String::from_utf8_lossy(&result.stderr).trim()
        ),
        response,
    }))
}

impl Failure {
    /// Redemander aussitôt ne coûte rien : le service n'a pas traité la demande. Après un délai
    /// dépassé ou une erreur interne, il a pu la facturer : la reprise du Job s'en charge.
    fn was_not_processed(&self) -> bool {
        matches!(self.http_status.as_str(), "503" | "529")
            || self.curl_status == Some(CURL_CONNECTION_REFUSED)
    }

    /// Ce que la personne peut corriger ou comprendre. `None` pour une panne du service.
    fn cause(&self) -> Option<AgentErrorCode> {
        match self.http_status.as_str() {
            "401" | "403" => Some(AgentErrorCode::AiKeyRefused),
            "402" => Some(AgentErrorCode::AiCreditExhausted),
            // Anthropic annonce ainsi un solde vide.
            "400" if self.response.contains("credit balance") => {
                Some(AgentErrorCode::AiCreditExhausted)
            }
            "404" => Some(AgentErrorCode::AiModelUnknown),
            "429" if EXHAUSTED.iter().any(|code| self.response.contains(code)) => {
                Some(AgentErrorCode::AiCreditExhausted)
            }
            "429" => Some(AgentErrorCode::AiRateLimited),
            _ => match self.curl_status? {
                CURL_TIMED_OUT if self.is_unconnected => Some(AgentErrorCode::AiUnreachable),
                CURL_TIMED_OUT => Some(AgentErrorCode::AiTooSlow),
                CURL_NAME_UNKNOWN | CURL_CONNECTION_REFUSED => Some(AgentErrorCode::AiUnreachable),
                _ => None,
            },
        }
    }
}

fn read_key(config: &RemoteDeriveConfig) -> Result<Option<String>> {
    let missing = |message: String| coded_error(AgentErrorCode::AiKeyMissing, message);
    let Some(path) = &config.api_key_file else {
        return match config.service {
            AiService::Openai | AiService::Anthropic => {
                Err(missing("this AI service needs an API key".to_string()))
            }
            AiService::Ollama | AiService::Compatible => Ok(None),
        };
    };
    let key = fs::read_to_string(path)
        .map_err(|error| missing(format!("reading AI key {}: {error}", path.display())))?;
    let key = key.trim();
    if key.is_empty()
        || !key
            .chars()
            .all(|character| character.is_ascii_graphic() && !matches!(character, '"' | '\\'))
    {
        return Err(missing(
            "AI key file does not contain a single valid key".to_string(),
        ));
    }
    Ok(Some(key.to_string()))
}
