//! Configuration de `mnesie` : chargement depuis `~/.config/mnesie/config.toml`,
//! valeurs par défaut si le fichier ou un champ est absent, création automatique du
//! fichier au premier chargement.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::ai::{self, KeyPlace, KeySource};
use crate::inference::{OLLAMA_ADDRESS, is_hosted};
use crate::model;

/// Modèles de Whisper, que Mnésie écrivait dans la configuration avant Parakeet.
const WHISPER_MODELS: [&str; 5] = ["tiny", "base", "small", "medium", "large"];

/// Configuration de `mnesie`, chargée depuis `config.toml` avec application de
/// défauts pour tout champ absent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// Nom du Modèle de transcription.
    #[serde(default = "default_model")]
    pub model: String,
    /// Dossier dans lequel `mnesie` cherche les fichiers de Modèle.
    #[serde(default = "default_models_dir")]
    pub models_dir: PathBuf,
    /// Nombre de threads utilisés par la transcription.
    #[serde(default = "default_threads")]
    pub threads: usize,
    /// Intervalle (en secondes) entre deux Frames extraites à fréquence fixe.
    #[serde(default = "default_frame_interval_secs")]
    pub frame_interval_secs: u32,
    /// Seuil de détection ffmpeg (`0.0`-`1.0`) au-delà duquel un changement de
    /// scène déclenche l'extraction d'une Frame supplémentaire.
    #[serde(default = "default_frame_scene_threshold")]
    pub frame_scene_threshold: f64,
    /// Fenêtre (en secondes) en-deçà de laquelle une Frame de changement de
    /// scène trop proche d'une Frame à intervalle fixe est ignorée.
    #[serde(default = "default_frame_dedup_window_secs")]
    pub frame_dedup_window_secs: u32,
    /// Modèle distant du Provider `mnesie-remote-derive`. Absent par défaut :
    /// aucun contenu ne quitte la machine sans cette section.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_derive: Option<RemoteDeriveConfig>,
    /// Relais des téléphones. Absent par défaut : rien n'est synchronisé.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<RelayConfig>,
}

/// Accès de ce PC au Relais.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelayConfig {
    /// Origine HTTPS du Relais.
    pub url: String,
    /// Fichier qui contient seulement le jeton du laptop.
    pub token_file: PathBuf,
}

/// Service qui fait tourner le modèle choisi par la personne.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AiService {
    Openai,
    Anthropic,
    Ollama,
    /// Tout serveur qui parle le format de chat d'`OpenAI`, comme vLLM ou `LiteLLM`. Un réglage
    /// écrit avant le choix du service désigne un tel serveur.
    #[default]
    Compatible,
}

/// Accès au modèle qui décrit les Sources et lit leurs images.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteDeriveConfig {
    #[serde(default)]
    pub service: AiService,
    /// Racine de l'API, `/v1` compris pour un serveur compatible. `OpenAI` et Anthropic ont
    /// toujours la leur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_url: Option<String>,
    /// Identifiant du modèle.
    pub model: String,
    /// Fichier qui contient seulement la clé d'API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_file: Option<PathBuf>,
    /// Vrai si les fichiers de la personne partent aussi. Faux par défaut : une IA réglée avant
    /// ce choix n'en recevait aucun.
    #[serde(default)]
    pub sends_documents: bool,
    #[serde(skip)]
    pub key: KeySource,
    /// Ollama a dit que ce modèle tourne chez lui.
    #[serde(skip)]
    pub is_hosted: bool,
}

impl RemoteDeriveConfig {
    pub const fn new(
        service: AiService,
        base_url: Option<String>,
        model: String,
        key: KeySource,
    ) -> Self {
        Self {
            service,
            base_url,
            model,
            api_key_file: None,
            sends_documents: false,
            key,
            is_hosted: false,
        }
    }

    pub fn base_url(&self) -> Option<&str> {
        self.base_url.as_deref()
    }

    pub const fn stored_key(&self) -> Option<&KeyPlace> {
        match &self.key {
            KeySource::Stored(place) => Some(place),
            KeySource::Config | KeySource::Typed(_) | KeySource::Absent => None,
        }
    }

