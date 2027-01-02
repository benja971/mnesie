//! Format de chat d'`OpenAI`, que parlent aussi vLLM, `LiteLLM` et bien d'autres serveurs.

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{Content, Part, Question};
use crate::agent::{AgentErrorCode, coded_error};

#[derive(Deserialize)]
struct Response {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    finish_reason: Option<String>,
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    content: Option<String>,
    refusal: Option<String>,
}

pub(super) fn compatible_body(model: &str, question: &Question) -> Value {
    let mut body = common_body(model, question);
    body.insert("temperature".to_string(), question.attempt.temperature());
    body.insert("max_tokens".to_string(), json!(question.max_tokens));
    // Extension vLLM : coupe le raisonnement, inutile pour ces sorties courtes.
    body.insert(
        "chat_template_kwargs".to_string(),
        json!({"enable_thinking": false}),
    );
    Value::Object(body)
}

/// Les modèles récents d'`OpenAI` refusent `max_tokens` et une température.
pub(super) fn openai_body(model: &str, question: &Question) -> Value {
    let mut body = common_body(model, question);
    body.insert(
        "max_completion_tokens".to_string(),
        json!(question.max_tokens),
    );
    body.insert("reasoning_effort".to_string(), json!("none"));
    Value::Object(body)
}

fn common_body(model: &str, question: &Question) -> Map<String, Value> {
    let content = match &question.content {
        Content::Text(text) => json!(text),
        Content::Parts(parts) => parts.iter().map(chat_part).collect(),
    };
    let mut messages = Vec::new();
    if let Some(instructions) = question.instructions {
        messages.push(json!({"role": "system", "content": instructions}));
    }
    messages.push(json!({"role": "user", "content": content}));
    let mut body = Map::new();
    body.insert("model".to_string(), json!(model));
    body.insert("messages".to_string(), json!(messages));
    if let Some(schema) = &question.schema {
        body.insert(
            "response_format".to_string(),
            json!({"type": "json_schema", "json_schema": {
                "name": schema.name, "strict": true, "schema": schema.shape,
            }}),
        );
    }
    body
}

pub(super) fn read(response: &[u8]) -> Result<Option<String>> {
    let response: Response =
        serde_json::from_slice(response).context("parsing remote model response")?;
    let choice = response
        .choices
        .into_iter()
        .next()
        .context("remote model returned no choice")?;
    let is_filtered = choice.finish_reason.as_deref() == Some("content_filter");
    if is_filtered || choice.message.refusal.is_some() {
        return Err(coded_error(
            AgentErrorCode::AiAnswerRefused,
            "the model refused to answer",
        ));
    }
    let is_whole = choice.finish_reason.as_deref() != Some("length");
    Ok(is_whole.then(|| choice.message.content.unwrap_or_default()))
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
