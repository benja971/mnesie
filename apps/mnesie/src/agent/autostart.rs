//! Ce que le bureau lance à l'ouverture de session : des entrées dans `autostart`, que lisent
//! tous les bureaux courants.

use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::background;
use crate::binary::binary_exists_in;

const WINDOW: &str = "dev.niddam.mnesie.desktop";
const WINDOW_COMMAND: &str = "mnesie-desktop";

/// Si la fenêtre s'ouvre avec la session. `None` si elle n'est pas installée sur ce PC.
pub(super) fn opens_window() -> Result<Option<bool>> {
    if window_command().is_none() {
        return Ok(None);
    }
    let path = path(WINDOW)?;
    match fs::read_to_string(&path) {
        Ok(entry) => Ok(Some(is_active(&entry))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Some(false)),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

pub(super) fn open_window(wanted: bool) -> Result<()> {
    if !wanted {
        return remove(WINDOW);
    }
    let command = window_command().context("la fenêtre de Mnésie n'est pas installée sur ce PC")?;
    write(
        WINDOW,
        &format!(
            "[Desktop Entry]\nType=Application\nName=Mnésie\n\
             Comment=Ouvre la bibliothèque avec la session\nIcon=dev.niddam.mnesie\n\
             Exec=\"{}\"\n",
            command.display()
        ),
    )
}

pub(super) fn write(name: &str, entry: &str) -> Result<()> {
    let path = path(name)?;
    fs::create_dir_all(path.parent().context("resolving autostart directory")?)
        .context("creating autostart directory")?;
    fs::write(&path, entry).with_context(|| format!("writing {}", path.display()))
}

pub(super) fn exists(name: &str) -> Result<bool> {
    let path = path(name)?;
    path.try_exists()
        .with_context(|| format!("checking {}", path.display()))
}

pub(super) fn remove(name: &str) -> Result<()> {
    let path = path(name)?;
    match fs::remove_file(&path) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("removing {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Les réglages du bureau coupent une entrée sans l'effacer.
fn is_active(entry: &str) -> bool {
    !entry.lines().any(|line| {
        line.split_once('=').is_some_and(|(key, value)| {
            matches!(
                (key.trim(), value.trim()),
                ("Hidden", "true") | ("X-GNOME-Autostart-enabled", "false")
            )
        })
    })
}

/// Un chemin complet : à l'ouverture de session, le `PATH` est souvent plus court.
fn window_command() -> Option<PathBuf> {
    if background::appimage().is_some() {
        return background::command().ok();
    }
    let own = dirs::home_dir().map(|home| home.join(".local/bin"));
    let path = env::var_os("PATH").unwrap_or_default();
    own.into_iter()
        .chain(env::split_paths(&path))
        .find(|directory| holds_window(directory))
        .map(|directory| directory.join(WINDOW_COMMAND))
}

fn holds_window(directory: &Path) -> bool {
    directory.is_absolute() && binary_exists_in(WINDOW_COMMAND, directory.as_os_str())
}

fn path(name: &str) -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .context("resolving configuration directory")?
        .join("autostart")
        .join(name))
}

#[cfg(test)]
mod tests {
    use super::is_active;

    #[test]
    fn an_entry_turned_off_by_the_desktop_is_inactive() {
        let entry = "[Desktop Entry]\nExec=\"/home/a/.local/bin/mnesie\"\n";
        assert!(is_active(entry), "a plain entry runs");
        for line in ["Hidden=true", "X-GNOME-Autostart-enabled=false"] {
            assert!(!is_active(&format!("{entry}{line}\n")), "{line}");
        }
        for line in ["Hidden=false", "X-GNOME-Autostart-enabled=true"] {
            assert!(is_active(&format!("{entry}{line}\n")), "{line}");
        }
    }
}
