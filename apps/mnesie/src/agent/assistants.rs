//! Agents à brancher sur le serveur MCP de ce PC. Chacun garde la main sur sa configuration : Mnésie
//! la lit pour savoir s'il est branché, et passe par sa commande pour la changer.

use std::env;
use std::fs;
use std::io::{self, ErrorKind, Read};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use serde::Serialize;
use serde_json::Value;

use super::background;
use super::sessions::{self, Session};
use crate::binary::binary_exists_in;

const SERVER: &str = "mnesie";
const COMMAND_LIMIT: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const MESSAGE_WAIT: Duration = Duration::from_secs(1);
/// Assez pour une phrase d'erreur.
const MAX_MESSAGE_BYTES: u64 = 4_000;
/// Où s'installent ces commandes, hors du `PATH` court d'une ouverture de session.
const USER_DIRECTORIES: [&str; 4] = [
    ".local/bin",
    ".nix-profile/bin",
    ".bun/bin",
    ".npm-global/bin",
];
/// Un chemin du magasin de Nix change à chaque mise à jour.
const NIX_STORE: &str = "/nix/store";

/// Ce que l'app montre des Agents.
#[derive(Serialize)]
pub(super) struct Overview {
    pub(super) known: Vec<Known>,
    pub(super) sessions: Vec<Session>,
}

#[derive(Serialize)]
pub(super) struct Known {
    id: &'static str,
    name: &'static str,
    is_installed: bool,
    pub(super) is_connected: bool,
}

#[derive(Clone, Copy)]
enum Assistant {
    ClaudeCode,
    Codex,
}

impl Assistant {
    const ALL: [Self; 2] = [Self::ClaudeCode, Self::Codex];

    /// Aussi le nom de sa commande.
    const fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    /// Pour tous les projets, et pas seulement le dossier d'où part la commande.
    const fn scope(self) -> &'static [&'static str] {
        match self {
            Self::ClaudeCode => &["--scope", "user"],
            Self::Codex => &[],
        }
    }

    fn is_connected(self) -> Result<bool> {
        let (path, servers) = match self {
            Self::ClaudeCode => (
                own_file("CLAUDE_CONFIG_DIR", "", ".claude.json")?,
                "mcpServers",
            ),
            Self::Codex => (
                own_file("CODEX_HOME", ".codex", "config.toml")?,
                "mcp_servers",
            ),
        };
        let content = match fs::read_to_string(&path) {
            Ok(content) => content,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
            Err(error) => {
                return Err(error).with_context(|| format!("reading {}", path.display()));
            }
        };
        let content = match self {
            Self::ClaudeCode => serde_json::from_str::<Value>(&content).map_err(Into::into),
            Self::Codex => toml::from_str::<Value>(&content).map_err(anyhow::Error::from),
        }
        .with_context(|| format!("parsing {}", path.display()))?;
        let server = content.get(servers).and_then(|servers| servers.get(SERVER));
        Ok(server.is_some_and(|server| server.get("enabled") != Some(&Value::Bool(false))))
    }

    fn run(self, arguments: &[&str]) -> Result<()> {
        let directories = directories();
        let path = env::join_paths(&directories).context("preparing the PATH")?;
        let program = find(self.id(), &directories)
            .with_context(|| format!("{} n'est pas installé sur ce PC", self.name()))?;
        let mut child = Command::new(program)
            .args(arguments)
            .env("PATH", path)
            .current_dir(home()?)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .with_context(|| format!("launching {}", self.id()))?;
        let message = first_words(child.stderr.take());
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().context("waiting for the assistant")? {
                break status;
            }
            if started.elapsed() >= COMMAND_LIMIT {
                stop(&mut child)?;
                bail!("{} ne répond pas", self.name());
            }
            thread::sleep(POLL_INTERVAL);
        };
        if status.success() {
            return Ok(());
        }
        // Un processus qu'elle a laissé derrière elle peut garder cette sortie ouverte.
        let message = message.recv_timeout(MESSAGE_WAIT).unwrap_or_default();
        let message = String::from_utf8_lossy(&message);
        bail!("{} a refusé : {}", self.name(), message.trim())
    }
}

