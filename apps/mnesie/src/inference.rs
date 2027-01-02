//! Demande une réponse au modèle choisi par la personne. Les autres modules disent ce qu'ils
//! veulent savoir ; celui-ci connaît seul la forme de l'appel et l'accès au service.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::RemoteDeriveConfig;

pub const TRUNCATED: &str = "remote model output was truncated at its token limit";

/// Température d'une seconde demande.
const RETRY_TEMPERATURE: f64 = 0.3;

#[derive(Clone, Copy)]
pub enum Attempt {
    First,
    /// Après une réponse inutilisable : à l'identique, le modèle referait la même erreur.
    Again,
}

#[derive(Clone)]
pub enum Part {
    Text(String),
    Jpeg(Vec<u8>),
}

#[derive(Clone)]
pub enum Content {
    Text(String),
    /// Textes et images d'une Source, même quand elle n'a aucune image : un modèle ne répond
    /// pas la même chose au même texte envoyé sous l'autre forme.
    Parts(Vec<Part>),
}

impl Content {
    pub fn push_text(&mut self, text: String) {
        match self {
            Self::Text(content) => {
                content.push_str("\n\n");
                content.push_str(&text);
            }
            Self::Parts(parts) => parts.push(Part::Text(text)),
        }
    }
}

/// Forme imposée à la réponse, en JSON Schema.
#[derive(Clone)]
pub struct Schema {
    pub name: &'static str,
    pub shape: Value,
}

#[derive(Clone)]
pub struct Question {
    pub instructions: Option<&'static str>,
    pub content: Content,
    /// `None` pour une réponse en texte libre.
    pub schema: Option<Schema>,
    pub max_tokens: usize,
    pub attempt: Attempt,
}

impl Question {
    pub const fn new(content: Content, max_tokens: usize) -> Self {
        Self {
            instructions: None,
            content,
            schema: None,
            max_tokens,
            attempt: Attempt::First,
        }
    }
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    finish_reason: Option<String>,
    message: ChatMessage,
}

#[derive(Deserialize)]
struct ChatMessage {
    content: Option<String>,
}

/// Envoie une demande au modèle et rend sa réponse entière. Une réponse coupée est une erreur.
pub fn complete(
    config: &RemoteDeriveConfig,
    question: &Question,
    scratch: &Path,
) -> Result<String> {
    answer(config, question, scratch)?.context(TRUNCATED)
}

/// `None` si le modèle s'est arrêté à sa limite de jetons.
pub fn answer(
    config: &RemoteDeriveConfig,
    question: &Question,
    scratch: &Path,
) -> Result<Option<String>> {
    let body = chat_body(&config.model, question);
    let response: ChatResponse = serde_json::from_slice(&post(config, &body, scratch)?)
        .context("parsing remote model response")?;
    let choice = response
        .choices
        .into_iter()
        .next()
        .context("remote model returned no choice")?;
    let is_whole = choice.finish_reason.as_deref() != Some("length");
    Ok(is_whole.then(|| choice.message.content.unwrap_or_default()))
}

/// La demande, dans le format de chat d'`OpenAI`.
fn chat_body(model: &str, question: &Question) -> Value {
    let content = match &question.content {
        Content::Text(text) => json!(text),
        Content::Parts(parts) => parts.iter().map(chat_part).collect(),
    };
    let mut messages = Vec::new();
    if let Some(instructions) = question.instructions {
        messages.push(json!({"role": "system", "content": instructions}));
    }
    messages.push(json!({"role": "user", "content": content}));
    let mut body = json!({
        "model": model,
        "temperature": match question.attempt {
            Attempt::First => json!(0),
            Attempt::Again => json!(RETRY_TEMPERATURE),
        },
        "max_tokens": question.max_tokens,
        "messages": messages,
        // Extension vLLM : coupe le raisonnement, inutile pour ces sorties courtes.
        "chat_template_kwargs": {"enable_thinking": false},
    });
    if let (Some(schema), Some(fields)) = (&question.schema, body.as_object_mut()) {
        fields.insert(
            "response_format".to_string(),
            json!({"type": "json_schema", "json_schema": {
                "name": schema.name, "strict": true, "schema": schema.shape,
            }}),
        );
    }
    body
}

fn chat_part(part: &Part) -> Value {
    match part {
        Part::Text(text) => json!({"type": "text", "text": text}),
        Part::Jpeg(bytes) => json!({
            "type": "image_url",
            "image_url": {"url": format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes))},
        }),
    }
}

/// Appelle l'API avec `curl`. La clé passe par stdin : elle n'apparaît ni dans
/// les arguments du processus, ni dans un fichier, ni dans une erreur.
fn post(config: &RemoteDeriveConfig, body: &Value, scratch: &Path) -> Result<Vec<u8>> {
    if !config.base_url.starts_with("https://") {
        bail!("remote_derive.base_url must use https");
    }
    let key = fs::read_to_string(&config.api_key_file).with_context(|| {
        format!(
            "reading remote Derive API key {}",
            config.api_key_file.display()
        )
    })?;
    let key = key.trim();
    if key.is_empty()
        || !key
            .chars()
            .all(|character| character.is_ascii_graphic() && !matches!(character, '"' | '\\'))
    {
        bail!("remote Derive API key file does not contain a single valid key");
    }
    let body_path = scratch.join("body.json");
    fs::write(
        &body_path,
        serde_json::to_vec(body).context("serializing remote Derive request")?,
    )
    .context("writing remote Derive request")?;
    let response_path = scratch.join("response.json");
    let mut child = Command::new("curl")
        // `-q` d'abord : ignore un ~/.curlrc qui changerait la destination.
        .args(["-q", "--silent", "--show-error", "--fail-with-body"])
        .args(["--proto", "=https", "--connect-timeout", "20"])
        .args(["--max-time", "180", "--retry", "1"])
        .args(["--header", "Content-Type: application/json"])
        .arg("--data-binary")
        .arg(format!("@{}", body_path.display()))
        .arg("--output")
        .arg(&response_path)
        .args(["--config", "-"])
        .arg(format!(
            "{}/chat/completions",
            config.base_url.trim_end_matches('/')
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("launching curl")?;
    child
        .stdin
        .take()
        .context("opening curl configuration input")?
        .write_all(format!("header = \"Authorization: Bearer {key}\"\n").as_bytes())
        .context("sending curl configuration")?;
    let result = child.wait_with_output().context("waiting for curl")?;
    let response = fs::read(&response_path).unwrap_or_default();
    if !result.status.success() {
        let detail = String::from_utf8_lossy(&response)
            .chars()
            .take(500)
            .collect::<String>()
            .replace(key, "[clé masquée]");
        bail!(
            "remote model call failed: {} {detail}",
            String::from_utf8_lossy(&result.stderr).trim()
        );
    }
    Ok(response)
}
