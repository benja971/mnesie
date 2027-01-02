//! API Messages d'Anthropic.

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Content, Part, Question, shape};
use crate::agent::{AgentErrorCode, coded_error};

pub(super) const VERSION: &str = "2026-10-21";
/// Le raisonnement ne se coupe pas sur tous les modèles et compte dans la limite de sortie.
const REASONING_TOKENS: usize = 4_000;

#[derive(Deserialize)]
struct Response {
    stop_reason: Option<String>,
    content: Vec<Block>,
}

#[derive(Deserialize)]
struct Block {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

pub(super) fn body(model: &str, question: &Question) -> Value {
    let content = match &question.content {
        Content::Text(text) => json!(text),
        Content::Parts(parts) => parts.iter().map(block).collect(),
    };
    let mut output = json!({"effort": "low"});
    if let (Some(schema), Some(fields)) = (&question.schema, output.as_object_mut()) {
        fields.insert(
            "format".to_string(),
            json!({"type": "json_schema", "schema": shape::without_list_limits(&schema.shape)}),
        );
    }
    let mut body = json!({
        "model": model,
        "max_tokens": question.max_tokens.saturating_add(REASONING_TOKENS),
        "messages": [{"role": "user", "content": content}],
        "output_config": output,
    });
    if let (Some(instructions), Some(fields)) = (question.instructions, body.as_object_mut()) {
        fields.insert("system".to_string(), json!(instructions));
    }
    body
}

fn block(part: &Part) -> Value {
    match part {
        Part::Text(text) => json!({"type": "text", "text": text}),
        Part::Jpeg(bytes) => json!({
            "type": "image",
            "source": {
                "type": "base64", "media_type": "image/jpeg", "data": STANDARD.encode(bytes),
            },
        }),
    }
}

pub(super) fn read(response: &[u8]) -> Result<Option<String>> {
    let response: Response =
        serde_json::from_slice(response).context("parsing remote model response")?;
    match response.stop_reason.as_deref() {
        Some("max_tokens" | "model_context_window_exceeded") => Ok(None),
        Some("refusal") => Err(coded_error(
            AgentErrorCode::AiAnswerRefused,
            "the model refused to answer",
        )),
        Some("schema_enforcement_failed") => Err(coded_error(
            AgentErrorCode::AiAnswerInvalid,
            "the model could not follow the requested format",
        )),
        _ => Ok(Some(
            response
                .content
                .into_iter()
                .filter(|block| block.kind == "text")
                .filter_map(|block| block.text)
                .collect(),
        )),
    }
}
