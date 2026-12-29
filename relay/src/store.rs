//! Comptes et boîtes de réception de leurs Appareils, dans une base `SQLite`.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, ToSql, Transaction, params};
use serde::Serialize;

use crate::digest::{Sha256Digest, short_name};

/// Seul Appareil d'un Compte qui apparie et révoque les autres.
pub const LAPTOP: &str = "laptop";

/// Compte de qui héberge le Relais. Les autres sont des invités.
pub const OWNER: &str = "owner";

/// Une enveloppe acquittée laisse sa trace pendant ce délai : un renvoi tardif
/// du même message n'est pas livré une seconde fois.
const RECEIPT_RETENTION: Duration = Duration::from_hours(30 * 24);
/// Un téléphone absent plus longtemps redemande sa bibliothèque au laptop.
const GUEST_MAILBOX_RETENTION: Duration = Duration::from_hours(30 * 24);
/// Sans nouvelle du laptop pendant ce délai, un Compte invité est effacé.
const GUEST_ACCOUNT_RETENTION: Duration = Duration::from_hours(90 * 24);
/// Une inscription restée sans téléphone s'efface plus vite.
const UNUSED_ACCOUNT_RETENTION: Duration = Duration::from_hours(48);
/// Le dernier passage se note une fois par jour, pas à chaque requête.
const SEEN_PRECISION: Duration = Duration::from_hours(24);

/// Place comptée pour une ligne et ses index, en plus de son enveloppe : la
/// trace d'un message acquitté en occupe aussi.
const ROW_BYTES: u64 = 1024;

/// Lignes effacées par transaction. Une enveloppe pèse jusqu'à 2 Mio.
const ENVELOPES_AT_ONCE: usize = 16;
const RECEIPTS_AT_ONCE: usize = 500;

const SCHEMA_VERSION: u32 = 1;

const SCHEMA: &str = "
CREATE TABLE accounts (
    id TEXT PRIMARY KEY,
    created_at INTEGER NOT NULL,
    seen_at INTEGER NOT NULL,
    last_seq INTEGER NOT NULL DEFAULT 0,
    stored_bytes INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE TABLE devices (
    account TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    id TEXT NOT NULL,
    token_sha256 BLOB NOT NULL UNIQUE,
    paired_at INTEGER NOT NULL,
    expired_at INTEGER,
    pending_messages INTEGER NOT NULL DEFAULT 0,
    pending_bytes INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account, id)
) STRICT;
CREATE TABLE messages (
    account TEXT NOT NULL,
    seq INTEGER NOT NULL,
    recipient TEXT NOT NULL,
    sender TEXT NOT NULL,
    message_id TEXT NOT NULL,
    envelope_sha256 BLOB NOT NULL,
    envelope BLOB,
    size INTEGER NOT NULL,
    received_at INTEGER NOT NULL,
    acknowledged_at INTEGER,
    PRIMARY KEY (account, seq),
    UNIQUE (account, recipient, sender, message_id),
    FOREIGN KEY (account, recipient) REFERENCES devices(account, id) ON DELETE CASCADE
) STRICT;
CREATE INDEX pending_messages
    ON messages (account, recipient, seq) WHERE acknowledged_at IS NULL;
CREATE INDEX receipts
    ON messages (acknowledged_at) WHERE acknowledged_at IS NOT NULL;
";

