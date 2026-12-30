//! Fichiers partagés depuis un appareil : reçus en morceaux, puis réunis et vérifiés
//! avant leur Capture. Rien d'autre que ce module n'écrit dans leur dossier.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use super::{sha256_bytes, unique_id};
use crate::relay;

const MAX_PART_BYTES: usize = 1024 * 1024;
const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_PARTS: usize = 64;
const EMPTY: &str = "Ce fichier est vide.";
const TOO_LARGE: &str = "Ce fichier dépasse 50 Mo.";
const MAX_ID_CHARS: usize = 64;
const MAX_STEM_CHARS: usize = 80;
/// Au-delà, un envoi incomplet ne se terminera plus.
pub(super) const MAX_AGE: Duration = Duration::from_hours(24 * 30);

/// Ce qu'annonce un appareil. Son contenu arrive à part, avant ou après.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct SharedFile {
    pub(super) name: String,
    mime: String,
    size: u64,
    sha256: String,
    parts: usize,
    /// Fichier réuni et vérifié, prêt pour sa Capture.
    #[serde(default)]
    pub(super) path: Option<String>,
}

/// Un nouveau type de fichier s'ajoute ici, si la Capture locale sait le lire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Pdf,
    Markdown,
    Text,
}

impl Format {
    fn from_mime(mime: &str) -> Option<Self> {
        match mime {
            "application/pdf" => Some(Self::Pdf),
            "text/markdown" => Some(Self::Markdown),
            "text/plain" => Some(Self::Text),
            _ => None,
        }
    }

    pub(super) fn from_name(name: &str) -> Option<Self> {
        let extension = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "pdf" => Some(Self::Pdf),
            "md" | "markdown" => Some(Self::Markdown),
            "txt" => Some(Self::Text),
            _ => None,
        }
    }

    const fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Markdown => "md",
            Self::Text => "txt",
        }
    }

    /// Contenu prêt pour sa Capture, ou la raison de le refuser.
    pub(super) fn readable(self, content: Vec<u8>) -> std::result::Result<Vec<u8>, &'static str> {
        match self {
            Self::Pdf if content.starts_with(b"%PDF-") => Ok(content),
            Self::Pdf => Err("Ce fichier n'est pas un PDF lisible."),
            Self::Markdown | Self::Text => Ok(utf8(content)),
        }
    }

    /// Nom sans danger pour un fichier de ce type.
    pub(super) fn file_name(self, name: &str) -> String {
        format!("{}.{}", stem(name), self.extension())
    }
}

pub(super) enum Assembly {
    /// Il manque des morceaux.
    Incomplete,
    Ready(String),
    /// Raison à montrer à la personne.
    Refused(&'static str),
}

impl SharedFile {
    /// Raison de refuser ce fichier sans attendre son contenu.
    pub(super) fn refusal(&self) -> Option<&'static str> {
        if Format::from_mime(&self.mime).is_none() {
            return Some("Mnésie garde les liens, les PDF et les textes, pas ce type de fichier.");
        }
        if self.parts == 0 {
            return Some(EMPTY);
        }
        if self.parts > MAX_PARTS {
            return Some(TOO_LARGE);
        }
        size_refusal(self.size)
    }

    /// Réunit les morceaux s'ils sont tous là.
    pub(super) fn assemble(&self, share_id: &str) -> Result<Assembly> {
        let Some(format) = Format::from_mime(&self.mime) else {
            return Ok(Assembly::Incomplete);
        };
        let directory = directory(share_id)?;
        let mut content = Vec::new();
        for index in 0..self.parts {
            match fs::read(part_path(&directory, index)) {
                Ok(part) => content.extend(part),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Ok(Assembly::Incomplete);
                }
                Err(error) => return Err(error).context("reading a shared file part"),
            }
        }
        if u64::try_from(content.len()).ok() != Some(self.size)
            || sha256_bytes(&content) != self.sha256.to_ascii_lowercase()
        {
            return Ok(Assembly::Refused(
                "Ce fichier est arrivé abîmé. Partage-le de nouveau.",
            ));
        }
        let content = match format.readable(content) {
            Ok(content) => content,
            Err(reason) => return Ok(Assembly::Refused(reason)),
        };
        publish(&directory, &format.file_name(&self.name), &content).map(Assembly::Ready)
    }
}

pub(super) fn size_refusal(size: u64) -> Option<&'static str> {
    if size == 0 {
        return Some(EMPTY);
    }
    (size > MAX_FILE_BYTES).then_some(TOO_LARGE)
}

/// Écrit un fichier vérifié et rend le chemin à donner à sa Capture.
pub(super) fn publish(directory: &Path, name: &str, content: &[u8]) -> Result<String> {
    let path = directory.join(name);
    write(&path, content)?;
    path.canonicalize()
        .context("resolving a shared file")?
        .into_os_string()
        .into_string()
        .map_err(|_| anyhow::anyhow!("shared file path is not UTF-8"))
}

