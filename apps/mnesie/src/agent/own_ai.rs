//! Page IA des Paramètres : brancher, essayer et débrancher l'IA de la personne.

use std::fs;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::{CodedError, descriptions, repository_dir};
use crate::ai::{self, KeyPlace, KeySource, Secret};
use crate::config::{AiService, Config, RemoteDeriveConfig};
use crate::inference::{self, LocalModels};
use crate::unique_id::unique_id;

#[derive(Serialize)]
pub(super) struct Overview {
    current: Option<Known>,
    /// Celle de `config.toml`, quand l'app en utilise une autre ou aucune.
    configured: Option<Known>,
}

#[derive(Serialize)]
struct Known {
    service: AiService,
    /// `None` si l'adresse écrite dans `config.toml` est illisible.
    host: Option<String>,
    base_url: Option<String>,
    model: String,
    is_on_this_pc: bool,
    key: Option<KeptIn>,
    /// Branchée alors que son essai avait échoué.
    has_failed_trial: bool,
    sends_documents: bool,
}

/// Où est la clé, jamais laquelle.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum KeptIn {
    Keyring,
    PrivateFile,
    ConfigFile,
}

impl Known {
    fn of(ai: &RemoteDeriveConfig, has_failed_trial: bool) -> Self {
        Self {
            service: ai.service,
            host: ai.host().ok(),
            base_url: ai.base_url().map(ToString::to_string),
            model: ai.model.clone(),
            is_on_this_pc: ai.is_on_this_pc().unwrap_or(false),
            key: match ai.stored_key() {
                Some(KeyPlace::Keyring) => Some(KeptIn::Keyring),
                Some(KeyPlace::PrivateFile) => Some(KeptIn::PrivateFile),
                Some(KeyPlace::ConfigFile(_)) => Some(KeptIn::ConfigFile),
                None => ai.api_key_file.as_ref().map(|_| KeptIn::ConfigFile),
            },
            has_failed_trial,
            sends_documents: ai.sends_documents,
        }
    }
}

/// Ce que la personne a rempli. Sans clé, celle déjà gardée pour la même adresse sert encore.
#[derive(Deserialize)]
pub(super) struct Request {
    service: AiService,
    #[serde(default)]
    base_url: Option<String>,
    model: String,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    has_failed_trial: bool,
    #[serde(default)]
    sends_documents: bool,
}

#[derive(Deserialize)]
pub(super) struct DocumentsChoice {
    sends_documents: bool,
}

impl Request {
    fn into_ai(self, current: Option<&RemoteDeriveConfig>) -> Result<RemoteDeriveConfig> {
        let filled = |text: String| Some(text.trim().to_string()).filter(|text| !text.is_empty());
        let model = filled(self.model).context("choisis un modèle")?;
        let base_url = self.base_url.and_then(filled);
        let mut ai = RemoteDeriveConfig::new(self.service, base_url, model, KeySource::Absent);
        ai.sends_documents = self.sends_documents;
        ai.address()
            .context("cette adresse n'est pas complète, par exemple https://llm.exemple.fr/v1")?;
        ai.key = match self.key.and_then(filled) {
            Some(key) => KeySource::Typed(
                Secret::try_from(key)
                    .context("cette clé contient un espace ou un caractère inattendu")?,
            ),
            None => ai::kept_key(&ai, current)?,
        };
        Ok(ai)
    }
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum Trial {
    Works {
        seconds: u64,
    },
    Fails {
        cause: Option<&'static str>,
        detail: String,
    },
}

pub(super) fn overview() -> Result<Overview> {
    let configured = if ai::is_chosen_in_app()? {
        Config::load_file()?.remote_derive
    } else {
        None
    };
    let has_failed_trial = ai::has_failed_trial()?;
    Ok(Overview {
        current: current()?
            .as_ref()
            .map(|ai| Known::of(ai, has_failed_trial)),
        configured: configured.as_ref().map(|ai| Known::of(ai, false)),
    })
}

fn current() -> Result<Option<RemoteDeriveConfig>> {
    Ok(Config::load()?.remote_derive)
}

/// Essaie cette IA avec une image de Mnésie. Elle n'est pas branchée pour autant.
pub(super) fn check(request: Request) -> Result<Trial> {
    let current = current()?;
    let ai = request.into_ai(current.as_ref())?;
    let scratch = repository_dir()?.join(format!("ai-trial-{}", unique_id()));
    fs::create_dir_all(&scratch).context("creating the AI trial directory")?;
    let started = Instant::now();
    let outcome = inference::try_out(&ai, &scratch);
    fs::remove_dir_all(&scratch).context("removing the AI trial directory")?;
    let is_current = current.is_some_and(|current| {
        current.service == ai.service
            && current.model == ai.model
            && current.base_url() == ai.base_url()
            && !matches!(ai.key, KeySource::Typed(_))
    });
    if outcome.is_ok() && is_current {
        ai::mark_proven()?;
        descriptions::resume_now();
    }
    Ok(match outcome {
        Ok(()) => Trial::Works {
            seconds: started.elapsed().as_secs(),
        },
        Err(error) => Trial::Fails {
            cause: error
                .downcast_ref::<CodedError>()
                .map(|coded| coded.code().as_str()),
            detail: format!("{error:#}"),
        },
    })
}

pub(super) fn connect(request: Request) -> Result<()> {
    let current = current()?;
    let has_failed_trial = request.has_failed_trial;
    let mut ai = request.into_ai(current.as_ref())?;
    ai.is_hosted = ai.service == AiService::Ollama && inference::is_relayed(&ai.model);
    ai::connect(&ai, current.as_ref(), has_failed_trial)?;
    descriptions::resume_now();
    Ok(())
}

pub(super) fn send_documents(documents: &DocumentsChoice) -> Result<()> {
    ai::send_documents(documents.sends_documents)
}

#[derive(Deserialize)]
pub(super) struct ToDescribe {
    capture_ids: Vec<String>,
}

/// Fait décrire des fiches déjà gardées, une par une.
pub(super) fn describe(asked: ToDescribe) -> Result<()> {
    if current()?.is_none() {
        bail!("aucune IA n'est branchée");
    }
    descriptions::want(asked.capture_ids)?;
    descriptions::resume_now();
    Ok(())
}

pub(super) fn unplug() -> Result<()> {
    let is_configured = Config::load_file()?.remote_derive.is_some();
    ai::unplug(current()?.as_ref(), is_configured)?;
    descriptions::forget_wanted()
}

pub(super) fn restore() -> Result<()> {
    ai::restore(current()?.as_ref())?;
    descriptions::resume_now();
    Ok(())
}

pub(super) fn local_models() -> Result<LocalModels> {
    inference::local_models()
}
