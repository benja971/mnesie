//! La synchronisation, gardée active même quand la fenêtre est fermée.
//!
//! Une installation par Nix garde la main sur ses services : seule l'`AppImage` se lance à
//! l'ouverture de session et relance une synchronisation arrêtée.

use std::env;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};

use super::{autostart, sync};
use crate::relay;

const SYNC: &str = "dev.niddam.mnesie.sync.desktop";
const SESSION_START_MARKER: &str = "mnesie/sync-autostart";
const CHECK_INTERVAL: Duration = Duration::from_secs(30);

/// Lance la synchronisation maintenant, puis à chaque ouverture de session.
pub(super) fn enable() -> Result<()> {
    if appimage().is_some() {
        start_with_session()?;
    }
    start()
}

fn start_with_session() -> Result<()> {
    autostart::write(
        SYNC,
        &format!(
            "[Desktop Entry]\nType=Application\nName=Mnésie, synchronisation\n\
             Comment=Envoie les fiches aux appareils reliés\nIcon=dev.niddam.mnesie\n\
             Exec=\"{}\" sync --background\n",
            command()?.display()
        ),
    )?;
    remember_session_start()
}

/// Une bibliothèque restaurée arrive avec ses appareils, sans l'entrée de démarrage. Si ce PC
/// en a déjà eu une, son absence est un choix.
fn restore_session_start() -> Result<()> {
    let marker = session_start_marker()?;
    let is_known = marker
        .try_exists()
        .with_context(|| format!("checking {}", marker.display()))?;
    if is_known || relay::phones()?.is_empty() {
        return Ok(());
    }
    if autostart::exists(SYNC)? {
        return remember_session_start();
    }
    start_with_session()
}

fn remember_session_start() -> Result<()> {
    let marker = session_start_marker()?;
    fs::create_dir_all(marker.parent().context("resolving state directory")?)
        .context("creating state directory")?;
    fs::write(&marker, "").with_context(|| format!("writing {}", marker.display()))
}

/// Hors de la bibliothèque : une sauvegarde ne doit pas l'emporter sur un autre PC.
/// `packaging/appimage/AppRun` l'efface à la désinstallation.
fn session_start_marker() -> Result<PathBuf> {
    Ok(dirs::state_dir()
        .context("resolving state directory")?
        .join(SESSION_START_MARKER))
}

/// La synchronisation en cours s'arrête seule, sans appareil et ses Envois finis.
pub(super) fn disable() -> Result<()> {
    autostart::remove(SYNC)?;
    let marker = session_start_marker()?;
    match fs::remove_file(&marker) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("removing {}", marker.display()))
        }
        _ => Ok(()),
    }
}

/// Relance la synchronisation de l'`AppImage` si elle s'est arrêtée.
pub(super) fn keep_syncing() {
    if appimage().is_none() {
        return;
    }
    if let Err(error) = restore_session_start() {
        eprintln!("synchronisation à l'ouverture de session : {error:#}");
    }
    loop {
        let result =
            relay::phones().and_then(|phones| if phones.is_empty() { Ok(()) } else { start() });
        if let Err(error) = result {
            eprintln!("synchronisation en arrière-plan : {error:#}");
        }
        thread::sleep(CHECK_INTERVAL);
    }
}

pub(super) fn start() -> Result<()> {
    if sync::lock(&relay::directory()?)?.is_none() {
        return Ok(());
    }
    let mut child = Command::new(command()?)
        .args(["sync", "--background"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Fermer la fenêtre ou son terminal ne l'arrête pas.
        .process_group(0)
        .spawn()
        .context("launching mnesie sync")?;
    thread::spawn(move || child.wait());
    Ok(())
}

/// Le fichier de l'`AppImage`, avec ce qui change quand une mise à jour le remplace.
#[derive(PartialEq, Eq)]
pub(super) struct Installed {
    path: PathBuf,
    inode: (u64, u64),
}

/// `None` hors d'une `AppImage`, ou si son fichier a disparu.
pub(super) fn installed_file() -> Option<Installed> {
    let path = appimage()?;
    let metadata = fs::metadata(&path).ok()?;
    Some(Installed {
        path,
        inode: (metadata.dev(), metadata.ino()),
    })
}

/// Une désinstallation peut tomber pendant le démarrage, avant la première lecture.
pub(super) fn is_uninstalled() -> bool {
    appimage().is_some_and(|path| !path.exists())
}

/// Continue avec la nouvelle version, ou s'arrête si Mnésie a été désinstallée.
pub(super) fn follow_update(current: Option<&Installed>) -> Result<()> {
    let Some(current) = current else {
        return Ok(());
    };
    Err(Command::new(&current.path)
        .args(["sync", "--background"])
        .exec())
    .context("launching the new version")
}

pub(super) fn appimage() -> Option<PathBuf> {
    env::var_os("APPIMAGE").map(PathBuf::from)
}

/// La commande installée reste en place, contrairement à un fichier téléchargé.
pub(super) fn command() -> Result<PathBuf> {
    let Some(appimage) = appimage() else {
        return env::current_exe().context("resolving current executable");
    };
    let installed = dirs::home_dir().map(|home| home.join(".local/bin/mnesie"));
    Ok(installed.filter(|path| path.exists()).unwrap_or(appimage))
}
