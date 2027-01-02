//! API native d'Ollama : celle qui imite `OpenAI` ne règle pas la taille du contexte.

use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Content, Part, Question};

/// Le français tient en un peu plus de trois caractères par jeton.
const CHARS_PER_TOKEN: usize = 3;
const TOKENS_PER_IMAGE: usize = 1_500;
/// Changer la taille du contexte recharge le modèle : peu de tailles différentes servent.
const MIN_CONTEXT: usize = 8_192;
const MAX_CONTEXT: usize = 131_072;
pub const ADDRESS: &str = "http://127.0.0.1:11434";
const LOCAL_CALL_SECS: &str = "5";

#[derive(Deserialize)]
struct Response {
    done_reason: Option<String>,
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    content: String,
}

pub(super) fn body(model: &str, question: &Question) -> Value {
    let mut texts = Vec::new();
    let mut images = Vec::new();
    match &question.content {
        Content::Text(text) => texts.push(text.as_str()),
        Content::Parts(parts) => {
            for part in parts {
                match part {
                    Part::Text(text) => texts.push(text.as_str()),
                    Part::Jpeg(bytes) => images.push(STANDARD.encode(bytes)),
                }
            }
        }
    }
    let text = texts.join("\n\n");
    let mut messages = Vec::new();
    if let Some(instructions) = question.instructions {
        messages.push(json!({"role": "system", "content": instructions}));
    }
    let chars = text
        .chars()
        .chain(question.instructions.unwrap_or_default().chars())
        .count();
    let context = context_size(chars, images.len(), question.max_tokens);
    messages.push(json!({"role": "user", "content": text, "images": images}));
    let mut body = json!({
        "model": model,
        "stream": false,
        "think": false,
        // Une demande trop longue doit échouer, pas perdre son début en silence.
        "truncate": false,
        "options": {
            "temperature": question.attempt.temperature(),
            "num_predict": question.max_tokens,
            "num_ctx": context,
        },
        "messages": messages,
    });
    if let (Some(schema), Some(fields)) = (&question.schema, body.as_object_mut()) {
        fields.insert("format".to_string(), schema.shape.clone());
    }
    body
}

fn context_size(chars: usize, images: usize, max_tokens: usize) -> usize {
    chars
        .div_ceil(CHARS_PER_TOKEN)
        .saturating_add(images.saturating_mul(TOKENS_PER_IMAGE))
        .saturating_add(max_tokens)
        .checked_next_power_of_two()
        .unwrap_or(MAX_CONTEXT)
        .clamp(MIN_CONTEXT, MAX_CONTEXT)
}

pub(super) fn read(response: &[u8]) -> Result<Option<String>> {
    let response: Response =
        serde_json::from_slice(response).context("parsing remote model response")?;
    let is_whole = response.done_reason.as_deref() != Some("length");
    Ok(is_whole.then_some(response.message.content))
}

/// Un modèle d'Ollama qui lit les images.
#[derive(Serialize)]
pub struct LocalModel {
    pub name: String,
    /// Il tourne chez Ollama, pas sur ce PC.
    pub is_hosted: bool,
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LocalModels {
    /// Ollama ne répond pas : il n'est pas installé, ou pas lancé.
    Absent,
    Found {
        models: Vec<LocalModel>,
    },
}

#[derive(Deserialize)]
struct Tags {
    models: Vec<Tag>,
}

#[derive(Deserialize)]
struct Tag {
    name: String,
    remote_host: Option<String>,
}

#[derive(Deserialize)]
struct Shown {
    #[serde(default)]
    capabilities: Vec<String>,
    remote_host: Option<String>,
}

/// Les modèles d'Ollama sur ce PC qui peuvent décrire une Source.
pub fn local_models() -> Result<LocalModels> {
    let Some(tags) = local_call("api/tags", None)? else {
        return Ok(LocalModels::Absent);
    };
    let tags: Tags = serde_json::from_slice(&tags).context("parsing the Ollama models")?;
    let mut models = Vec::new();
    for tag in tags.models {
        let shown = match show(&tag.name) {
            Ok(shown) => shown,
            Err(error) => {
                eprintln!("modèle {} d'Ollama ignoré : {error:#}", tag.name);
                continue;
            }
        };
        if shown.capabilities.iter().any(|one| one == "vision") {
            models.push(LocalModel {
                is_hosted: is_hosted(&tag.name)
                    || tag.remote_host.is_some()
                    || shown.remote_host.is_some(),
                name: tag.name,
            });
        }
    }
    Ok(LocalModels::Found { models })
}

fn show(model: &str) -> Result<Shown> {
    let asked = json!({"model": model}).to_string();
    let shown = local_call("api/show", Some(&asked))?.context("Ollama did not describe it")?;
    serde_json::from_slice(&shown).context("parsing an Ollama model")
}

/// Un modèle copié sous un autre nom garde la machine qui le fait tourner.
pub fn is_relayed(model: &str) -> bool {
    match show(model) {
        Ok(shown) => shown.remote_host.is_some(),
        Err(error) => {
            eprintln!("Ollama ne dit pas où tourne {model} : {error:#}");
            false
        }
    }
}

/// Ollama nomme ainsi un modèle qu'il héberge lui-même.
pub fn is_hosted(model: &str) -> bool {
    model.ends_with(":cloud") || model.ends_with("-cloud")
}

/// `None` si Ollama ne répond pas.
fn local_call(path: &str, body: Option<&str>) -> Result<Option<Vec<u8>>> {
    let mut command = Command::new("curl");
    command.args(["-q", "--silent", "--fail", "--proto", "=http"]);
    command.args(["--noproxy", "127.0.0.1", "--max-time", LOCAL_CALL_SECS]);
    if let Some(body) = body {
        command.args(["--data", body]);
    }
    let output = command
        .arg(format!("{ADDRESS}/{path}"))
        .stdin(Stdio::null())
        .output()
        .context("launching curl")?;
    Ok(output.status.success().then_some(output.stdout))
}

#[cfg(test)]
mod tests {
    use super::context_size;

    #[test]
    fn the_context_grows_by_doubling_between_its_limits() {
        for (chars, images, expected) in [
            (0, 0, 8_192),
            (17_076, 0, 8_192),
            (17_077, 0, 16_384),
            (0, 4, 16_384),
            (1_000_000, 0, 131_072),
        ] {
            assert_eq!(
                context_size(chars, images, 2_500),
                expected,
                "{chars} {images}"
            );
        }
    }
}
