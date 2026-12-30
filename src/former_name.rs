//! Reprise de ce qu'une version nommée Scriptor a laissé sur ce PC, avant que l'app
//! s'appelle Mnésie.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Deserializer};

use crate::unique_id::unique_id;

const FORMER: &str = "scriptor";
const CURRENT: &str = "mnesie";
/// Programme de l'ancienne version, seul ou derrière le lanceur de Nix.
const FORMER_PROGRAMS: [&str; 2] = ["scriptor", ".scriptor-wrapped"];
/// Ses commandes longues qui écrivent dans la bibliothèque.
const WRITERS: [&str; 3] = ["serve", "sync", "capture-worker"];

/// Dossiers d'une même personne, tels que les donne le système.
struct Places {
    data: PathBuf,
    config: PathBuf,
    others: Vec<PathBuf>,
}

/// Déplace la bibliothèque et les réglages de l'ancien nom vers le nouveau. Ne fait rien
/// quand il n'y a rien à reprendre, ou quand le nouveau dossier existe déjà.
pub fn adopt() -> Result<()> {
    let places = Places {
        data: dirs::data_dir().context("resolving data directory")?,
        config: dirs::config_dir().context("could not determine user configuration directory")?,
        others: [dirs::cache_dir(), dirs::state_dir()]
            .into_iter()
            .flatten()
            .collect(),
    };
    if !is_left_behind(&places.data) && !is_left_behind(&places.config) {
        return Ok(());
    }
    if is_former_version_running() {
        bail!(
            "Scriptor tourne encore sur ce PC. Ferme-le, avec ses services, puis relance Mnésie : elle reprendra ta bibliothèque."
        );
    }
    move_places(&places)
}

/// Rend le nom actuel d'un Provider intégré. Les Jobs et les Policies écrits avant le
/// changement de nom gardent l'ancien.
pub fn provider<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    String::deserialize(deserializer).map(current_provider)
}

pub fn providers<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    Vec::<String>::deserialize(deserializer)
        .map(|names| names.into_iter().map(current_provider).collect())
}

fn current_provider(name: String) -> String {
    match name.as_str() {
        "scriptor-local-derive" => "mnesie-local-derive".to_string(),
        "scriptor-remote-derive" => "mnesie-remote-derive".to_string(),
        "scriptor-binary-acquirer" => "mnesie-binary-acquirer".to_string(),
        _ => name,
    }
}

fn is_left_behind(parent: &Path) -> bool {
    parent.join(FORMER).is_dir() && !parent.join(CURRENT).exists()
}

fn is_former_version_running() -> bool {
    let Ok(me) = fs::metadata("/proc/self") else {
        return false;
    };
    fs::read_dir("/proc").is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry
                .metadata()
                .is_ok_and(|metadata| metadata.uid() == me.uid())
                && fs::read(entry.path().join("cmdline")).is_ok_and(|line| is_former_writer(&line))
        })
    })
}

/// `line` est la ligne de commande donnée par le noyau, où un octet nul suit chaque argument.
fn is_former_writer(line: &[u8]) -> bool {
    let line = String::from_utf8_lossy(line);
    let mut arguments = line.split('\0');
    let program = arguments
        .next()
        .and_then(|program| program.rsplit('/').next())
        .unwrap_or_default();
    FORMER_PROGRAMS.contains(&program)
        && arguments
            .next()
            .is_some_and(|command| WRITERS.contains(&command))
}

fn move_places(places: &Places) -> Result<()> {
    // Les chemins sont corrigés avant tout déplacement : une coupure entre deux étapes se
    // rattrape au lancement suivant.
    if is_left_behind(&places.config) {
        correct_paths(&places.config.join(FORMER).join("config.toml"), places)?;
    }
    if is_left_behind(&places.data) {
        let former = places.data.join(FORMER);
        correct_paths(&former.join("relay").join("shares.json"), places)?;
        for job in job_files(&former.join("v2").join("jobs"))? {
            correct_paths(&job, places)?;
        }
    }
    for parent in places.others.iter().chain([&places.data, &places.config]) {
        if is_left_behind(parent) {
            move_directory(parent)?;
        }
    }
    Ok(())
}

