//! Génération d'identifiants uniques (pid du process courant + horodatage
//! nanoseconde) pour les fichiers temporaires et objets du Référentiel.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static LAST: AtomicU64 = AtomicU64::new(0);

/// Identifiant unique au format `<pid>-<nanos>`, basé sur le pid du process
/// courant et l'horodatage nanoseconde actuel. Deux appels au même instant
/// reçoivent deux horodatages successifs.
#[must_use]
pub fn unique_id() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
        });
    let mut last = LAST.load(Ordering::Relaxed);
    loop {
        let nanos = now.max(last.saturating_add(1));
        match LAST.compare_exchange_weak(last, nanos, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return format!("{}-{nanos}", std::process::id()),
            Err(current) => last = current,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::unique_id;
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::thread;

    #[test]
    fn threads_never_share_an_identifier() {
        const THREADS: usize = 8;
        const CALLS: usize = 20_000;
        let ids = Mutex::new(HashSet::new());
        thread::scope(|scope| {
            for _ in 0..THREADS {
                scope.spawn(|| {
                    let mine: Vec<_> = (0..CALLS).map(|_| unique_id()).collect();
                    if let Ok(mut ids) = ids.lock() {
                        ids.extend(mine);
                    }
                });
            }
        });
        assert_eq!(ids.lock().map_or(0, |ids| ids.len()), THREADS * CALLS);
    }
}
