//! Débits accordés à chacun. Tout reste en mémoire : aucune adresse n'est
//! écrite sur le disque, et un redémarrage oublie tout.

use std::collections::HashMap;
use std::hash::Hash;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{Instant, timeout};

const DAY_SECS: f64 = 86_400.0;
const MIB: f64 = 1024.0 * 1024.0;

/// Au-delà, les réserves pleines sont oubliées, puis toutes les autres.
const TRACKED_MAX: usize = 10_000;

const REJECTED: Rate = Rate::new(60.0, 1.0);
const PAGES: Rate = Rate::new(300.0, 5.0);
const SIGNUPS: Rate = Rate::new(5.0, 5.0 / DAY_SECS);
const ALL_SIGNUPS: Rate = Rate::new(50.0, 100.0 / DAY_SECS);
const REQUESTS: Rate = Rate::new(600.0, 20.0);
const ALL_REQUESTS: Rate = Rate::new(3_000.0, 150.0);
const ALL_WRITES: Rate = Rate::new(2_000.0, 50.0);
const BYTES: Rate = Rate::new(512.0 * MIB, 1024.0 * MIB / DAY_SECS);
const ALL_BYTES: Rate = Rate::new(5_120.0 * MIB, 20_480.0 * MIB / DAY_SECS);

/// Requêtes ouvertes en même temps, longues attentes comprises.
const OPEN_REQUESTS: usize = 32;
const ALL_OPEN_REQUESTS: usize = 1_000;
/// Enveloppes en mémoire en même temps : 2 Mio chacune au plus. Un laptop et un
/// téléphone en échangent huit à la fois chacun.
const TRANSFERS: usize = 16;
const ALL_TRANSFERS: usize = 48;
/// Inscriptions dont le corps n'est pas encore arrivé.
const SIGNUP_PLACES: usize = 64;
/// Un transfert attend sa place un moment, plutôt que d'être refusé.
const TRANSFER_WAIT: Duration = Duration::from_secs(20);

/// Une réserve qui se vide à chaque usage et se remplit avec le temps.
#[derive(Clone, Copy)]
struct Rate {
    burst: f64,
    per_second: f64,
}

impl Rate {
    const fn new(burst: f64, per_second: f64) -> Self {
        Self { burst, per_second }
    }
}

struct Level {
    left: f64,
    at: Instant,
}

struct Buckets<K> {
    rate: Rate,
    levels: Mutex<HashMap<K, Level>>,
}

impl<K: Eq + Hash> Buckets<K> {
    fn new(rate: Rate) -> Self {
        Self {
            rate,
            levels: Mutex::new(HashMap::new()),
        }
    }

    fn refilled(&self, level: &Level, now: Instant) -> f64 {
        let elapsed = now.saturating_duration_since(level.at).as_secs_f64();
        elapsed
            .mul_add(self.rate.per_second, level.left)
            .min(self.rate.burst)
    }

    fn take(&self, key: K, cost: f64, now: Instant) -> bool {
        let mut levels = self.levels.lock().unwrap_or_else(PoisonError::into_inner);
        if levels.len() >= TRACKED_MAX && !levels.contains_key(&key) {
            levels.retain(|_, level| self.refilled(level, now) < self.rate.burst);
            if levels.len() >= TRACKED_MAX {
                levels.clear();
            }
        }
        let left = levels
            .get(&key)
            .map_or(self.rate.burst, |level| self.refilled(level, now));
        let granted = left >= cost;
        let left = if granted { left - cost } else { left };
        levels.insert(key, Level { left, at: now });
        drop(levels);
        granted
    }

    fn is_empty(&self, key: &K, now: Instant) -> bool {
        self.levels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key)
            .is_some_and(|level| self.refilled(level, now) < 1.0)
    }
}

/// Places occupées en même temps, par Compte et en tout.
struct Slots {
    per_account: usize,
    total: Arc<Semaphore>,
    accounts: Mutex<HashMap<String, Arc<Semaphore>>>,
}

