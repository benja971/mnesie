//! Ajouts d'un Agent : les notes et les liens qu'il enregistre par le MCP.
//!
//! La marque d'un Ajout vit hors de la Capture, comme une Annotation, et dit quel Agent l'a
//! fait. Le texte d'une note, lui, est une Capture : le corriger en publie une autre.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use super::entries::Reach;
use super::removals::{self, Removals};
use super::sends::{self, SendState};
use super::shared_file::Format;
use super::{
    Manifest, dropped_files, entries, is_not_found, knowledge_source_identity, list_manifests,
    now_secs, read_json, repository_dir, sha256_bytes, structured_error, write_json,
};
use crate::remote_derive::THEMES;

/// L'app et le téléphone ne montrent pas plus long.
const MAX_NOTE_CHARS: usize = 50_000;
const MAX_AGENT_CHARS: usize = 60;
const UNKNOWN_AGENT: &str = "IA";
/// Une note se capture en une seconde environ, sauf derrière d'autres Envois.
const NOTE_WAIT: Duration = Duration::from_secs(10);
/// L'ancienne version reste montrée jusqu'à la nouvelle : une correction attend plus.
const REWRITE_WAIT: Duration = Duration::from_mins(1);
const POLL_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Addition {
    /// Nom que le client MCP donne de lui-même.
    pub(super) agent: String,
    /// Titre et thème d'une note. Ceux d'un lien viennent de sa Fiche.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) theme: Option<String>,
    /// Une correction garde la date de la première version.
    pub(super) added_at: u64,
    /// Entrée de la version d'avant, retirée mais conservée.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    replaces: Option<String>,
}

/// Les Ajouts, par identifiant d'Entrée.
pub(super) struct Additions(HashMap<String, Addition>);

impl Additions {
    pub(super) fn load() -> Result<Self> {
        let directory = match fs::read_dir(directory()?) {
            Ok(directory) => directory,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self(HashMap::new()));
            }
            Err(error) => return Err(error).context("listing Additions"),
        };
        let mut additions = HashMap::new();
        for entry in directory {
            let path = entry.context("reading an Addition entry")?.path();
            if path.extension() != Some(OsStr::new("json")) {
                continue;
            }
            let Some(key) = path.file_stem().and_then(OsStr::to_str) else {
                continue;
            };
            match read_json(&path) {
                Ok(addition) => drop(additions.insert(key.to_string(), addition)),
                // Reprise par la personne pendant cette lecture.
                Err(error) if is_not_found(&error) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(Self(additions))
    }

    pub(super) fn of(&self, manifest: &Manifest) -> Option<&Addition> {
        self.at(&entry_id(manifest), &manifest.source.locator)
    }

    pub(super) fn at(&self, entry_id: &str, locator: &str) -> Option<&Addition> {
        self.0
            .get(entry_id)
            .or_else(|| self.0.get(&link_key(locator)))
    }
}

/// What became of a request to save something.
#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct Saved {
    state: SavedState,
    /// Identifier for `get_record`, once the record exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) capture_id: Option<String>,
    /// L'Entrée ajoutée, pour la session. Inutile à l'Agent.
    #[serde(skip)]
    pub(super) added_entry: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SavedState {
    /// In the library, and found by `search`.
    Saved,
    /// Accepted. It joins the library once it is read, in a few seconds to a few minutes. A
    /// failure shows in the Mnésie app.
    InProgress,
    /// The library already held it: nothing was added.
    AlreadySaved,
}

/// Enregistre un texte écrit par un Agent. Il reste sur ce PC, comme un fichier déposé.
pub(super) fn save_note(
    agent: Option<String>,
    title: &str,
    text: &str,
    theme: Option<String>,
) -> Result<Saved> {
    let title = entries::valid_title(title)?;
    if title.is_empty() {
        return Err(refused("title must not be empty"));
    }
    let text = valid_text(text)?;
    if theme
        .as_deref()
        .is_some_and(|theme| !THEMES.contains(&theme))
    {
        return Err(refused(format!(
            "theme must be one of: {}",
            THEMES.join(", ")
        )));
    }
    let key = note_key(text);
    if let Some(known) = known(&key, None)? {
        return Ok(known);
    }
    let addition = Addition {
        agent: agent_name(agent),
        title: Some(title),
        theme,
        added_at: now_secs(),
        replaces: None,
    };
    publish_note(&key, &addition, text, NOTE_WAIT)
}

