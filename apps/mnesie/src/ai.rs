//! L'IA choisie dans l'app : elle passe avant celle de `config.toml`, que Mnésie n'écrit pas.
//! Sa clé va dans le trousseau du système, ou dans un fichier privé si ce PC n'en a pas.

use std::fmt::{Debug, Formatter};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::agent::{AgentErrorCode, coded_error};
use crate::config::{AiService, RemoteDeriveConfig, config_file_path};
use crate::relay::{read_private, write_private};

const LABEL: &str = "Mnésie : clé de ton IA";

/// Une clé, jamais écrite par `Debug`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Secret(String);

impl TryFrom<String> for Secret {
    type Error = anyhow::Error;

    fn try_from(text: String) -> Result<Self> {
        let text = text.trim();
        let is_valid = !text.is_empty()
            && text
                .chars()
                .all(|one| one.is_ascii_graphic() && !matches!(one, '"' | '\\'));
        if !is_valid {
            bail!("the AI key must be a single word");
        }
        Ok(Self(text.to_string()))
    }
}

impl Debug for Secret {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("[clé masquée]")
    }
}

impl Secret {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Où se trouve la clé d'une IA.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum KeySource {
    /// Le fichier nommé par `config.toml`, s'il en nomme un.
    #[default]
    Config,
    Stored(KeyPlace),
    /// Tapée à l'instant, pour un essai.
    Typed(Secret),
    Absent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyPlace {
    Keyring,
    PrivateFile,
    /// Le fichier que nommait `config.toml` : l'app l'a gardé en changeant seulement le modèle.
    ConfigFile(PathBuf),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Choice {
    Connected(Connected),
    /// L'IA de `config.toml`, avec l'envoi des documents réglé dans l'app.
    Configured {
        sends_documents: bool,
    },
    /// La personne a débranché l'IA, même celle de `config.toml`.
    Unplugged,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Connected {
    service: AiService,
    base_url: Option<String>,
    model: String,
    key: Option<KeyPlace>,
    /// Le modèle tourne chez Ollama, même si son nom ne le dit pas.
    is_hosted: bool,
    /// Branchée alors que son essai avait échoué.
    has_failed_trial: bool,
    #[serde(default)]
    sends_documents: bool,
}

#[derive(Serialize, Deserialize)]
struct PrivateKey {
    account: String,
    secret: Secret,
}

fn directory() -> Result<PathBuf> {
    let directory = dirs::data_dir()
        .context("resolving data directory")?
        .join("mnesie");
    fs::create_dir_all(&directory).with_context(|| format!("creating {}", directory.display()))?;
    Ok(directory)
}

fn choice_path() -> Result<PathBuf> {
    Ok(directory()?.join("ai.json"))
}

fn key_path() -> Result<PathBuf> {
    Ok(directory()?.join("ai-key.json"))
}

fn choice() -> Result<Option<Choice>> {
    read_private(&choice_path()?)
}

/// L'IA à utiliser, d'après l'app puis `config.toml`.
pub fn chosen(configured: Option<RemoteDeriveConfig>) -> Result<Option<RemoteDeriveConfig>> {
    Ok(match choice()? {
        None => configured,
        Some(Choice::Configured { sends_documents }) => configured.map(|mut ai| {
            ai.sends_documents = sends_documents;
            ai
        }),
        Some(Choice::Unplugged) => None,
        Some(Choice::Connected(Connected {
            service,
            base_url,
            model,
            key,
            is_hosted,
            has_failed_trial: _,
            sends_documents,
        })) => {
            let key = key.map_or(KeySource::Absent, KeySource::Stored);
            let mut ai = RemoteDeriveConfig::new(service, base_url, model, key);
            ai.is_hosted = is_hosted;
            ai.sends_documents = sends_documents;
            Some(ai)
        }
    })
}

pub fn is_chosen_in_app() -> Result<bool> {
    Ok(match choice()? {
        Some(Choice::Connected(_) | Choice::Unplugged) => true,
        Some(Choice::Configured { .. }) | None => false,
    })
}

/// Change seulement l'envoi des documents à l'IA branchée.
pub fn send_documents(sends_documents: bool) -> Result<()> {
    let choice = match choice()? {
        Some(Choice::Connected(connected)) => Choice::Connected(Connected {
            sends_documents,
            ..connected
        }),
        Some(Choice::Configured { .. }) | None => Choice::Configured { sends_documents },
        Some(Choice::Unplugged) => bail!("aucune IA n'est branchée"),
    };
    write_private(&choice_path()?, &Some(choice))
}

fn proven_path() -> Result<PathBuf> {
    Ok(directory()?.join("ai-proven"))
}

/// L'IA branchée vient de réussir un essai : ce qui la bloquait est réglé.
pub fn mark_proven() -> Result<()> {
    let path = proven_path()?;
    fs::write(&path, "").with_context(|| format!("writing {}", path.display()))
}

/// Dernière fois que la personne a changé quelque chose à son IA.
pub fn changed_at() -> Result<SystemTime> {
    let mut latest = SystemTime::UNIX_EPOCH;
    for path in [choice_path()?, proven_path()?, config_file_path()?] {
        match fs::metadata(&path).and_then(|metadata| metadata.modified()) {
            Ok(modified) => latest = latest.max(modified),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("reading {}", path.display()));
            }
        }
    }
    Ok(latest)
}

pub fn has_failed_trial() -> Result<bool> {
    Ok(match choice()? {
        Some(Choice::Connected(connected)) => connected.has_failed_trial,
        Some(Choice::Configured { .. } | Choice::Unplugged) | None => false,
    })
}

/// Branche cette IA, et oublie la clé de celle qu'elle remplace.
pub fn connect(
    ai: &RemoteDeriveConfig,
    current: Option<&RemoteDeriveConfig>,
    has_failed_trial: bool,
) -> Result<()> {
    let account = account(ai)?;
    let key = match &ai.key {
        KeySource::Typed(secret) => Some(store(&account, secret)?),
        KeySource::Stored(place) => Some(place.clone()),
        KeySource::Config | KeySource::Absent => None,
    };
    // Avant d'écrire le choix : si l'ancienne clé ne part pas, la personne peut réessayer.
    if let Some(current) = current {
        let is_replaced =
            self::account(current)? == account && current.stored_key() == key.as_ref();
        if !is_replaced {
            forget_key(current)?;
        }
    }
    let choice = Choice::Connected(Connected {
        service: ai.service,
        base_url: ai.base_url().map(ToString::to_string),
        model: ai.model.clone(),
        key,
        is_hosted: ai.is_hosted,
        has_failed_trial,
        sends_documents: ai.sends_documents,
    });
    write_private(&choice_path()?, &Some(choice))
}

/// Ce que `ai` peut reprendre de la clé de l'IA actuelle : rien si l'adresse change.
pub fn kept_key(
    ai: &RemoteDeriveConfig,
    current: Option<&RemoteDeriveConfig>,
) -> Result<KeySource> {
    let Some(current) = current else {
        return Ok(KeySource::Absent);
    };
    if account(ai)? != account(current)? {
        return Ok(KeySource::Absent);
    }
    Ok(match (&current.key, &current.api_key_file) {
        (KeySource::Config, Some(path)) => KeySource::Stored(KeyPlace::ConfigFile(path.clone())),
        (KeySource::Config, None) => KeySource::Absent,
        (key @ (KeySource::Stored(_) | KeySource::Typed(_) | KeySource::Absent), _) => key.clone(),
    })
}

pub fn unplug(current: Option<&RemoteDeriveConfig>, is_configured: bool) -> Result<()> {
    // Sans cela, l'IA de config.toml reviendrait aussitôt.
    let choice = is_configured.then_some(Choice::Unplugged);
    current.map_or(Ok(()), forget_key)?;
    write_private(&choice_path()?, &choice)
}

/// Reprend l'IA de `config.toml`.
pub fn restore(current: Option<&RemoteDeriveConfig>) -> Result<()> {
    current.map_or(Ok(()), forget_key)?;
    write_private(&choice_path()?, &None::<Choice>)
}

/// La clé à envoyer. `None` si cette IA n'en a pas.
pub fn read_key(ai: &RemoteDeriveConfig) -> Result<Option<Secret>> {
    let path = match &ai.key {
        KeySource::Typed(secret) => return Ok(Some(secret.clone())),
        KeySource::Stored(KeyPlace::Keyring) => return from_keyring(&account(ai)?).map(Some),
        KeySource::Stored(KeyPlace::PrivateFile) => {
            let account = account(ai)?;
            let kept: Option<PrivateKey> = read_private(&key_path()?)?;
            return kept
                .filter(|kept| kept.account == account)
                .map(|kept| Some(kept.secret))
                .ok_or_else(|| missing("no key is kept for this AI".to_string()));
        }
        KeySource::Stored(KeyPlace::ConfigFile(path)) => Some(path),
        KeySource::Config => ai.api_key_file.as_ref(),
        KeySource::Absent => None,
    };
    let Some(path) = path else {
        return match ai.service {
            AiService::Openai | AiService::Anthropic => {
                Err(missing("this AI service needs an API key".to_string()))
            }
            AiService::Ollama | AiService::Compatible => Ok(None),
        };
    };
    let text = fs::read_to_string(path)
        .map_err(|error| missing(format!("reading AI key {}: {error}", path.display())))?;
    Secret::try_from(text)
        .map(Some)
        .map_err(|error| missing(format!("{error:#}")))
}

fn missing(message: String) -> anyhow::Error {
    coded_error(AgentErrorCode::AiKeyMissing, message)
}

/// Une clé ne sert qu'à l'adresse pour laquelle elle a été donnée.
fn account(ai: &RemoteDeriveConfig) -> Result<String> {
    Ok(ai.address()?.to_string())
}

fn store(account: &str, secret: &Secret) -> Result<KeyPlace> {
    let Err(refusal) = into_keyring(account, secret) else {
        return Ok(KeyPlace::Keyring);
    };
    // Un trousseau resté fermé n'est pas un PC sans trousseau : la clé n'ira pas en clair.
    if search_keyring(account)?.is_some() {
        return Err(still_locked());
    }
    eprintln!("pas de trousseau ({refusal:#}) : la clé va dans un fichier privé");
    let kept = PrivateKey {
        account: account.to_string(),
        secret: secret.clone(),
    };
    write_private(&key_path()?, &Some(kept))?;
    Ok(KeyPlace::PrivateFile)
}

fn forget_key(ai: &RemoteDeriveConfig) -> Result<()> {
    match ai.stored_key() {
        Some(KeyPlace::Keyring) => {
            let account = account(ai)?;
            let cleared = keyring("clear", &account)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if let Err(error) = cleared {
                eprintln!("secret-tool ne se lance pas ({error}) : l'ancienne clé reste");
                return Ok(());
            }
            match search_keyring(&account)? {
                Some(found) if is_item(&found) => Err(still_locked()),
                Some(_) => Ok(()),
                None => {
                    eprintln!("le trousseau ne répond plus : l'ancienne clé y reste");
                    Ok(())
                }
            }
        }
        Some(KeyPlace::PrivateFile) => {
            let path = key_path()?;
            let account = account(ai)?;
            // La nouvelle IA a pu y mettre la sienne.
            match read_private::<Option<PrivateKey>>(&path)? {
                Some(kept) if kept.account == account => write_private(&path, &None::<PrivateKey>),
                Some(_) | None => Ok(()),
            }
        }
        Some(KeyPlace::ConfigFile(_)) | None => Ok(()),
    }
}

fn keyring(action: &str, account: &str) -> Command {
    let mut command = Command::new("secret-tool");
    command.arg(action);
    if action == "store" {
        command.arg(format!("--label={LABEL}"));
    }
    command.args(["service", "mnesie", "account", account]);
    // Sans langue réglée, comme dans un service, secret-tool refuse les accents.
    command.env("LC_ALL", "C.UTF-8");
    command
}

/// La clé passe par stdin : elle n'apparaît pas dans les arguments du processus.
fn into_keyring(account: &str, secret: &Secret) -> Result<()> {
    let mut child = keyring("store", account)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("launching secret-tool")?;
    child
        .stdin
        .take()
        .context("opening secret-tool input")?
        .write_all(secret.as_str().as_bytes())
        .context("sending the AI key to the keyring")?;
    if !child.wait().context("waiting for secret-tool")?.success() {
        bail!("the keyring refused the AI key");
    }
    Ok(())
}

/// `search` plutôt que `lookup` : il n'ouvre aucune fenêtre quand le trousseau est verrouillé,
/// et montre alors l'élément sans son secret.
///
/// `None` si aucun trousseau ne répond.
fn search_keyring(account: &str) -> Result<Option<String>> {
    let found = match keyring("search", account)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    {
        Ok(found) => found,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("launching secret-tool"),
    };
    Ok(found
        .status
        .success()
        .then(|| String::from_utf8_lossy(&found.stdout).into_owned()))
}

fn is_item(found: &str) -> bool {
    found.lines().any(|line| line.starts_with("label = "))
}

fn still_locked() -> anyhow::Error {
    coded_error(
        AgentErrorCode::AiKeyringLocked,
        "le trousseau de ce PC est resté fermé : ouvre-le, puis réessaie",
    )
}

fn from_keyring(account: &str) -> Result<Secret> {
    let found = search_keyring(account)?.ok_or_else(|| {
        coded_error(
            AgentErrorCode::AiKeyringLocked,
            "the keyring that holds the AI key does not answer",
        )
    })?;
    if let Some(secret) = found
        .lines()
        .find_map(|line| line.strip_prefix("secret = "))
    {
        return Secret::try_from(secret.to_string());
    }
    if is_item(&found) {
        return Err(coded_error(
            AgentErrorCode::AiKeyringLocked,
            "the keyring that holds the AI key is locked",
        ));
    }
    Err(missing("the keyring holds no key for this AI".to_string()))
}
