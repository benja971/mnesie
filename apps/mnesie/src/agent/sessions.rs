//! Sessions des Agents : ce que chaque client MCP a cherché, lu, ajouté et modifié.
//!
//! Le serveur MCP d'une session écrit seul son fichier. Il tient un verrou tant qu'il tourne : une
//! session dont le verrou est libre est finie, même si son processus a été tué.

use std::env;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use fs2::FileExt;
use serde::{Deserialize, Serialize};

use super::additions::agent_name;
use super::{is_not_found, now_secs, read_json, repository_dir, write_json};
use crate::unique_id::unique_id;

/// Sessions gardées sur le PC, les plus récentes.
const KEPT: usize = 100;
/// Une session longue ne garde que ses dernières traces.
const MAX_TRACES: usize = 50;
const MAX_SEARCH_CHARS: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Session {
    id: String,
    /// Nom que le client MCP donne de lui-même.
    assistant: String,
    /// Nom du dossier de travail, sans son chemin.
    folder: Option<String>,
    started_at: u64,
    /// Dernière demande : la fin d'une session dont le processus a été tué.
    seen_at: u64,
    ended_at: Option<u64>,
    searches: Vec<String>,
    records: Vec<Trace>,
}

impl Session {
    fn new(assistant: Option<String>) -> Self {
        let now = now_secs();
        Self {
            id: unique_id(),
            assistant: agent_name(assistant),
            folder: folder(),
            started_at: now,
            seen_at: now,
            ended_at: None,
            searches: Vec::new(),
            records: Vec::new(),
        }
    }

    pub(super) const fn is_open(&self) -> bool {
        self.ended_at.is_none()
    }

    const fn is_empty(&self) -> bool {
        self.searches.is_empty() && self.records.is_empty()
    }

    fn note(&mut self, event: Event) {
        self.seen_at = now_secs();
        match event {
            Event::Searched(words) => {
                let words = words.chars().take(MAX_SEARCH_CHARS).collect::<String>();
                if !self.searches.contains(&words) {
                    self.searches.push(words);
                    keep_latest(&mut self.searches);
                }
            }
            Event::Touched { entry_id, action } => {
                if let Some(known) = self.records.iter_mut().find(|one| one.entry_id == entry_id) {
                    known.action = known.action.max(action);
                } else {
                    self.records.push(Trace { entry_id, action });
                    keep_latest(&mut self.records);
                }
            }
        }
    }
}

fn keep_latest<T>(traces: &mut Vec<T>) {
    traces.drain(..traces.len().saturating_sub(MAX_TRACES));
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Trace {
    entry_id: String,
    action: Action,
}

/// Du plus discret au plus marquant : une Entrée ajoutée puis relue reste ajoutée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Action {
    Read,
    Edited,
    Added,
}

pub(super) enum Event {
    Searched(String),
    Touched { entry_id: String, action: Action },
}

/// La session de ce serveur MCP. Un journal qui échoue le dit, sans gêner l'outil demandé.
#[derive(Default)]
pub(super) struct Journal {
    open: Option<Open>,
}

struct Open {
    session: Session,
    /// Tenu jusqu'à la fin du processus.
    _lock: File,
}

impl Journal {
    /// Sans effet si la session est déjà ouverte.
    pub(super) fn open(&mut self, assistant: Option<String>) {
        if self.open.is_some() {
            return;
        }
        match begin(assistant) {
            Ok(open) => self.open = Some(open),
            Err(error) => eprintln!("session pas notée : {error:#}"),
        }
    }

    pub(super) fn note(&mut self, event: Event) {
        let Some(open) = &mut self.open else {
            return;
        };
        open.session.note(event);
        report(save(&open.session));
    }

    pub(super) fn close(&mut self) {
        let Some(mut open) = self.open.take() else {
            return;
        };
        if open.session.is_empty() {
            report(forget(&open.session.id));
            return;
        }
        open.session.ended_at = Some(now_secs());
        report(save(&open.session).and_then(|()| remove(&lock_path(&open.session.id)?)));
    }
}

fn report(result: Result<()>) {
    if let Err(error) = result {
        eprintln!("session pas notée : {error:#}");
    }
}

fn begin(assistant: Option<String>) -> Result<Open> {
    let directory = directory()?;
    fs::create_dir_all(&directory).with_context(|| format!("creating {}", directory.display()))?;
    report(tidy());
    let session = Session::new(assistant);
    let path = lock_path(&session.id)?;
    let lock = File::create(&path).with_context(|| format!("creating {}", path.display()))?;
    // Avant d'écrire la session : sans verrou, elle serait lue comme finie.
    lock.try_lock_exclusive()
        .with_context(|| format!("locking {}", path.display()))?;
    save(&session)?;
    Ok(Open {
        session,
        _lock: lock,
    })
}