/// Un lien donné par un Agent, avant que ce PC le visite.
pub(super) enum Link {
    Known(Saved),
    New(NewLink),
}

pub(super) struct NewLink {
    pub(super) url: String,
    /// Une adresse qui mène n'importe où est d'abord montrée à la personne.
    pub(super) reach: Reach,
}

impl NewLink {
    pub(super) fn entry_id(&self) -> String {
        link_entry_id(&self.url)
    }
}

/// Reconnaît un lien, et dit si la bibliothèque le contient déjà.
pub(super) fn look_up(link: &str) -> Result<Link> {
    let source = entries::shared_source(link).map_err(refused)?;
    let reach = source.reach();
    let url = source.into_url();
    if let Some(known) = known(&link_entry_id(&url), Some(&url))? {
        return Ok(Link::Known(known));
    }
    // La même Source sous une autre adresse.
    if let Some(facts) = entries::saved_post(&url)? {
        return Ok(Link::Known(Saved {
            state: SavedState::AlreadySaved,
            capture_id: Some(facts.capture_id),
            added_entry: None,
        }));
    }
    Ok(Link::New(NewLink { url, reach }))
}

/// Confie un lien au même parcours qu'un partage de la personne.
pub(super) fn save_link(agent: Option<String>, link: &NewLink) -> Result<Saved> {
    let url = &link.url;
    let key = link.entry_id();
    // Un Envoi de la personne déjà en route reste le sien.
    let is_added = sends::active_since(url)?.is_none();
    if is_added {
        let addition = Addition {
            agent: agent_name(agent),
            title: None,
            theme: None,
            added_at: now_secs(),
            replaces: None,
        };
        mark(&key, &addition)?;
        if let Err(error) = sends::start_unclaimed(url) {
            unmark(&key)?;
            return Err(error);
        }
    }
    Ok(Saved {
        state: SavedState::InProgress,
        capture_id: None,
        added_entry: is_added.then_some(key),
    })
}

/// Corrige le texte d'une note écrite par un Agent. Rend la Capture de la nouvelle version ;
/// l'ancienne est retirée, et y revenir la remet.
pub(super) fn rewrite(manifest: &Manifest, text: &str) -> Result<String> {
    let text = valid_text(text)?;
    let previous = entry_id(manifest);
    let additions = Additions::load()?;
    let addition = additions
        .of(manifest)
        .filter(|_| manifest.remote_provenance.is_none())
        .ok_or_else(|| {
            structured_error(
                "text_not_editable",
                "only the text of a note written by an assistant can change: a saved post, page \
                 or document stays as it was. Its title, theme and note can change",
            )
        })?;
    let key = note_key(text);
    if key == previous {
        return Ok(manifest.capture_id.clone());
    }
    let capture_id = if let Some(known) = latest(&key, None)? {
        if !Removals::load()?.has(&known) {
            return Err(structured_error(
                "already_saved",
                format!(
                    "another record already holds this text: {}",
                    known.capture_id
                ),
            ));
        }
        removals::restore(&key)?;
        known.capture_id
    } else {
        let next = Addition {
            replaces: Some(previous.clone()),
            ..addition.clone()
        };
        publish_note(&key, &next, text, REWRITE_WAIT)?
            .capture_id
            .ok_or_else(|| {
                structured_error(
                    "note_in_progress",
                    "the computer is busy: the new text will join the library as a second note, \
                     next to the previous one",
                )
            })?
    };
    entries::copy_annotation(&previous, &key)?;
    removals::remove(&previous)?;
    Ok(capture_id)
}

fn publish_note(key: &str, addition: &Addition, text: &str, wait: Duration) -> Result<Saved> {
    let title = addition.title.as_deref().unwrap_or_default();
    // Un titre a droit à « / » et au point, qui couperaient le nom du fichier.
    let name = Format::Markdown.file_name(&format!("{}.md", title.replace(['/', '\\'], " ")));
    let source = dropped_files::place(&name, text.as_bytes())?;
    mark(key, addition)?;
    if let Err(error) = sends::start_note(&source) {
        unmark(key)?;
        return Err(error);
    }
    let started = Instant::now();
    while started.elapsed() < wait {
        if let Some(send) = sends::list()?
            .into_iter()
            .find(|send| send.source == source)
        {
            match send.state {
                SendState::Done => {
                    return Ok(Saved {
                        state: SavedState::Saved,
                        capture_id: send.capture_id,
                        added_entry: Some(key.to_string()),
                    });
                }
                SendState::Failed => {
                    unmark(key)?;
                    let reason = send
                        .error
                        .map_or_else(|| "the capture failed".to_string(), |error| error.message);
                    return Err(structured_error("note_not_saved", reason));
                }
                SendState::Queued | SendState::Capturing | SendState::Describing => {}
            }
        }
        thread::sleep(POLL_INTERVAL);
    }
    Ok(Saved {
        state: SavedState::InProgress,
        capture_id: None,
        added_entry: Some(key.to_string()),
    })
}

