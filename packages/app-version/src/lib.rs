//! Empreinte de l'app web, partagée par `mnesie serve` et le relais.
//!
//! Un navigateur ne prend une nouvelle version que si `sw.js` change. L'empreinte des fichiers
//! y est donc écrite au moment de le servir : dans le dépôt, elle mettrait en conflit toutes
//! les branches qui touchent l'app.

use std::fmt::Write;

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

const VERSION_LINE: &str = "const VERSION = '";
const HASH_BYTES: usize = 8;

/// Le service worker, avec l'empreinte des fichiers qu'il garde hors ligne. `read` donne le
/// contenu d'un fichier d'après son chemin dans l'URL, `/` pour la page.
///
/// # Errors
///
/// Si `worker` n'a pas de ligne `VERSION` ou de fichier, ou si `read` échoue : servir une app
/// incomplète bloquerait les navigateurs.
pub fn stamp<C: AsRef<[u8]>>(
    worker: &str,
    mut read: impl FnMut(&str) -> Result<C>,
) -> Result<String> {
    let current = worker
        .lines()
        .find(|line| line.starts_with(VERSION_LINE))
        .context("sw.js has no VERSION line")?;
    let mut hash = Sha256::new();
    let mut count = 0_usize;
    for path in files(worker) {
        let content = read(path).with_context(|| format!("reading {path} of the app"))?;
        let content = content.as_ref();
        hash.update(format!("{path}\n{}\n", content.len()));
        hash.update(content);
        count = count.saturating_add(1);
    }
    ensure!(count > 0, "sw.js lists no file");
    let mut version = String::new();
    for byte in hash.finalize().iter().take(HASH_BYTES) {
        write!(version, "{byte:02x}").context("writing the version of the app")?;
    }
    Ok(worker.replacen(current, &format!("{VERSION_LINE}{version}';"), 1))
}

/// Les lignes `  '/chemin',` de la liste `FILES`.
fn files(worker: &str) -> impl Iterator<Item = &str> {
    worker
        .lines()
        .filter_map(|line| line.strip_prefix("  '")?.strip_suffix("',"))
        .filter(|path| path.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use anyhow::{Result, bail};

    use super::stamp;

    const WORKER: &str = "const VERSION = 'dev';\nconst FILES = [\n  '/',\n  '/app.js',\n];\n";

    fn serve(script: &'static str) -> impl FnMut(&str) -> Result<&'static str> {
        move |path| match path {
            "/" => Ok("<html>"),
            "/app.js" => Ok(script),
            _ => bail!("no such file"),
        }
    }

    fn stamped(script: &'static str) -> String {
        stamp(WORKER, serve(script)).unwrap_or_default()
    }

    #[test]
    fn the_version_follows_the_files() {
        let first = stamped("one");
        assert!(first.ends_with("  '/app.js',\n];\n"), "{first}");
        assert_eq!(first.lines().count(), WORKER.lines().count());
        assert_ne!(first, WORKER);
        assert_eq!(first, stamped("one"));
        assert_ne!(first, stamped("two"));
    }

    #[test]
    fn a_version_already_written_is_replaced() {
        let again = stamp(&stamped("one"), serve("two"));
        assert_eq!(again.ok(), Some(stamped("two")));
    }

    #[test]
    fn a_missing_file_or_an_unreadable_worker_is_refused() {
        let missing = WORKER.replace("/app.js", "/absent.js");
        assert!(stamp(&missing, serve("one")).is_err());
        assert!(stamp("const FILES = [\n  '/',\n];\n", serve("one")).is_err());
        assert!(stamp("const VERSION = 'dev';\n", serve("one")).is_err());
    }
}
