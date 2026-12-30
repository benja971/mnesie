//! Le Modèle de transcription : son nom, sa source et son téléchargement.

use std::env;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use fs2::FileExt;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::binary::ensure_present_in;
use crate::config::Config;

pub const NAME: &str = "parakeet-tdt-0.6b-v3-q8_0";
/// La révision est figée : le contenu ne change pas sous la même adresse.
const PUBLISHED: Published<'_> = Published {
    url: "https://huggingface.co/ggml-org/parakeet-GGUF/resolve/35156454d1a39de06863303dd209fd2bed6ee079/ggml-parakeet-tdt-0.6b-v3-q8_0.bin",
    sha256: "4d64e9e96c2792186d072fde0034df0ad670cf680a2f53069052ead827fd600e",
    size: 668_757_119,
};

/// Code de sortie de `curl` quand le disque est plein.
const CURL_WRITE_ERROR: i32 = 23;
const ELSEWHERE_DELAY: Duration = Duration::from_secs(2);
const RETRY_DELAY: Duration = Duration::from_mins(1);
/// Un fichier abîmé se retélécharge en entier : pas la peine d'insister.
const DAMAGED_DELAY: Duration = Duration::from_hours(1);

struct Published<'a> {
    url: &'a str,
    sha256: &'a str,
    size: u64,
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Ready,
    /// Un autre Scriptor le télécharge déjà.
    Elsewhere,
    Damaged,
}

/// Ce que l'app montre du Modèle.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Ready,
    Downloading { percent: u64, total_bytes: u64 },
    Failed { message: String },
}

struct Failure {
    message: String,
    /// Octets déjà là : s'il en arrive d'autres, l'échec est passé.
    received: u64,
}

/// Le téléchargement fait en arrière-plan par l'app et par `scriptor sync`.
#[derive(Default)]
pub struct Download {
    failure: Mutex<Option<Failure>>,
}

impl Download {
    /// Rend la main quand le Modèle est là, ou s'il y en a un autre dans la
    /// configuration : la personne s'en occupe alors elle-même.
    pub fn finish(&self) {
        let path_env = env::var_os("PATH").unwrap_or_default();
        loop {
            let (failure, delay) = match attempt(&path_env) {
                Ok(Outcome::Ready) => return,
                Ok(Outcome::Elsewhere) => (None, ELSEWHERE_DELAY),
                Ok(Outcome::Damaged) => {
                    (Some("le fichier reçu est abîmé".to_string()), DAMAGED_DELAY)
                }
                Err(error) => (Some(format!("{error:#}")), RETRY_DELAY),
            };
            if let Some(message) = failure {
                eprintln!("Modèle de transcription : {message}");
                let received = Config::load().map_or(0, |config| {
                    received(&partial(&config.published_model_path()))
                });
                *self.failure.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(Failure { message, received });
            }
            thread::sleep(delay);
        }
    }

    pub fn status(&self) -> Result<Status> {
        let config = Config::load()?;
        let destination = config.published_model_path();
        if config.model != NAME || destination.exists() {
            return Ok(Status::Ready);
        }
        let received = received(&partial(&destination));
        let failure = self.failure.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(match &*failure {
            Some(failure) if received <= failure.received => Status::Failed {
                message: failure.message.clone(),
            },
            _ => Status::Downloading {
                percent: received
                    .saturating_mul(100)
                    .checked_div(PUBLISHED.size)
                    .unwrap_or_default()
                    .min(100),
                total_bytes: PUBLISHED.size,
            },
        })
    }
}

fn attempt(path_env: &OsStr) -> Result<Outcome> {
    let config = Config::load()?;
    if config.model != NAME {
        return Ok(Outcome::Ready);
    }
    fetch(
        &PUBLISHED,
        &config.published_model_path(),
        path_env,
        &["--silent", "--show-error"],
    )
}

/// `scriptor --download-model`
pub fn download() -> Result<()> {
    let destination = Config::load()?.published_model_path();
    if destination.exists() {
        println!("Le Modèle est déjà là : {}", destination.display());
        return Ok(());
    }
    let path_env = env::var_os("PATH").unwrap_or_default();
    match fetch(&PUBLISHED, &destination, &path_env, &[])
        .context("Relance la même commande pour reprendre")?
    {
        Outcome::Ready => println!("Modèle prêt : {}", destination.display()),
        Outcome::Elsewhere => println!("Scriptor télécharge déjà le Modèle."),
        Outcome::Damaged => bail!("le fichier reçu est abîmé. Relance la même commande."),
    }
    Ok(())
}

fn partial(destination: &Path) -> PathBuf {
    destination.with_extension("bin.part")
}

fn received(partial: &Path) -> u64 {
    fs::metadata(partial).map_or(0, |file| file.len())
}

