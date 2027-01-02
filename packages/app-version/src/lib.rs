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
/// contenu d'un fichier d'après son nom dans le dossier de l'app.
///
/// # Errors
///
/// Si `worker` n'a pas la forme attendue, ou si `read` échoue : servir une app incomplète
/// bloquerait les navigateurs.
pub fn stamp<C: AsRef<[u8]>>(
    worker: &str,
    mut read: impl FnMut(&str) -> Result<C>,
) -> Result<String> {
    let current = worker
        .lines()
        .find(|line| line.starts_with(VERSION_LINE))
        .context("sw.js has no VERSION line")?;
    let mut hash = Sha256::new();
    for name in files(worker)? {
        let content = read(name).with_context(|| format!("reading {name} of the app"))?;
        let content = content.as_ref();
        hash.update(format!("{name}\n{}\n", content.len()));
        hash.update(content);
    }
    let mut version = String::new();
    for byte in hash.finalize().iter().take(HASH_BYTES) {
        write!(version, "{byte:02x}").context("writing the version of the app")?;
    }
    Ok(worker.replacen(current, &format!("{VERSION_LINE}{version}';"), 1))
}

/// Les fichiers de la liste `FILES`, un par ligne. Une ligne mal comprise est refusée : son
/// fichier changerait sans que les navigateurs le sachent.
fn files(worker: &str) -> Result<Vec<&str>> {
    let (_, list) = worker
        .split_once("const FILES = [\n")
        .context("sw.js has no FILES list")?;
    let (list, _) = list
        .split_once("];")
        .context("sw.js does not close its FILES list")?;
    ensure!(!list.is_empty(), "sw.js lists no file");
    list.lines()
        .map(|line| {
            let name = line
                .strip_prefix("  '/")
                .and_then(|rest| rest.strip_suffix("',"))
                .with_context(|| format!("unexpected line in FILES: {line}"))?;
            Ok(if name.is_empty() { "index.html" } else { name })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use anyhow::{Result, bail};

    use super::stamp;

    const WORKER: &str = "const VERSION = 'dev';\nconst FILES = [\n  '/',\n  '/app.js',\n];\n";

    fn serve(script: &'static str) -> impl FnMut(&str) -> Result<&'static str> {
        move |name| match name {
            "index.html" => Ok("<html>"),
            "app.js" => Ok(script),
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
    fn a_missing_file_or_an_unexpected_worker_is_refused() {
        for (part, replacement) in [
            ("/app.js", "/absent.js"),
            ("'/app.js'", "\"/app.js\""),
            ("  '/',\n  '/app.js',\n", ""),
            ("const FILES", "const PATHS"),
            ("const VERSION", "const HASH"),
        ] {
            let worker = WORKER.replace(part, replacement);
            assert_ne!(worker, WORKER);
            assert!(stamp(&worker, serve("one")).is_err(), "{worker}");
        }
    }
}