/// Lit les erreurs pendant que la commande tourne : une sortie pleine la bloquerait.
fn first_words(errors: Option<ChildStderr>) -> Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    if let Some(mut errors) = errors {
        thread::spawn(move || {
            let mut message = Vec::new();
            let read = errors
                .by_ref()
                .take(MAX_MESSAGE_BYTES)
                .read_to_end(&mut message);
            // Personne n'attend plus ce message si la commande a réussi.
            drop(sender.send(message));
            if let Err(error) = read.and_then(|_| io::copy(&mut errors, &mut io::sink())) {
                eprintln!("erreurs de l'assistant illisibles : {error}");
            }
        });
    }
    receiver
}

fn stop(child: &mut Child) -> Result<()> {
    let pid = i32::try_from(child.id()).context("converting the assistant's process id")?;
    killpg(Pid::from_raw(pid), Signal::SIGKILL).context("stopping the assistant")?;
    child.wait().context("reaping the assistant")?;
    Ok(())
}

pub(super) fn overview() -> Result<Overview> {
    let directories = directories();
    Ok(Overview {
        known: Assistant::ALL
            .into_iter()
            .map(|assistant| Known {
                id: assistant.id(),
                name: assistant.name(),
                is_installed: find(assistant.id(), &directories).is_some(),
                // Une configuration illisible n'empêche pas de montrer les sessions.
                is_connected: assistant.is_connected().unwrap_or_else(|error| {
                    eprintln!("configuration de {} : {error:#}", assistant.name());
                    false
                }),
            })
            .collect(),
        sessions: sessions::list()?,
    })
}

pub(super) fn connect(id: &str) -> Result<()> {
    let assistant = named(id)?;
    if assistant.is_connected()? {
        return Ok(());
    }
    let command = own_command()?;
    let command = command
        .to_str()
        .context("the path of mnesie is not UTF-8")?;
    let arguments = [
        &["mcp", "add"],
        assistant.scope(),
        &[SERVER, "--", command, "mcp"],
    ]
    .concat();
    assistant.run(&arguments)
}

pub(super) fn disconnect(id: &str) -> Result<()> {
    let assistant = named(id)?;
    if !assistant.is_connected()? {
        return Ok(());
    }
    assistant.run(&[&["mcp", "remove"], assistant.scope(), &[SERVER]].concat())
}

fn named(id: &str) -> Result<Assistant> {
    Assistant::ALL
        .into_iter()
        .find(|assistant| assistant.id() == id)
        .with_context(|| format!("unknown assistant: {id}"))
}

/// Ce que l'Agent lancera. Un chemin complet, qui reste bon après une mise à jour.
fn own_command() -> Result<PathBuf> {
    if background::appimage().is_some() {
        return background::command();
    }
    let lasting = directories()
        .into_iter()
        .filter(|directory| !directory.starts_with(NIX_STORE))
        .collect::<Vec<_>>();
    find(SERVER, &lasting).map_or_else(background::command, Ok)
}

fn directories() -> Vec<PathBuf> {
    let home = dirs::home_dir();
    let own = USER_DIRECTORIES
        .iter()
        .filter_map(|directory| Some(home.as_ref()?.join(directory)));
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|directory| directory.is_absolute())
        .chain(own)
        .collect()
}

fn find(program: &str, directories: &[PathBuf]) -> Option<PathBuf> {
    directories
        .iter()
        .find(|directory| binary_exists_in(program, directory.as_os_str()))
        .map(|directory| directory.join(program))
}

/// Un fichier de l'Agent, dans le dossier que `variable` déplace.
fn own_file(variable: &str, directory: &str, name: &str) -> Result<PathBuf> {
    let directory = match env::var_os(variable) {
        Some(moved) => PathBuf::from(moved),
        None => home()?.join(directory),
    };
    Ok(Path::new(&directory).join(name))
}

fn home() -> Result<PathBuf> {
    dirs::home_dir().context("resolving home directory")
}