fn move_directory(parent: &Path) -> Result<()> {
    let (former, current) = (parent.join(FORMER), parent.join(CURRENT));
    match fs::rename(&former, &current) {
        // Un autre lancement vient de le déplacer.
        Err(error) if error.kind() == ErrorKind::NotFound && current.exists() => Ok(()),
        result => {
            result.with_context(|| format!("moving {} to {}", former.display(), current.display()))
        }
    }
}

fn job_files(directory: &Path) -> Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(directory) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.with_context(|| format!("listing {}", directory.display()))?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.context("reading Job directory entry")?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            files.push(path);
        }
    }
    Ok(files)
}

/// Remplace, dans un fichier, les chemins absolus des anciens dossiers.
fn correct_paths(path: &Path, places: &Places) -> Result<()> {
    let content = match fs::read_to_string(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        content => content.with_context(|| format!("reading {}", path.display()))?,
    };
    let mut corrected = content.clone();
    for parent in [&places.data, &places.config] {
        corrected = corrected.replace(
            &format!("{}/", parent.join(FORMER).display()),
            &format!("{}/", parent.join(CURRENT).display()),
        );
    }
    if corrected == content {
        return Ok(());
    }
    let mode = fs::metadata(path)
        .with_context(|| format!("reading permissions of {}", path.display()))?
        .mode();
    let temporary = path.with_extension(format!("{}.tmp", unique_id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(mode)
        .open(&temporary)
        .with_context(|| format!("creating {}", temporary.display()))?;
    file.write_all(corrected.as_bytes())
        .and_then(|()| file.sync_all())
        .with_context(|| format!("writing {}", temporary.display()))?;
    fs::rename(&temporary, path).with_context(|| format!("replacing {}", path.display()))
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "un test doit échouer bruyamment")]
mod tests {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    use super::{Places, is_former_writer, move_places};

    #[test]
    fn only_commands_that_write_prevent_the_move() {
        assert!(is_former_writer(b"/home/a/.local/bin/scriptor\0sync\0"));
        assert!(is_former_writer(
            b"/nix/store/x/bin/.scriptor-wrapped\0serve\0--port\x001\0"
        ));
        assert!(!is_former_writer(b"scriptor\0mcp\0"));
        assert!(!is_former_writer(b"vim\0scriptor\0"));
        assert!(!is_former_writer(b"/usr/bin/mnesie\0serve\0"));
        assert!(!is_former_writer(b""));
    }

    #[test]
    fn an_interrupted_move_resumes_and_never_overwrites() {
        let home = assert_fs::TempDir::new().unwrap();
        let places = Places {
            data: home.path().join("data"),
            config: home.path().join("config"),
            others: vec![home.path().join("cache")],
        };
        // La bibliothèque est déjà déplacée, pas les réglages.
        fs::create_dir_all(places.data.join("mnesie/v2")).unwrap();
        let former = places.config.join("scriptor");
        fs::create_dir_all(&former).unwrap();
        let models = format!("models_dir = \"{}/scriptor/models\"", places.data.display());
        fs::write(former.join("config.toml"), models).unwrap();
        fs::set_permissions(former.join("config.toml"), Permissions::from_mode(0o600)).unwrap();

        move_places(&places).unwrap();

        let config = places.config.join("mnesie/config.toml");
        assert_eq!(
            fs::read_to_string(&config).unwrap(),
            format!("models_dir = \"{}/mnesie/models\"", places.data.display())
        );
        assert_eq!(fs::metadata(&config).unwrap().mode() & 0o777, 0o600);
        assert!(!former.exists());

        // L'ancienne version a tourné de nouveau : ses fichiers restent à part.
        fs::create_dir_all(&former).unwrap();
        fs::write(former.join("config.toml"), "threads = 1").unwrap();
        move_places(&places).unwrap();
        assert!(former.exists());
        assert!(fs::read_to_string(&config).unwrap().contains("models_dir"));
    }
}