/// Une place, rendue quand cette valeur disparaît.
pub struct Slot {
    _account: OwnedSemaphorePermit,
    _total: OwnedSemaphorePermit,
}

impl Slots {
    fn new(per_account: usize, total: usize) -> Self {
        Self {
            per_account,
            total: Arc::new(Semaphore::new(total)),
            accounts: Mutex::new(HashMap::new()),
        }
    }

    fn of(&self, account: &str) -> Arc<Semaphore> {
        let mut accounts = self.accounts.lock().unwrap_or_else(PoisonError::into_inner);
        accounts.retain(|_, slots| {
            // Encore tenu ailleurs : quelqu'un s'apprête à y prendre une place.
            slots.available_permits() < self.per_account || Arc::strong_count(slots) > 1
        });
        Arc::clone(
            accounts
                .entry(account.to_string())
                .or_insert_with(|| Arc::new(Semaphore::new(self.per_account))),
        )
    }

    fn take(&self, account: &str) -> Option<Slot> {
        Some(Slot {
            _account: self.of(account).try_acquire_owned().ok()?,
            _total: Arc::clone(&self.total).try_acquire_owned().ok()?,
        })
    }

    async fn wait(&self, account: &str) -> Option<Slot> {
        Some(Slot {
            _account: self.of(account).acquire_owned().await.ok()?,
            _total: Arc::clone(&self.total).acquire_owned().await.ok()?,
        })
    }
}

/// Le réseau d'où vient une requête. Un abonné IPv6 reçoit un bloc /64 entier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Origin(IpAddr);

impl From<IpAddr> for Origin {
    fn from(address: IpAddr) -> Self {
        match address.to_canonical() {
            IpAddr::V6(address) => {
                let [a, b, c, d, ..] = address.segments();
                Self(IpAddr::V6(Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0)))
            }
            address @ IpAddr::V4(_) => Self(address),
        }
    }
}

/// Ce que fait une requête, selon ce qu'elle coûte au disque.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

pub struct Limits {
    rejected: Buckets<Origin>,
    pages: Buckets<Origin>,
    signups: Buckets<Origin>,
    all_signups: Buckets<()>,
    signup_places: Arc<Semaphore>,
    requests: Buckets<String>,
    all_requests: Buckets<()>,
    all_writes: Buckets<()>,
    bytes: Buckets<String>,
    all_bytes: Buckets<()>,
    open_requests: Slots,
    transfers: Slots,
}

impl Limits {
    pub fn new() -> Self {
        Self {
            rejected: Buckets::new(REJECTED),
            pages: Buckets::new(PAGES),
            signups: Buckets::new(SIGNUPS),
            all_signups: Buckets::new(ALL_SIGNUPS),
            signup_places: Arc::new(Semaphore::new(SIGNUP_PLACES)),
            requests: Buckets::new(REQUESTS),
            all_requests: Buckets::new(ALL_REQUESTS),
            all_writes: Buckets::new(ALL_WRITES),
            bytes: Buckets::new(BYTES),
            all_bytes: Buckets::new(ALL_BYTES),
            open_requests: Slots::new(OPEN_REQUESTS, ALL_OPEN_REQUESTS),
            transfers: Slots::new(TRANSFERS, ALL_TRANSFERS),
        }
    }

    /// Une origine qui essaie trop de jetons inconnus n'atteint plus la base.
    pub fn is_blocked(&self, origin: Origin) -> bool {
        self.rejected.is_empty(&origin, Instant::now())
    }

    pub fn reject(&self, origin: Origin) {
        self.rejected.take(origin, 1.0, Instant::now());
    }

    pub fn page(&self, origin: Origin) -> bool {
        self.pages.take(origin, 1.0, Instant::now())
    }

