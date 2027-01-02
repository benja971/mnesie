//! API native d'Ollama : celle qui imite `OpenAI` ne règle pas la taille du contexte.

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Content, Part, Question};

/// Le français tient en un peu plus de trois caractères par jeton.
const CHARS_PER_TOKEN: usize = 3;
const TOKENS_PER_IMAGE: usize = 1_500;
/// Changer la taille du contexte recharge le modèle : peu de tailles différentes servent.
const MIN_CONTEXT: usize = 8_192;
const MAX_CONTEXT: usize = 131_072;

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