/// La personne enregistre elle-même ce lien : il n'est plus un Ajout, ni retiré.
pub(super) fn claim_link(url: &str) -> Result<()> {
    if let Some(manifest) = latest(&link_entry_id(url), Some(url))? {
        claim(&entry_id(&manifest))?;
    }
    claim(&link_entry_id(url))
}

/// La personne enregistre elle-même ce fichier.
pub(super) fn claim_file(path: &str) -> Result<()> {
    let content = fs::read(path).with_context(|| format!("reading {path}"))?;
    claim(&entries::entry_id_for_content(&sha256_bytes(&content)))
}

fn claim(key: &str) -> Result<()> {
    match unmark(key) {
        // L'Index garde le titre et le thème que l'Ajout donnait.
        Ok(()) => removals::refresh_index(),
        Err(error) if is_not_found(&error) => {}
        Err(error) => return Err(error),
    }
    removals::restore(key)
}

/// Ce que la bibliothèque a déjà pour cette clé. Une Entrée retirée ne revient pas par un Agent.
fn known(key: &str, url: Option<&str>) -> Result<Option<Saved>> {
    let Some(manifest) = latest(key, url)? else {
        return Ok(None);
    };
    if Removals::load()?.has(&manifest) {
        return Err(structured_error(
            "removed_by_user",
            "the user removed this from the library: only they can add it again, in the app",
        ));
    }
    Ok(Some(Saved {
        state: SavedState::AlreadySaved,
        capture_id: Some(manifest.capture_id),
        added_entry: None,
    }))
}

/// La dernière Capture d'une Entrée, ou d'une adresse.
fn latest(key: &str, url: Option<&str>) -> Result<Option<Manifest>> {
    Ok(list_manifests()?
        .into_iter()
        .filter(|manifest| {
            entry_id(manifest) == key
                || url.is_some_and(|url| entries::is_same_address(&manifest.source.locator, url))
        })
        .max_by_key(|manifest| manifest.published_at))
}

fn valid_text(text: &str) -> Result<&str> {
    let text = text.trim();
    if text.is_empty() {
        return Err(refused("text must not be empty"));
    }
    if text.chars().count() > MAX_NOTE_CHARS {
        return Err(refused(format!(
            "text must not exceed {MAX_NOTE_CHARS} characters: save a summary, or several notes"
        )));
    }
    Ok(text)
}

pub(super) fn agent_name(agent: Option<String>) -> String {
    agent
        .map(|agent| {
            agent
                .chars()
                .filter(|character| !character.is_control())
                .take(MAX_AGENT_CHARS)
                .collect::<String>()
        })
        .filter(|agent| !agent.trim().is_empty())
        .unwrap_or_else(|| UNKNOWN_AGENT.to_string())
}

fn mark(key: &str, addition: &Addition) -> Result<()> {
    let directory = directory()?;
    fs::create_dir_all(&directory).with_context(|| format!("creating {}", directory.display()))?;
    write_json(&path(key)?, addition)
}

fn unmark(key: &str) -> Result<()> {
    let path = path(key)?;
    fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))
}

fn entry_id(manifest: &Manifest) -> String {
    entries::entry_id(&knowledge_source_identity(manifest))
}

fn note_key(text: &str) -> String {
    entries::entry_id_for_content(&sha256_bytes(text.as_bytes()))
}

/// L'Entrée d'un lien `LinkedIn` ne se connaît qu'après sa Capture : son adresse la remplace.
fn link_entry_id(url: &str) -> String {
    entries::entry_id_for_url(url).unwrap_or_else(|| link_key(url))
}

fn link_key(url: &str) -> String {
    entries::entry_id(&format!("link:{url}"))
}

fn refused(message: impl Into<String>) -> anyhow::Error {
    structured_error("invalid_addition", message)
}

fn directory() -> Result<PathBuf> {
    Ok(repository_dir()?.join("additions"))
}

fn path(key: &str) -> Result<PathBuf> {
    entries::validate_entry_id(key)?;
    Ok(directory()?.join(format!("{key}.json")))
}