/// Les totaux suivent chaque écriture : un dépôt ne recompte pas la boîte.
fn triggers() -> String {
    format!(
        "
CREATE TRIGGER message_stored AFTER INSERT ON messages BEGIN
    UPDATE accounts SET stored_bytes = stored_bytes + {ROW_BYTES}
        + iif(NEW.acknowledged_at IS NULL, NEW.size, 0) WHERE id = NEW.account;
    UPDATE devices SET pending_messages = pending_messages + 1,
        pending_bytes = pending_bytes + NEW.size
        WHERE account = NEW.account AND id = NEW.recipient AND NEW.acknowledged_at IS NULL;
END;
CREATE TRIGGER message_acknowledged AFTER UPDATE OF acknowledged_at ON messages
WHEN OLD.acknowledged_at IS NULL AND NEW.acknowledged_at IS NOT NULL BEGIN
    UPDATE accounts SET stored_bytes = stored_bytes - OLD.size WHERE id = OLD.account;
    UPDATE devices SET pending_messages = pending_messages - 1,
        pending_bytes = pending_bytes - OLD.size
        WHERE account = OLD.account AND id = OLD.recipient;
END;
CREATE TRIGGER message_erased AFTER DELETE ON messages BEGIN
    UPDATE accounts SET stored_bytes = stored_bytes - {ROW_BYTES}
        - iif(OLD.acknowledged_at IS NULL, OLD.size, 0) WHERE id = OLD.account;
    UPDATE devices SET pending_messages = pending_messages - 1,
        pending_bytes = pending_bytes - OLD.size
        WHERE account = OLD.account AND id = OLD.recipient AND OLD.acknowledged_at IS NULL;
END;
"
    )
}

/// La première version du Relais ne servait qu'un laptop : tout ce qu'elle
/// gardait appartient au propriétaire. Les numéros continuent, pour un
/// téléphone resté ouvert pendant la mise à jour.
const ADOPT_SINGLE_ACCOUNT: &str = "
INSERT INTO accounts (id, created_at, seen_at, last_seq)
    SELECT 'owner', min(paired_at), max(paired_at),
        COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'single_messages'), 0)
    FROM single_devices HAVING count(*) > 0;
INSERT INTO devices (account, id, token_sha256, paired_at)
    SELECT 'owner', id, token_sha256, paired_at FROM single_devices;
INSERT INTO messages (account, seq, recipient, sender, message_id, envelope_sha256, envelope,
        size, received_at, acknowledged_at)
    SELECT 'owner', seq, recipient, sender, message_id, envelope_sha256, envelope,
        size, received_at, acknowledged_at FROM single_messages;
DROP TABLE single_messages;
DROP TABLE single_devices;
";

#[derive(Clone, Copy)]
pub struct Quotas {
    /// Messages en attente d'un Appareil du propriétaire.
    pub owner_mailbox_bytes: u64,
    /// Messages en attente d'un Appareil invité.
    pub guest_mailbox_bytes: u64,
    /// Tout ce que garde un Compte invité, traces comprises.
    pub guest_account_bytes: u64,
    /// Tout ce que gardent les invités ensemble.
    pub guests_bytes: u64,
    pub guest_accounts: u64,
    /// Appareils d'un Compte invité, sans compter le laptop.
    pub guest_devices: u64,
}

#[derive(Clone)]
pub struct Store {
    connection: Arc<Mutex<Connection>>,
    quotas: Quotas,
}

/// Un Appareil reconnu par son jeton.
#[derive(Clone)]
pub struct Identity {
    pub account: String,
    pub device: String,
}

impl Identity {
    pub fn is_owner(&self) -> bool {
        self.account == OWNER
    }
}

#[derive(Serialize)]
pub struct Device {
    id: String,
    paired_at: u64,
    pending_messages: u64,
    pending_bytes: u64,
}

#[derive(Serialize)]
pub struct Account {
    pub id: String,
    pub created_at: u64,
    pub seen_at: u64,
    pub devices: u64,
    pub stored_bytes: u64,
}

#[derive(Serialize)]
pub struct PendingMessage {
    seq: u64,
    message_id: String,
    sender: String,
    size: u64,
    received_at: u64,
}