    pub fn address(&self) -> Result<Url> {
        let fixed = match self.service {
            AiService::Openai => Some("https://api.openai.com/v1"),
            AiService::Anthropic => Some("https://api.anthropic.com/v1"),
            AiService::Ollama if self.base_url.is_none() => Some(OLLAMA_ADDRESS),
            AiService::Ollama | AiService::Compatible => None,
        };
        let chosen = self.base_url.as_deref();
        // Une clé de ce service ne doit jamais partir ailleurs.
        if fixed.is_some() && chosen.is_some() {
            bail!("remote_derive.base_url only applies to the `ollama` and `compatible` services");
        }
        let address = fixed
            .or(chosen)
            .context("remote_derive.base_url is missing")?;
        Url::parse(address).context("reading remote_derive.base_url")
    }

    /// Machine qui reçoit les contenus, à montrer à la personne.
    pub fn host(&self) -> Result<String> {
        let address = self.address()?;
        let host = address
            .host_str()
            .context("remote_derive.base_url names no machine")?;
        Ok(host.to_string())
    }

    /// Vrai si rien de ce que ce PC fait lire à cette IA n'en sort.
    pub fn is_on_this_pc(&self) -> Result<bool> {
        let is_hosted =
            self.service == AiService::Ollama && (self.is_hosted || is_hosted(&self.model));
        let is_here = match self.address()?.host() {
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            Some(Host::Domain(name)) => name == "localhost",
            None => false,
        };
        Ok(is_here && !is_hosted)
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            model: default_model(),
            models_dir: default_models_dir(),
            threads: default_threads(),
            frame_interval_secs: default_frame_interval_secs(),
            frame_scene_threshold: default_frame_scene_threshold(),
            frame_dedup_window_secs: default_frame_dedup_window_secs(),
            remote_derive: None,
            relay: None,
        }
    }
}

impl Config {
    /// Charge la configuration depuis `~/.config/mnesie/config.toml`.
    ///
    /// Si le fichier est absent, il est créé avec les valeurs par défaut et son
    /// chemin est annoncé sur stdout. Si le fichier existe mais qu'un champ est
    /// absent, la valeur par défaut de ce champ est utilisée.
    ///
    /// # Errors
    ///
    /// Retourne une erreur si le répertoire de configuration ne peut pas être
    /// déterminé, si le fichier existant ne peut pas être lu ou parsé, ou si la
    /// création du fichier par défaut échoue.
    pub fn load() -> Result<Self> {
        let mut config = Self::load_file()?;
        config.remote_derive = ai::chosen(config.remote_derive)?;
        Ok(config)
    }

    /// Le fichier seul, sans ce qui a été choisi dans l'app.
    pub fn load_file() -> Result<Self> {
        Self::load_from_path(&config_file_path()?)
    }

    /// Résout le chemin du fichier de Modèle : `models_dir/ggml-<model>.bin`.
    #[must_use]
    pub fn model_path(&self) -> PathBuf {
        self.models_dir.join(format!("ggml-{}.bin", self.model))
    }

    /// Où ranger le Modèle publié, quel que soit celui de la configuration.
    pub fn published_model_path(&self) -> PathBuf {
        self.models_dir.join(format!("ggml-{}.bin", model::NAME))
    }

    /// Implémentation testable de [`Config::load`], paramétrée par le chemin du
    /// fichier de configuration (évite de dépendre de `~/.config` réel en test).
    fn load_from_path(path: &Path) -> Result<Self> {
        if !path.exists() {
            let config = Self::default();
            config.write_to(path)?;
            println!("Fichier de configuration créé : {}", path.display());
            return Ok(config);
        }

        let content = fs::read_to_string(path)
            .with_context(|| format!("reading configuration file {}", path.display()))?;
        let mut config: Self = toml::from_str(&content)
            .with_context(|| format!("parsing configuration file {}", path.display()))?;
        if WHISPER_MODELS
            .iter()
            .any(|name| config.model.split(['.', '-']).next() == Some(name))
        {
            eprintln!(
                "Le Modèle `{}` de Whisper n'est plus utilisé : {} le remplace. Mets `model = \"{}\"` dans {}.",
                config.model,
                model::NAME,
                model::NAME,
                path.display()
            );
            config.model = default_model();
        }
        Ok(config)
    }

    /// Écrit cette configuration au format TOML à l'emplacement donné, en créant
    /// les répertoires parents si besoin.
    fn write_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("creating configuration directory {}", parent.display())
            })?;
        }
        let serialized =
            toml::to_string_pretty(self).context("serializing configuration to TOML")?;
        fs::write(path, serialized)
            .with_context(|| format!("writing configuration file {}", path.display()))?;
        Ok(())
    }
}

/// Chemin du fichier `config.toml` : `<dirs::config_dir>/mnesie/config.toml`.
pub fn config_file_path() -> Result<PathBuf> {
    let config_dir =
        dirs::config_dir().context("could not determine user configuration directory")?;
    Ok(config_dir.join("mnesie").join("config.toml"))
}

