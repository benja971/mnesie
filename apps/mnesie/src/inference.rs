//! Demande une réponse au modèle choisi par la personne. Les autres modules disent ce qu'ils
//! veulent savoir ; celui-ci connaît seul la forme de l'appel et l'accès au service.

use std::path::Path;

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::config::{AiService, RemoteDeriveConfig};

mod anthropic;
mod call;
mod chat;
mod ollama;
mod route;
mod shape;

pub const TRUNCATED: &str = "remote model output was truncated at its token limit";

/// Température d'une seconde demande, pour un service qui en accepte une.
const RETRY_TEMPERATURE: f64 = 0.3;

#[derive(Clone, Copy)]
pub enum Attempt {
    First,
    /// Après une réponse inutilisable : à l'identique, le modèle referait la même erreur.
    Again,
}

impl Attempt {
    fn temperature(self) -> Value {
        match self {
            Self::First => json!(0),
            Self::Again => json!(RETRY_TEMPERATURE),
        }
    }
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
    let model = &config.model;
    let body = match config.service {
        AiService::Openai => chat::openai_body(model, question),
        AiService::Compatible => chat::compatible_body(model, question),
        AiService::Anthropic => anthropic::body(model, question),
        AiService::Ollama => ollama::body(model, question),
    };
    let response = call::post(config, &body, scratch)?;
    let answer = match config.service {
        AiService::Openai | AiService::Compatible => chat::read(&response),
        AiService::Anthropic => anthropic::read(&response),
        AiService::Ollama => ollama::read(&response),
    }?;
    match (answer, &question.schema) {
        (Some(answer), Some(schema)) => shape::checked(answer, &schema.shape).map(Some),
        (answer, _) => Ok(answer),
    }
}

/// Réglages à garder avec ce que le modèle a écrit.
pub fn settings(config: &RemoteDeriveConfig, style: &str, max_tokens: usize) -> Value {
    let mut settings = json!({"style": style, "model": config.model, "max_tokens": max_tokens});
    let has_temperature = match config.service {
        AiService::Ollama | AiService::Compatible => true,
        AiService::Openai | AiService::Anthropic => false,
    };
    if let (true, Some(fields)) = (has_temperature, settings.as_object_mut()) {
        fields.insert("temperature".to_string(), Attempt::First.temperature());
    }
    settings
}