/// Garde un morceau sur le disque, avant son accusé de réception. Rend `false` pour
/// un morceau invalide, qu'il serait inutile de relire.
pub(super) fn keep_part(share_id: &str, index: usize, data: &str) -> Result<bool> {
    let Ok(part) = STANDARD.decode(data) else {
        return Ok(false);
    };
    if index >= MAX_PARTS || part.len() > MAX_PART_BYTES || !is_valid_id(share_id) {
        return Ok(false);
    }
    let directory = directory(share_id)?;
    fs::create_dir_all(&directory).with_context(|| format!("creating {}", directory.display()))?;
    write(&part_path(&directory, index), &part)?;
    Ok(true)
}

pub(super) fn is_valid_id(share_id: &str) -> bool {
    (1..=MAX_ID_CHARS).contains(&share_id.len())
        && share_id
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-')
}

/// Efface le contenu reçu : la Capture en garde sa propre copie.
pub(super) fn remove(share_id: &str) -> Result<()> {
    remove_directory(&directory(share_id)?)
}

/// Efface les morceaux dont l'annonce n'est jamais venue.
pub(super) fn remove_stale() -> Result<()> {
    let root = root()?;
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).context("listing shared files"),
    };
    for entry in entries {
        let entry = entry.context("reading shared file entry")?;
        let is_stale = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age >= MAX_AGE));
        if is_stale {
            remove_directory(&entry.path())?;
        }
    }
    Ok(())
}

pub(super) fn remove_directory(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).with_context(|| format!("removing {}", path.display()))
        }
        _ => Ok(()),
    }
}

fn root() -> Result<PathBuf> {
    Ok(relay::directory()?.join("files"))
}

fn directory(share_id: &str) -> Result<PathBuf> {
    if !is_valid_id(share_id) {
        bail!("invalid share identifier");
    }
    Ok(root()?.join(share_id))
}

fn part_path(directory: &Path, index: usize) -> PathBuf {
    directory.join(format!("{index}.part"))
}

fn write(path: &Path, content: &[u8]) -> Result<()> {
    let temporary = path.with_file_name(format!(".{}", unique_id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temporary)
        .with_context(|| format!("creating {}", temporary.display()))?;
    file.write_all(content)
        .and_then(|()| file.sync_all())
        .with_context(|| format!("writing {}", temporary.display()))?;
    fs::rename(&temporary, path).with_context(|| format!("publishing {}", path.display()))
}

/// Nom de fichier sans danger, qui reste lisible.
fn stem(name: &str) -> String {
    let stem = Path::new(name)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let safe = stem
        .chars()
        .map(|character| {
            if character.is_control() || matches!(character, '/' | '\\') {
                ' '
            } else {
                character
            }
        })
        .take(MAX_STEM_CHARS)
        .collect::<String>();
    // Un point en tête ferait un fichier caché, un tiret une option.
    let safe = safe.trim().trim_start_matches(['.', '-']).trim();
    if safe.is_empty() {
        "Document".to_string()
    } else {
        safe.to_string()
    }
}

/// Un texte qui n'est pas en UTF-8 est lu comme du latin-1, l'autre codage courant.
fn utf8(content: Vec<u8>) -> Vec<u8> {
    match String::from_utf8(content) {
        Ok(text) => text.into_bytes(),
        Err(error) => error
            .into_bytes()
            .into_iter()
            .map(char::from)
            .collect::<String>()
            .into_bytes(),
    }
}

#[cfg(test)]
mod tests {
    use super::{is_valid_id, stem, utf8};

    #[test]
    fn a_shared_name_never_leaves_its_directory() {
        for (name, expected) in [
            ("Guide 2026.pdf", "Guide 2026"),
            ("../../etc/passwd", "passwd"),
            ("..", "Document"),
            (".bashrc", "bashrc"),
            ("--output=x.pdf", "output=x"),
            ("a\\b\n.txt", "a b"),
            ("", "Document"),
        ] {
            assert_eq!(stem(name), expected, "{name:?}");
        }
        assert_eq!(stem(&"é".repeat(300)).chars().count(), 80);
        for id in ["", "../x", "a/b", "a.b"] {
            assert!(!is_valid_id(id), "{id}");
        }
        assert!(is_valid_id("3f2c-9A"));
    }

    #[test]
    fn a_latin_1_text_becomes_readable() {
        assert_eq!(utf8(b"caf\xe9".to_vec()), "café".as_bytes());
        assert_eq!(utf8("café".as_bytes().to_vec()), "café".as_bytes());
    }
}