/// Reprend un téléchargement coupé, et ne donne son nom au fichier qu'une fois vérifié.
fn fetch(
    published: &Published<'_>,
    destination: &Path,
    path_env: &OsStr,
    options: &[&str],
) -> Result<Outcome> {
    let directory = destination.parent().context("resolving models directory")?;
    fs::create_dir_all(directory)
        .with_context(|| format!("creating models directory {}", directory.display()))?;
    let lock = File::create(destination.with_extension("bin.lock"))
        .context("opening the model download lock")?;
    if lock.try_lock_exclusive().is_err() {
        return Ok(Outcome::Elsewhere);
    }
    // Un autre Scriptor a pu le finir juste avant ce verrou.
    if destination.exists() {
        return Ok(Outcome::Ready);
    }
    let partial = partial(destination);
    // `curl` échoue quand il reprend un fichier déjà complet.
    if received(&partial) < published.size {
        ensure_present_in("curl", path_env)?;
        let status = Command::new("curl")
            .env("PATH", path_env)
            .args(["--fail", "--location", "--continue-at", "-", "--output"])
            .arg(&partial)
            // Un réseau perdu ne doit pas laisser `curl` attendre sans fin.
            .args(["--connect-timeout", "30"])
            .args(["--speed-limit", "1", "--speed-time", "60"])
            .args(options)
            .arg(published.url)
            // `curl` peut survivre à Scriptor : il garde le verrou jusqu'à sa fin, pour
            // que deux téléchargements n'écrivent jamais dans le même fichier.
            .stdin(lock.try_clone().context("sharing the download lock")?)
            .status()
            .context("failed to launch `curl`")?;
        match status.code() {
            Some(0) => {}
            Some(CURL_WRITE_ERROR) => bail!("il n'y a plus de place sur le disque"),
            _ => bail!("le téléchargement a été interrompu"),
        }
    }
    let mut hasher = Sha256::new();
    let mut file = File::open(&partial).context("opening downloaded model")?;
    io::copy(&mut file, &mut hasher).context("hashing downloaded model")?;
    if format!("{:x}", hasher.finalize()) != published.sha256 {
        fs::remove_file(&partial).context("removing damaged model")?;
        return Ok(Outcome::Damaged);
    }
    fs::rename(&partial, destination).context("publishing downloaded model")?;
    Ok(Outcome::Ready)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic_in_result_fn)]

    use std::fs;
    use std::path::PathBuf;

    use anyhow::Result;
    use assert_fs::TempDir;
    use fs2::FileExt;

    use super::{Outcome, Published, fetch};
    use crate::fake_binary::write_executable;

    /// `printf 'modele entier' | sha256sum`
    const PUBLISHED: Published<'_> = Published {
        url: "https://example.org/model.bin",
        sha256: "a2dc4f9f32fab33b3f60ea0d4b63b73bc3b05d9e7be86a221eee01d3dccad3a5",
        size: 13,
    };

    /// Ajoute `received` au fichier partiel, comme `curl --continue-at -`.
    fn model(partial: Option<&str>, received: &str) -> Result<(TempDir, PathBuf, Result<Outcome>)> {
        let root = TempDir::new()?;
        let destination = root.path().join("models/model.bin");
        if let Some(partial) = partial {
            fs::create_dir(root.path().join("models"))?;
            fs::write(root.path().join("models/model.bin.part"), partial)?;
        }
        write_executable(
            root.path(),
            "curl",
            &format!("#!/bin/sh\n[ -n '{received}' ] || exit 22\nprintf '{received}' >> \"$6\"\n"),
        );
        let result = fetch(&PUBLISHED, &destination, root.path().as_os_str(), &[]);
        Ok((root, destination, result))
    }

    #[test]
    fn a_download_starts_resumes_or_only_needs_checking() -> Result<()> {
        for (partial, received) in [
            (None, "modele entier"),
            (Some("modele "), "entier"),
            (Some("modele entier"), ""),
        ] {
            let (_root, destination, result) = model(partial, received)?;
            assert_eq!(result?, Outcome::Ready);
            assert_eq!(fs::read_to_string(destination)?, "modele entier");
        }
        Ok(())
    }

    #[test]
    fn an_interrupted_download_keeps_what_it_received() -> Result<()> {
        let (_root, destination, result) = model(Some("modele "), "")?;
        assert!(result.unwrap_err().to_string().contains("interrompu"));
        assert!(!destination.exists());
        assert!(destination.with_extension("bin.part").exists());
        Ok(())
    }

    #[test]
    fn a_damaged_file_is_never_published() -> Result<()> {
        let (_root, destination, result) = model(None, "autre contenu")?;
        assert_eq!(result?, Outcome::Damaged);
        assert!(!destination.exists());
        assert!(!destination.with_extension("bin.part").exists());
        Ok(())
    }

    #[test]
    fn two_downloads_never_write_to_the_same_file() -> Result<()> {
        let root = TempDir::new()?;
        let destination = root.path().join("model.bin");
        let lock = fs::File::create(destination.with_extension("bin.lock"))?;
        lock.lock_exclusive()?;
        let fetch = || fetch(&PUBLISHED, &destination, root.path().as_os_str(), &[]);
        assert_eq!(fetch()?, Outcome::Elsewhere);
        // L'autre Scriptor l'a fini : rien n'est téléchargé, ce qui demanderait `curl`.
        fs::write(&destination, "modele entier")?;
        FileExt::unlock(&lock)?;
        assert_eq!(fetch()?, Outcome::Ready);
        Ok(())
    }
}
