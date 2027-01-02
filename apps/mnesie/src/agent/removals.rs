//! Entrées retirées de la bibliothèque. Leur Capture reste sur ce PC, mais plus rien ne la
//! montre ni ne la trouve : un retrait s'annule donc sans rien relire.

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use anyhow::{Context, Result};

use super::{
    Manifest, entries, knowledge_source_identity, list_manifests, rebuild_knowledge_index,
    record_knowledge_degradation, repository_dir,
};

/// Identifiants des Entrées retirées.
pub(super) struct Removals(HashSet<String>);

impl Removals {
    pub(super) fn load() -> Result<Self> {
        match fs::read_dir(directory()?) {
            Ok(directory) => directory
                .map(|entry| {
                    let name = entry.context("reading a removed Entry")?.file_name();
                    Ok(name.to_string_lossy().into_owned())
                })
                .collect::<Result<_>>()
                .map(Self),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self(HashSet::new())),
            Err(error) => Err(error).context("listing removed Entries"),
        }
    }

    pub(super) fn has(&self, manifest: &Manifest) -> bool {
        self.has_entry(&entries::entry_id(&knowledge_source_identity(manifest)))
    }

    pub(super) fn has_entry(&self, entry_id: &str) -> bool {
        self.0.contains(entry_id)
    }
}

/// Retire une Entrée de la bibliothèque.
pub(super) fn remove(entry_id: &str) -> Result<()> {
    entries::validate_entry_id(entry_id)?;
    list_manifests()?
        .iter()
        .find(|manifest| entries::entry_id(&knowledge_source_identity(manifest)) == entry_id)
        .context("Cette fiche n'existe pas.")?;
    let directory = directory()?;
    fs::create_dir_all(&directory).with_context(|| format!("creating {}", directory.display()))?;
    let path = directory.join(entry_id);
    fs::write(&path, []).with_context(|| format!("writing {}", path.display()))?;
    refresh_index();
    Ok(())
}

/// Remet une Entrée dans la bibliothèque, si elle en avait été retirée.
pub(super) fn restore(entry_id: &str) -> Result<()> {
    entries::validate_entry_id(entry_id)?;
    let path = directory()?.join(entry_id);
    match fs::remove_file(&path) {
        Ok(()) => {
            refresh_index();
            Ok(())
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("removing {}", path.display())),
    }
}

pub(super) fn refresh_index() {
    if let Err(error) = rebuild_knowledge_index() {
        record_knowledge_degradation(&error);
    }
}

fn directory() -> Result<PathBuf> {
    Ok(repository_dir()?.join("removed"))
}
