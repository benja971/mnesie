//! Le Modèle de transcription : son nom, sa source et son téléchargement.

use std::env;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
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

struct Published<'a> {
    url: &'a str,
    sha256: &'a str,
    size: u64,
}

pub fn download() -> Result<()> {
    let destination = Config::load()?.published_model_path();
    if destination.exists() {
        println!("Le Modèle est déjà là : {}", destination.display());
        return Ok(());
    }
    let path_env = env::var_os("PATH").unwrap_or_default();
    fetch(&PUBLISHED, &destination, &path_env)?;
    println!("Modèle prêt : {}", destination.display());
    Ok(())
}

/// Reprend un téléchargement coupé, et ne donne son nom au fichier qu'une fois vérifié.
fn fetch(published: &Published<'_>, destination: &Path, path_env: &OsStr) -> Result<()> {
    let directory = destination.parent().context("resolving models directory")?;
    fs::create_dir_all(directory)
        .with_context(|| format!("creating models directory {}", directory.display()))?;
    let partial = destination.with_extension("bin.part");
    // `curl` échoue quand il reprend un fichier déjà complet.
    if fs::metadata(&partial).map_or(0, |file| file.len()) < published.size {
        ensure_present_in("curl", path_env)?;
        let status = Command::new("curl")
            .env("PATH", path_env)
            .args(["--fail", "--location", "--continue-at", "-", "--output"])
            .arg(&partial)
            .arg(published.url)
            .status()
            .context("failed to launch `curl`")?;
        if !status.success() {
            bail!("téléchargement interrompu. Relance la même commande pour le reprendre.");
        }
    }
    let mut hasher = Sha256::new();
    let mut file = File::open(&partial).context("opening downloaded model")?;
    io::copy(&mut file, &mut hasher).context("hashing downloaded model")?;
    if format!("{:x}", hasher.finalize()) != published.sha256 {
        fs::remove_file(&partial).context("removing damaged model")?;
        bail!("le fichier reçu est abîmé. Relance la même commande.");
    }
    fs::rename(&partial, destination).context("publishing downloaded model")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic_in_result_fn)]

    use std::fs;
    use std::path::PathBuf;

    use anyhow::Result;
    use assert_fs::TempDir;

    use super::{Published, fetch};
    use crate::fake_binary::write_executable;

    /// `printf 'modele entier' | sha256sum`
    const PUBLISHED: Published<'_> = Published {
        url: "https://example.org/model.bin",
        sha256: "a2dc4f9f32fab33b3f60ea0d4b63b73bc3b05d9e7be86a221eee01d3dccad3a5",
        size: 13,
    };

    /// Ajoute `received` au fichier partiel, comme `curl --continue-at -`.
    fn model(partial: Option<&str>, received: &str) -> Result<(TempDir, PathBuf, Result<()>)> {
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
        let result = fetch(&PUBLISHED, &destination, root.path().as_os_str());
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
            result?;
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
        assert!(result.unwrap_err().to_string().contains("abîmé"));
        assert!(!destination.exists());
        assert!(!destination.with_extension("bin.part").exists());
        Ok(())
    }
}