/// Les sessions à montrer, la plus récente d'abord. Une session finie sans rien demander, comme
/// une vérification du client, n'en est pas une.
pub(super) fn list() -> Result<Vec<Session>> {
    Ok(read_all()?
        .into_iter()
        .filter(|session| session.is_open() || !session.is_empty())
        .collect())
}

/// Oublie les sessions vides et les plus anciennes, une fois finies.
fn tidy() -> Result<()> {
    for (rank, session) in read_all()?.into_iter().enumerate() {
        if !session.is_open() && (rank >= KEPT || session.is_empty()) {
            report(forget(&session.id));
        }
    }
    Ok(())
}

fn read_all() -> Result<Vec<Session>> {
    let files = match fs::read_dir(directory()?) {
        Ok(files) => files,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context("listing sessions"),
    };
    let mut sessions = Vec::new();
    for file in files {
        let path = file.context("reading a session entry")?.path();
        if path.extension() != Some(OsStr::new("json")) {
            continue;
        }
        match read(&path) {
            Ok(session) => sessions.push(session),
            // Oubliée par une autre session pendant cette lecture.
            Err(error) if is_not_found(&error) => {}
            Err(error) => eprintln!("session ignorée : {error:#}"),
        }
    }
    sessions.sort_by(|left, right| (right.started_at, &right.id).cmp(&(left.started_at, &left.id)));
    Ok(sessions)
}

fn read(path: &Path) -> Result<Session> {
    let is_open = is_locked(&path.with_extension("lock"))?;
    // Lue après le verrou : fermée entre les deux, elle porte déjà sa date de fin.
    let mut session = read_json::<Session>(path)?;
    if !is_open && session.is_open() {
        session.ended_at = Some(session.seen_at);
    }
    Ok(session)
}

fn is_locked(path: &Path) -> Result<bool> {
    match File::open(path) {
        Ok(lock) => Ok(FileExt::try_lock_shared(&lock).is_err()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("opening {}", path.display())),
    }
}

fn save(session: &Session) -> Result<()> {
    write_json(&path(&session.id)?, session)
}

fn forget(id: &str) -> Result<()> {
    remove(&path(id)?)?;
    remove(&lock_path(id)?)
}

fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).with_context(|| format!("removing {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Claude Code donne le dossier de son projet. Un autre client lance le serveur depuis le sien.
fn folder() -> Option<String> {
    let path = env::var_os("CLAUDE_PROJECT_DIR")
        .map(PathBuf::from)
        .or_else(|| env::current_dir().ok())?;
    if dirs::home_dir().is_some_and(|home| home == path) {
        return None;
    }
    Some(path.file_name()?.to_string_lossy().into_owned())
}

fn directory() -> Result<PathBuf> {
    Ok(repository_dir()?.join("sessions"))
}

fn path(id: &str) -> Result<PathBuf> {
    Ok(directory()?.join(format!("{id}.json")))
}

fn lock_path(id: &str) -> Result<PathBuf> {
    Ok(directory()?.join(format!("{id}.lock")))
}

#[cfg(test)]
mod tests {
    use super::{Action, Event, MAX_TRACES, Session};

    fn touched(entry_id: usize, action: Action) -> Event {
        Event::Touched {
            entry_id: entry_id.to_string(),
            action,
        }
    }

    #[test]
    fn a_long_session_keeps_its_latest_traces() {
        let mut session = Session::new(None);
        for rank in 0..MAX_TRACES {
            session.note(Event::Searched(rank.to_string()));
            session.note(touched(rank, Action::Read));
        }
        assert_eq!(session.searches.first().map(String::as_str), Some("0"));
        session.note(Event::Searched("de trop".to_string()));
        session.note(touched(MAX_TRACES, Action::Read));
        assert_eq!(session.searches.len(), MAX_TRACES);
        assert_eq!(session.searches.first().map(String::as_str), Some("1"));
        assert_eq!(session.records.len(), MAX_TRACES);
    }

    #[test]
    fn a_record_keeps_its_strongest_action() {
        let mut session = Session::new(None);
        for action in [Action::Read, Action::Added, Action::Edited, Action::Read] {
            session.note(touched(1, action));
        }
        let actions = session.records.iter().map(|one| one.action);
        assert_eq!(actions.collect::<Vec<_>>(), [Action::Added]);
    }
}
