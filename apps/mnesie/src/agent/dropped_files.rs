//! Fichiers déposés dans la fenêtre du PC. `mnesie-desktop` en pose une copie dans un dossier
//! privé et ne donne que l'identifiant du dépôt : une page web, ou un autre compte de ce PC,
//! ne peut donc pas faire lire un fichier de son choix.

use std::fs::{self, DirBuilder};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use super::additions;
use super::shared_file::{self, Format};
use super::{JobOperation, entries, is_terminal, sends, sha256_bytes, unique_id};

const UNREADABLE_TYPE: &str = "Mnésie lit les PDF, le Markdown et le texte, pas ce fichier.";
/// Le temps qu'un dépôt copié soit confié à `knowledge batch`.
const SETTLING: Duration = Duration::from_hours(1);

#[derive(Debug, Serialize)]
pub(super) struct DroppedFile {
    name: String,
    #[serde(flatten)]
    outcome: Outcome,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Outcome {
    /// Confié à une Capture : la suite se lit dans les Envois.
    Added,
    /// Ce contenu a déjà son Entrée.
    Known { entry_id: String },
    /// Raison à montrer à la personne.
    Refused { reason: String },
}

struct Accepted {
    path: String,
    entry_id: String,
}

/// Ajoute les fichiers d'un dépôt, dans leur ordre.
pub(super) fn add(drop_id: &str) -> Result<Vec<DroppedFile>> {
    if !shared_file::is_valid_id(drop_id) {
        bail!("ce dépôt n'existe pas");
    }
    let directory = root()?.join(drop_id);
    let paths = dropped(&directory)?;
    let library = entries::entries()?
        .into_iter()
        .map(|entry| entry.id)
        .collect::<Vec<_>>();
    let mut files = Vec::new();
    let mut accepted = Vec::<Accepted>::new();
    for path in paths {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let outcome = match accept(&path, &name) {
            Ok(Ok(file)) if library.contains(&file.entry_id) => {
                fs::remove_file(&file.path).context("removing a known file")?;
                Outcome::Known {
                    entry_id: file.entry_id,
                }
            }
            // Deux copies d'un même contenu ne font qu'une Entrée.
            Ok(Ok(file)) => {
                if accepted.iter().all(|other| other.entry_id != file.entry_id) {
                    accepted.push(file);
                }
                Outcome::Added
            }
            Ok(Err(reason)) => Outcome::Refused {
                reason: reason.to_string(),
            },
            Err(error) => {
                eprintln!("Fichier déposé illisible, {name} : {error:#}");
                Outcome::Refused {
                    reason: "Ce fichier n'a pas pu être lu.".to_string(),
                }
            }
        };
        files.push(DroppedFile { name, outcome });
    }
    let paths = accepted
        .into_iter()
        .map(|file| file.path)
        .collect::<Vec<_>>();
    if paths.is_empty() {
        shared_file::remove_directory(&directory)?;
    } else {
        for path in &paths {
            additions::claim_file(path)?;
        }
        sends::start_files(&paths)?;
    }
    Ok(files)
}

/// Un sous-dossier numéroté par fichier : deux fichiers déposés peuvent porter le même nom.
fn dropped(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut ranks = Vec::new();
    for entry in fs::read_dir(directory).context("listing a drop")? {
        let path = entry.context("reading a drop entry")?.path();
        let rank = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.parse::<usize>().ok());
        if let Some(rank) = rank {
            ranks.push((rank, path));
        }
    }
    ranks.sort_unstable();
    let mut files = Vec::new();
    for (_, rank) in ranks {
        for entry in fs::read_dir(&rank).context("listing a dropped file")? {
            files.push(entry.context("reading a dropped file entry")?.path());
        }
    }
    Ok(files)
}

fn accept(path: &Path, name: &str) -> Result<std::result::Result<Accepted, &'static str>> {
    let Some(format) = Format::from_name(name) else {
        return Ok(Err(UNREADABLE_TYPE));
    };
    let metadata = fs::symlink_metadata(path).context("checking a dropped file")?;
    if !metadata.is_file() {
        return Ok(Err(UNREADABLE_TYPE));
    }
    if let Some(reason) = shared_file::size_refusal(metadata.len()) {
        return Ok(Err(reason));
    }
    let content = match format.readable(fs::read(path).context("reading a dropped file")?) {
        Ok(content) => content,
        Err(reason) => return Ok(Err(reason)),
    };
    let directory = path.parent().context("resolving a dropped file")?;
    fs::remove_file(path).context("replacing a dropped file")?;
    Ok(Ok(Accepted {
        path: shared_file::publish(directory, &format.file_name(name), &content)?,
        entry_id: entries::entry_id_for_content(&sha256_bytes(&content)),
    }))
}

/// Pose un texte écrit ici comme un dépôt d'un seul fichier, et rend son chemin.
pub(super) fn place(name: &str, content: &[u8]) -> Result<String> {
    let directory = root()?.join(unique_id()).join("0");
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&directory)
        .with_context(|| format!("creating {}", directory.display()))?;
    shared_file::publish(&directory, name, content)
}

/// Efface les dépôts dont les Captures sont finies : elles gardent leur propre copie.
pub(super) fn remove_finished() -> Result<()> {
    let root = root()?;
    let drops = match fs::read_dir(&root) {
        Ok(drops) => drops,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).context("listing drops"),
    };
    let active = sends::jobs()?
        .into_iter()
        .filter(|job| !is_terminal(&job.state))
        .flat_map(|job| {
            if let JobOperation::KnowledgeBatch { sources, .. } = job.operation {
                sources
            } else {
                vec![job.source]
            }
        })
        .collect::<Vec<_>>();
    for entry in drops {
        let entry = entry.context("reading a drop")?;
        let path = entry.path();
        let is_settled = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age >= SETTLING));
        if is_settled
            && !active
                .iter()
                .any(|source| Path::new(source).starts_with(&path))
        {
            shared_file::remove_directory(&path)?;
        }
    }
    Ok(())
}

/// `mnesie-desktop` écrit dans ce même dossier : voir `apps/desktop/src/files.rs`.
fn root() -> Result<PathBuf> {
    Ok(dirs::data_dir()
        .context("resolving data directory")?
        .join("mnesie")
        .join("drops"))
}