fn default_model() -> String {
    model::NAME.to_string()
}

fn default_models_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("mnesie")
        .join("models")
}

fn default_threads() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
}

const fn default_frame_interval_secs() -> u32 {
    10
}

// Validé empiriquement sur une vraie vidéo Instagram (UI/dashboard, transitions
// "avant/après" par simple changement de couleur d'accent sur un layout par
// ailleurs identique) : à 0.4 (et même 0.3/0.2/0.15), la passe de détection de
// scène ne produisait STRICTEMENT AUCUNE Frame sur toute la vidéo (le score de
// différence globale de ffmpeg est trop insensible à un changement de teinte
// sur fond stable). À 0.05, les 5 transitions détectées correspondaient
// exactement aux vraies coupures du script (0.1 n'en capturait que 2 sur 5).
const fn default_frame_scene_threshold() -> f64 {
    0.05
}

const fn default_frame_dedup_window_secs() -> u32 {
    3
}

// Les lints anti-panic (`unwrap_used`, `expect_used`, `panic`) sont désactivés ici :
// ils protègent le code de production, pas les assertions de test qui doivent
// justement échouer bruyamment.
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::path::PathBuf;

    use super::{
        Config, default_frame_dedup_window_secs, default_frame_interval_secs,
        default_frame_scene_threshold, default_model, default_models_dir, default_threads,
    };

    #[test]
    fn defaults_applied_when_file_absent() {
        let temp = assert_fs::TempDir::new().expect("temporary directory");
        let path = temp.path().join("mnesie").join("config.toml");

        let config = Config::load_from_path(&path).expect("loading should succeed");

        assert_eq!(config.model, default_model());
        assert_eq!(config.models_dir, default_models_dir());
        assert_eq!(config.threads, default_threads());
        assert_eq!(config.frame_interval_secs, default_frame_interval_secs());
        assert!(
            (config.frame_scene_threshold - default_frame_scene_threshold()).abs() < f64::EPSILON
        );
        assert_eq!(
            config.frame_dedup_window_secs,
            default_frame_dedup_window_secs()
        );
    }

    #[test]
    fn creates_file_on_first_load() {
        let temp = assert_fs::TempDir::new().expect("temporary directory");
        let path = temp.path().join("mnesie").join("config.toml");
        assert!(
            !path.exists(),
            "file should not exist before the first load"
        );

        let config = Config::load_from_path(&path).expect("loading should succeed");

        assert!(path.exists(), "file should be created on first load");
        let reloaded = Config::load_from_path(&path).expect("reload should succeed");
        assert_eq!(config, reloaded);
    }

    #[test]
    fn defaults_applied_when_fields_missing() {
        let temp = assert_fs::TempDir::new().expect("temporary directory");
        let path = temp.path().join("mnesie").join("config.toml");
        std::fs::create_dir_all(path.parent().expect("path has a parent"))
            .expect("creating parent directory");
        std::fs::write(&path, "model = \"parakeet-autre\"\nthreads = 4\n")
            .expect("writing partial configuration file");

        let config = Config::load_from_path(&path).expect("loading should succeed");

        assert_eq!(config.model, "parakeet-autre");
        assert_eq!(config.threads, 4);
        assert_eq!(config.models_dir, default_models_dir());
    }

    #[test]
    fn an_old_whisper_model_is_replaced_and_other_settings_are_kept() {
        let temp = assert_fs::TempDir::new().expect("temporary directory");
        let path = temp.path().join("config.toml");
        for name in ["small", "medium.en", "large-v3-turbo-q5_0"] {
            let old = format!("model = \"{name}\"\nlanguage = \"auto\"\nthreads = 4\n");
            std::fs::write(&path, &old).expect("writing old configuration file");

            let config = Config::load_from_path(&path).expect("loading should succeed");

            assert_eq!(config.model, default_model());
            assert_eq!(config.threads, 4);
            assert_eq!(
                std::fs::read_to_string(&path).expect("reading configuration file"),
                old
            );
        }
    }

    #[test]
    fn model_path_is_models_dir_joined_with_ggml_prefixed_name() {
        let config = Config {
            models_dir: PathBuf::from("/tmp/mnesie-models"),
            model: "small".to_string(),
            ..Config::default()
        };

        assert_eq!(
            config.model_path(),
            PathBuf::from("/tmp/mnesie-models/ggml-small.bin")
        );
    }
}