    pub fn signup(&self, origin: Origin) -> bool {
        let now = Instant::now();
        self.signups.take(origin, 1.0, now) && self.all_signups.take((), 1.0, now)
    }

    /// Une place pour recevoir une demande d'inscription, rendue avec cette valeur.
    pub fn signup_place(&self) -> Option<OwnedSemaphorePermit> {
        Arc::clone(&self.signup_places).try_acquire_owned().ok()
    }

    /// Le Compte d'abord : un Compte bloqué n'use pas la réserve commune.
    pub fn request(&self, account: &str, access: Access) -> Option<Slot> {
        let now = Instant::now();
        let granted = self.requests.take(account.to_string(), 1.0, now)
            && self.all_requests.take((), 1.0, now)
            && (access == Access::Read || self.all_writes.take((), 1.0, now));
        granted.then(|| self.open_requests.take(account)).flatten()
    }

    pub async fn transfer(&self, account: &str) -> Option<Slot> {
        timeout(TRANSFER_WAIT, self.transfers.wait(account))
            .await
            .ok()
            .flatten()
    }

    pub fn bytes(&self, account: &str, size: usize) -> bool {
        // Une enveloppe tient toujours dans 32 bits.
        let cost = f64::from(u32::try_from(size).unwrap_or(u32::MAX));
        let now = Instant::now();
        self.bytes.take(account.to_string(), cost, now) && self.all_bytes.take((), cost, now)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::arithmetic_side_effects)]
mod tests {
    use std::net::IpAddr;
    use std::time::Duration;

    use tokio::time::Instant;

    use super::{Buckets, Origin, Rate, Slots, TRACKED_MAX};

    #[test]
    fn a_bucket_empties_for_one_key_and_refills_with_time() {
        let buckets = Buckets::new(Rate::new(2.0, 1.0));
        let start = Instant::now();
        assert!(buckets.take("a", 1.0, start));
        assert!(!buckets.is_empty(&"a", start));
        assert!(buckets.take("a", 1.0, start));
        assert!(!buckets.take("a", 1.0, start));
        assert!(buckets.is_empty(&"a", start));
        assert!(buckets.take("b", 1.0, start));
        let later = start + Duration::from_secs(1);
        assert!(buckets.take("a", 1.0, later));
        assert!(!buckets.take("a", 1.0, later));
        let much_later = start + Duration::from_hours(1);
        assert!(!buckets.take("a", 2.1, much_later));
        assert!(buckets.take("a", 2.0, much_later));
    }

    #[test]
    fn tracked_keys_stay_bounded() {
        let buckets = Buckets::new(Rate::new(2.0, 1.0));
        let start = Instant::now();
        for key in 0..=TRACKED_MAX {
            buckets.take(key, 1.0, start);
        }
        assert!(buckets.levels.lock().unwrap().len() <= TRACKED_MAX);
    }

    #[test]
    fn a_slot_is_given_back_and_one_account_cannot_take_them_all() {
        let slots = Slots::new(2, 3);
        let first = slots.take("a").unwrap();
        let second = slots.take("a").unwrap();
        assert!(slots.take("a").is_none());
        let other = slots.take("b").unwrap();
        assert!(slots.take("c").is_none());
        drop(first);
        assert!(slots.take("a").is_some());
        drop((second, other));
        assert_eq!(slots.total.available_permits(), 3);
    }

    #[test]
    fn an_ipv6_block_counts_as_one_origin() {
        let origin = |text: &str| Origin::from(text.parse::<IpAddr>().unwrap());
        assert_eq!(origin("2001:db8:1:2::1"), origin("2001:db8:1:2:ffff::9"));
        assert_ne!(origin("2001:db8:1:2::1"), origin("2001:db8:1:3::1"));
        assert_eq!(origin("::ffff:192.0.2.1"), origin("192.0.2.1"));
        assert_ne!(origin("192.0.2.1"), origin("192.0.2.2"));
    }
}