#[derive(Serialize)]
pub struct Inbox {
    pub messages: Vec<PendingMessage>,
    /// Dernière fois que des messages trop vieux ont été effacés sans être lus.
    #[serde(skip_serializing_if = "Option::is_none")]
    expired_at: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Signup {
    Created(String),
    AlreadyKnown(String),
    Full,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Pairing {
    Paired,
    AlreadyPaired,
    Conflict,
    TooManyDevices,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Deposit {
    Stored,
    AlreadyReceived,
    Conflict,
    UnknownRecipient,
    MailboxFull,
    RelayFull,
}

impl Store {
    pub fn open(path: &Path, quotas: Quotas) -> Result<Self> {
        let mut connection = Connection::open(path)?;
        // `auto_vacuum` rend au disque la place des enveloppes effacées, et
        // `secure_delete` écrase leur contenu.
        connection.execute_batch(
            "PRAGMA auto_vacuum = FULL;
             PRAGMA secure_delete = ON;
             PRAGMA journal_mode = TRUNCATE;
             PRAGMA synchronous = FULL;
             PRAGMA foreign_keys = OFF;",
        )?;
        migrate(&mut connection)?;
        connection.execute_batch("PRAGMA foreign_keys = ON;")?;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            quotas,
        })
    }

    fn with<T>(&self, query: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        // Une transaction interrompue par une panique est annulée par SQLite :
        // la connexion reste utilisable.
        let mut connection = self
            .connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        query(&mut connection)
    }

    /// Donne au laptop du propriétaire le jeton de la configuration.
    pub fn set_owner(&self, token: Sha256Digest) -> Result<()> {
        self.with(|connection| {
            let now = now()?;
            let transaction = connection.transaction()?;
            transaction.execute(
                "INSERT INTO accounts (id, created_at, seen_at) VALUES (?1, ?2, ?2)
                 ON CONFLICT (id) DO NOTHING",
                params![OWNER, now],
            )?;
            transaction.execute(
                "INSERT INTO devices (account, id, token_sha256, paired_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (account, id) DO UPDATE SET token_sha256 = excluded.token_sha256",
                params![OWNER, LAPTOP, token.as_bytes(), now],
            )?;
            Ok(transaction.commit()?)
        })
    }

    /// Ouvre un Compte invité pour un nouveau laptop.
    pub fn sign_up(&self, token: Sha256Digest) -> Result<Signup> {
        // Tiré du jeton, l'identifiant ne dit rien du nombre de Comptes.
        let id = short_name(token.as_bytes());
        self.with(|connection| {
            let transaction = connection.transaction()?;
            if let Some(known) = device_for_token(&transaction, token)? {
                if known.device != LAPTOP {
                    bail!("un jeton d'appareil a servi à une inscription");
                }
                return Ok(Signup::AlreadyKnown(known.account));
            }
            let guests: u64 = transaction.query_row(
                "SELECT count(*) FROM accounts WHERE id <> ?1",
                [OWNER],
                |row| row.get(0),
            )?;
            if guests >= self.quotas.guest_accounts {
                return Ok(Signup::Full);
            }
            let now = now()?;
            transaction.execute(
                "INSERT INTO accounts (id, created_at, seen_at) VALUES (?1, ?2, ?2)",
                params![id, now],
            )?;
            transaction.execute(
                "INSERT INTO devices (account, id, token_sha256, paired_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![id, LAPTOP, token.as_bytes(), now],
            )?;
            transaction.commit()?;
            Ok(Signup::Created(id))
        })
    }

    /// Efface un Compte, ses Appareils et tous ses messages.
    pub fn erase(&self, account: &str) -> Result<bool> {
        self.erase_messages("account = ?1", &[&account], ENVELOPES_AT_ONCE)?;
        // Ce qui serait arrivé entre-temps part avec le Compte.
        self.with(|connection| {
            Ok(connection.execute("DELETE FROM accounts WHERE id = ?1", [account])? > 0)
        })
    }

    /// Efface par petits lots : le journal de `SQLite` recopie ce qu'il efface,
    /// et les autres requêtes passent entre deux lots.
    fn erase_messages(&self, condition: &str, values: &[&dyn ToSql], at_once: usize) -> Result<()> {
        let sql = format!(
            "DELETE FROM messages WHERE rowid IN
             (SELECT rowid FROM messages WHERE {condition} LIMIT {at_once})"
        );
        while self.with(|connection| Ok(connection.execute(&sql, values)?))? == at_once {}
        Ok(())
    }

    pub fn identify(&self, token: Sha256Digest) -> Result<Option<Identity>> {
        let now = now()?;
        self.with(|connection| {
            let identity = device_for_token(connection, token)?;
            if let Some(Identity { account, device }) = &identity
                && device == LAPTOP
            {
                connection
                    .prepare_cached(
                        "UPDATE accounts SET seen_at = ?2 WHERE id = ?1 AND seen_at < ?3",
                    )?
                    .execute(params![account, now, before(now, SEEN_PRECISION)])?;
            }
            Ok(identity)
        })
    }

    pub fn accounts(&self) -> Result<Vec<Account>> {
        self.with(|connection| {
            let accounts = connection
                .prepare(&format!("{ACCOUNTS} ORDER BY a.created_at"))?
                .query_map([], read_account)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(accounts)
        })
    }

    pub fn account(&self, id: &str) -> Result<Option<Account>> {
        self.with(|connection| {
            Ok(connection
                .query_row(&format!("{ACCOUNTS} WHERE a.id = ?1"), [id], read_account)
                .optional()?)
        })
    }

    pub fn devices(&self, account: &str) -> Result<Vec<Device>> {
        self.with(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, paired_at, pending_messages, pending_bytes
                 FROM devices WHERE account = ?1 ORDER BY id",
            )?;
            let devices = statement
                .query_map([account], |row| {
                    Ok(Device {
                        id: row.get(0)?,
                        paired_at: row.get(1)?,
                        pending_messages: row.get(2)?,
                        pending_bytes: row.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(devices)
        })
    }

    pub fn check(&self) -> Result<()> {
        self.with(|connection| Ok(connection.query_row("SELECT 1", [], |_| Ok(()))?))
    }

    pub fn pair(&self, account: &str, id: &str, token: Sha256Digest) -> Result<Pairing> {
        self.with(|connection| {
            let transaction = connection.transaction()?;
            let known: Option<Vec<u8>> = transaction
                .query_row(
                    "SELECT token_sha256 FROM devices WHERE account = ?1 AND id = ?2",
                    [account, id],
                    |row| row.get(0),
                )
                .optional()?;
            match known {
                Some(known) if known == token.as_bytes() => return Ok(Pairing::AlreadyPaired),
                Some(_) => return Ok(Pairing::Conflict),
                None => {}
            }
            if device_for_token(&transaction, token)?.is_some() {
                return Ok(Pairing::Conflict);
            }
            let paired: u64 = transaction.query_row(
                "SELECT count(*) FROM devices WHERE account = ?1 AND id <> ?2",
                [account, LAPTOP],
                |row| row.get(0),
            )?;
            if account != OWNER && paired >= self.quotas.guest_devices {
                return Ok(Pairing::TooManyDevices);
            }
            transaction.execute(
                "INSERT INTO devices (account, id, token_sha256, paired_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![account, id, token.as_bytes(), now()?],
            )?;
            transaction.commit()?;
            Ok(Pairing::Paired)
        })
    }

    /// Révoque un Appareil et efface sa boîte de réception.
    pub fn revoke(&self, account: &str, id: &str) -> Result<bool> {
        self.with(|connection| {
            Ok(connection.execute(
                "DELETE FROM devices WHERE account = ?1 AND id = ?2",
                [account, id],
            )? > 0)
        })
    }

    pub fn deposit(
        &self,
        sender: &Identity,
        recipient: &str,
        message_id: &str,
        envelope: &[u8],
    ) -> Result<Deposit> {
        let digest = Sha256Digest::of(envelope);
        let size = u64::try_from(envelope.len())?;
        let received_at = now()?;
        let account = &sender.account;
        self.with(|connection| {
            let transaction = connection.transaction()?;
            let pending: Option<u64> = transaction
                .query_row(
                    "SELECT pending_bytes FROM devices WHERE account = ?1 AND id = ?2",
                    [account, recipient],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(pending) = pending else {
                return Ok(Deposit::UnknownRecipient);
            };
            let same_envelope: Option<bool> = transaction
                .query_row(
                    "SELECT envelope_sha256 = ?5 FROM messages
                     WHERE account = ?1 AND recipient = ?2 AND sender = ?3 AND message_id = ?4",
                    params![
                        account,
                        recipient,
                        sender.device,
                        message_id,
                        digest.as_bytes()
                    ],
                    |row| row.get(0),
                )
                .optional()?;
            match same_envelope {
                Some(true) => return Ok(Deposit::AlreadyReceived),
                Some(false) => return Ok(Deposit::Conflict),
                None => {}
            }
            if let Some(refusal) = self.refuse(&transaction, sender, pending, size)? {
                return Ok(refusal);
            }
            let seq: u64 = transaction.query_row(
                "UPDATE accounts SET last_seq = last_seq + 1 WHERE id = ?1 RETURNING last_seq",
                [account],
                |row| row.get(0),
            )?;
            transaction.execute(
                "INSERT INTO messages (account, seq, recipient, sender, message_id,
                    envelope_sha256, envelope, size, received_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    account,
                    seq,
                    recipient,
                    sender.device,
                    message_id,
                    digest.as_bytes(),
                    envelope,
                    size,
                    received_at
                ],
            )?;
            transaction.commit()?;
            Ok(Deposit::Stored)
        })
    }

    /// Les invités partagent une place à eux : la remplir ne bloque pas le
    /// propriétaire.
    fn refuse(
        &self,
        transaction: &Transaction<'_>,
        sender: &Identity,
        pending: u64,
        size: u64,
    ) -> Result<Option<Deposit>> {
        let mailbox = pending.saturating_add(size);
        if sender.is_owner() {
            return Ok((mailbox > self.quotas.owner_mailbox_bytes).then_some(Deposit::MailboxFull));
        }
        let (account, guests): (u64, u64) = transaction.query_row(
            "SELECT COALESCE(sum(iif(id = ?1, stored_bytes, 0)), 0), COALESCE(sum(stored_bytes), 0)
             FROM accounts WHERE id <> ?2",
            [&sender.account, OWNER],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let added = size.saturating_add(ROW_BYTES);
        if mailbox > self.quotas.guest_mailbox_bytes
            || account.saturating_add(added) > self.quotas.guest_account_bytes
        {
            return Ok(Some(Deposit::MailboxFull));
        }
        Ok((guests.saturating_add(added) > self.quotas.guests_bytes).then_some(Deposit::RelayFull))
    }

    pub fn inbox(&self, device: &Identity, after: u64, limit: u32) -> Result<Inbox> {
        self.with(|connection| {
            let expired_at = connection
                .prepare_cached("SELECT expired_at FROM devices WHERE account = ?1 AND id = ?2")?
                .query_row([&device.account, &device.device], |row| row.get(0))
                .optional()?
                .flatten();
            let mut statement = connection.prepare_cached(
                "SELECT seq, message_id, sender, size, received_at FROM messages
                 WHERE account = ?1 AND recipient = ?2 AND seq > ?3 AND acknowledged_at IS NULL
                 ORDER BY seq LIMIT ?4",
            )?;
            let messages = statement
                .query_map(
                    params![device.account, device.device, after, limit],
                    |row| {
                        Ok(PendingMessage {
                            seq: row.get(0)?,
                            message_id: row.get(1)?,
                            sender: row.get(2)?,
                            size: row.get(3)?,
                            received_at: row.get(4)?,
                        })
                    },
                )?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Inbox {
                messages,
                expired_at,
            })
        })
    }

    pub fn envelope(&self, device: &Identity, seq: u64) -> Result<Option<Vec<u8>>> {
        self.with(|connection| {
            Ok(connection
                .query_row(
                    "SELECT envelope FROM messages WHERE account = ?1 AND recipient = ?2
                     AND seq = ?3 AND acknowledged_at IS NULL",
                    params![device.account, device.device, seq],
                    |row| row.get(0),
                )
                .optional()?)
        })
    }

    /// Efface l'enveloppe et garde sa trace. Un second accusé est sans effet.
    pub fn acknowledge(&self, device: &Identity, seq: u64) -> Result<bool> {
        let acknowledged_at = now()?;
        self.with(|connection| {
            Ok(connection.execute(
                "UPDATE messages
                 SET envelope = NULL, acknowledged_at = COALESCE(acknowledged_at, ?4)
                 WHERE account = ?1 AND recipient = ?2 AND seq = ?3",
                params![device.account, device.device, seq, acknowledged_at],
            )? > 0)
        })
    }

    /// Efface ce qui a dépassé sa durée de conservation.
    pub fn expire(&self) -> Result<()> {
        let now = now()?;
        self.erase_messages(
            "acknowledged_at < ?1",
            &[&before(now, RECEIPT_RETENTION)],
            RECEIPTS_AT_ONCE,
        )?;
        let stale = "account <> 'owner' AND recipient <> 'laptop'
             AND acknowledged_at IS NULL AND received_at < ?1";
        let limit = before(now, GUEST_MAILBOX_RETENTION);
        // Noté d'abord : un arrêt en plein effacement ne le cache pas au téléphone.
        self.with(|connection| {
            Ok(connection.execute(
                &format!(
                    "UPDATE devices SET expired_at = ?2 WHERE (account, id) IN
                     (SELECT account, recipient FROM messages WHERE {stale})"
                ),
                [limit, now],
            )?)
        })?;
        self.erase_messages(stale, &[&limit], ENVELOPES_AT_ONCE)?;
        let abandoned: Vec<String> = self.with(|connection| {
            let accounts = connection
                .prepare(
                    "SELECT id FROM accounts WHERE id <> 'owner' AND (seen_at < ?1 OR
                     (seen_at < ?2 AND NOT EXISTS (SELECT 1 FROM devices
                        WHERE account = accounts.id AND id <> 'laptop')))",
                )?
                .query_map(
                    [
                        before(now, GUEST_ACCOUNT_RETENTION),
                        before(now, UNUSED_ACCOUNT_RETENTION),
                    ],
                    |row| row.get(0),
                )?
                .collect::<rusqlite::Result<_>>()?;
            Ok(accounts)
        })?;
        for account in abandoned {
            self.erase(&account)?;
        }
        Ok(())
    }
}

const ACCOUNTS: &str = "SELECT a.id, a.created_at, a.seen_at,
    (SELECT count(*) FROM devices WHERE account = a.id AND id <> 'laptop'), a.stored_bytes
    FROM accounts a";

fn read_account(row: &rusqlite::Row<'_>) -> rusqlite::Result<Account> {
    Ok(Account {
        id: row.get(0)?,
        created_at: row.get(1)?,
        seen_at: row.get(2)?,
        devices: row.get(3)?,
        stored_bytes: row.get(4)?,
    })
}

fn device_for_token(connection: &Connection, token: Sha256Digest) -> Result<Option<Identity>> {
    Ok(connection
        .prepare_cached("SELECT account, id FROM devices WHERE token_sha256 = ?1")?
        .query_row([token.as_bytes()], |row| {
            Ok(Identity {
                account: row.get(0)?,
                device: row.get(1)?,
            })
        })
        .optional()?)
}

fn migrate(connection: &mut Connection) -> Result<()> {
    let transaction = connection.transaction()?;
    let version: u32 = transaction.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version == SCHEMA_VERSION {
        return Ok(());
    }
    if version > SCHEMA_VERSION {
        bail!("cette base vient d'une version plus récente du relais");
    }
    let has_single_account: bool = transaction.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'devices')",
        [],
        |row| row.get(0),
    )?;
    if has_single_account {
        transaction.execute_batch(
            "DROP INDEX IF EXISTS pending_messages;
             ALTER TABLE messages RENAME TO single_messages;
             ALTER TABLE devices RENAME TO single_devices;",
        )?;
    }
    transaction.execute_batch(SCHEMA).context("schéma")?;
    transaction
        .execute_batch(&triggers())
        .context("totaux des boîtes")?;
    if has_single_account {
        transaction
            .execute_batch(ADOPT_SINGLE_ACCOUNT)
            .context("reprise de la base à un seul laptop")?;
    }
    transaction.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))?;
    Ok(transaction.commit()?)
}

const fn before(now: u64, delay: Duration) -> u64 {
    now.saturating_sub(delay.as_secs())
}

fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("horloge antérieure à 1970")?
        .as_secs())
}
