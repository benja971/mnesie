//! Boîtes de réception des Appareils, dans une base `SQLite`.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::digest::Sha256Digest;

/// Seul Appareil qui apparie et révoque les autres.
pub const LAPTOP: &str = "laptop";

/// Une enveloppe acquittée laisse sa trace pendant ce délai : un renvoi tardif
/// du même message n'est pas livré une seconde fois.
const RECEIPT_RETENTION: Duration = Duration::from_hours(90 * 24);

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS devices (
    id TEXT PRIMARY KEY,
    token_sha256 BLOB NOT NULL UNIQUE,
    paired_at INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS messages (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    recipient TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    sender TEXT NOT NULL,
    message_id TEXT NOT NULL,
    envelope_sha256 BLOB NOT NULL,
    envelope BLOB,
    size INTEGER NOT NULL,
    received_at INTEGER NOT NULL,
    acknowledged_at INTEGER,
    UNIQUE (recipient, sender, message_id)
) STRICT;
CREATE INDEX IF NOT EXISTS pending_messages
    ON messages (recipient, seq) WHERE acknowledged_at IS NULL;
";

#[derive(Clone)]
pub struct Store {
    connection: Arc<Mutex<Connection>>,
    mailbox_bytes: u64,
}

#[derive(Serialize)]
pub struct Device {
    id: String,
    paired_at: u64,
    pending_messages: u64,
    pending_bytes: u64,
}

#[derive(Serialize)]
pub struct PendingMessage {
    seq: u64,
    message_id: String,
    sender: String,
    size: u64,
    received_at: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Pairing {
    Paired,
    AlreadyPaired,
    Conflict,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Deposit {
    Stored,
    AlreadyReceived,
    Conflict,
    UnknownRecipient,
    MailboxFull,
}

impl Store {
    pub fn open(path: &Path, laptop_token: Sha256Digest, mailbox_bytes: u64) -> Result<Self> {
        let connection = Connection::open(path)?;
        // `auto_vacuum` rend au disque la place des enveloppes effacées, et
        // `secure_delete` écrase leur contenu.
        connection.execute_batch(
            "PRAGMA auto_vacuum = FULL;
             PRAGMA secure_delete = ON;
             PRAGMA journal_mode = TRUNCATE;
             PRAGMA synchronous = FULL;
             PRAGMA foreign_keys = ON;",
        )?;
        connection.execute_batch(SCHEMA).context("schéma")?;
        connection.execute(
            "INSERT INTO devices (id, token_sha256, paired_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (id) DO UPDATE SET token_sha256 = excluded.token_sha256",
            params![LAPTOP, laptop_token.as_bytes(), now()?],
        )?;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            mailbox_bytes,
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

    pub fn device_for_token(&self, token: Sha256Digest) -> Result<Option<String>> {
        self.with(|connection| {
            Ok(connection
                .query_row(
                    "SELECT id FROM devices WHERE token_sha256 = ?1",
                    [token.as_bytes()],
                    |row| row.get(0),
                )
                .optional()?)
        })
    }

    pub fn devices(&self) -> Result<Vec<Device>> {
        self.with(|connection| {
            let mut statement = connection.prepare(
                "SELECT d.id, d.paired_at, COUNT(m.seq), COALESCE(SUM(m.size), 0)
                 FROM devices d
                 LEFT JOIN messages m ON m.recipient = d.id AND m.acknowledged_at IS NULL
                 GROUP BY d.id ORDER BY d.id",
            )?;
            let devices = statement
                .query_map([], |row| {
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

    pub fn pair(&self, id: &str, token: Sha256Digest) -> Result<Pairing> {
        self.with(|connection| {
            let transaction = connection.transaction()?;
            let same_device: Option<bool> = transaction
                .query_row(
                    "SELECT id = ?1 AND token_sha256 = ?2 FROM devices
                     WHERE id = ?1 OR token_sha256 = ?2
                     ORDER BY 1 DESC LIMIT 1",
                    params![id, token.as_bytes()],
                    |row| row.get(0),
                )
                .optional()?;
            match same_device {
                Some(true) => return Ok(Pairing::AlreadyPaired),
                Some(false) => return Ok(Pairing::Conflict),
                None => {}
            }
            transaction.execute(
                "INSERT INTO devices (id, token_sha256, paired_at) VALUES (?1, ?2, ?3)",
                params![id, token.as_bytes(), now()?],
            )?;
            transaction.commit()?;
            Ok(Pairing::Paired)
        })
    }

    /// Révoque un Appareil et efface sa boîte de réception.
    pub fn revoke(&self, id: &str) -> Result<bool> {
        self.with(|connection| {
            Ok(connection.execute("DELETE FROM devices WHERE id = ?1", [id])? > 0)
        })
    }

    pub fn deposit(
        &self,
        sender: &str,
        recipient: &str,
        message_id: &str,
        envelope: &[u8],
    ) -> Result<Deposit> {
        let digest = Sha256Digest::of(envelope);
        let size = u64::try_from(envelope.len())?;
        let received_at = now()?;
        self.with(|connection| {
            let transaction = connection.transaction()?;
            let known: bool = transaction.query_row(
                "SELECT EXISTS (SELECT 1 FROM devices WHERE id = ?1)",
                [recipient],
                |row| row.get(0),
            )?;
            if !known {
                return Ok(Deposit::UnknownRecipient);
            }
            let same_envelope: Option<bool> = transaction
                .query_row(
                    "SELECT envelope_sha256 = ?4 FROM messages
                     WHERE recipient = ?1 AND sender = ?2 AND message_id = ?3",
                    params![recipient, sender, message_id, digest.as_bytes()],
                    |row| row.get(0),
                )
                .optional()?;
            match same_envelope {
                Some(true) => return Ok(Deposit::AlreadyReceived),
                Some(false) => return Ok(Deposit::Conflict),
                None => {}
            }
            let pending: u64 = transaction.query_row(
                "SELECT COALESCE(SUM(size), 0) FROM messages
                 WHERE recipient = ?1 AND acknowledged_at IS NULL",
                [recipient],
                |row| row.get(0),
            )?;
            if pending.saturating_add(size) > self.mailbox_bytes {
                return Ok(Deposit::MailboxFull);
            }
            transaction.execute(
                "DELETE FROM messages WHERE acknowledged_at < ?1",
                [received_at.saturating_sub(RECEIPT_RETENTION.as_secs())],
            )?;
            transaction.execute(
                "INSERT INTO messages
                 (recipient, sender, message_id, envelope_sha256, envelope, size, received_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    recipient,
                    sender,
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

    pub fn pending(&self, recipient: &str, after: u64, limit: u32) -> Result<Vec<PendingMessage>> {
        self.with(|connection| {
            let mut statement = connection.prepare_cached(
                "SELECT seq, message_id, sender, size, received_at FROM messages
                 WHERE recipient = ?1 AND seq > ?2 AND acknowledged_at IS NULL
                 ORDER BY seq LIMIT ?3",
            )?;
            let messages = statement
                .query_map(params![recipient, after, limit], |row| {
                    Ok(PendingMessage {
                        seq: row.get(0)?,
                        message_id: row.get(1)?,
                        sender: row.get(2)?,
                        size: row.get(3)?,
                        received_at: row.get(4)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(messages)
        })
    }

    pub fn envelope(&self, recipient: &str, seq: u64) -> Result<Option<Vec<u8>>> {
        self.with(|connection| {
            Ok(connection
                .query_row(
                    "SELECT envelope FROM messages
                     WHERE recipient = ?1 AND seq = ?2 AND acknowledged_at IS NULL",
                    params![recipient, seq],
                    |row| row.get(0),
                )
                .optional()?)
        })
    }

    /// Efface l'enveloppe et garde sa trace. Un second accusé est sans effet.
    pub fn acknowledge(&self, recipient: &str, seq: u64) -> Result<bool> {
        let acknowledged_at = now()?;
        self.with(|connection| {
            Ok(connection.execute(
                "UPDATE messages
                 SET envelope = NULL, acknowledged_at = COALESCE(acknowledged_at, ?3)
                 WHERE recipient = ?1 AND seq = ?2",
                params![recipient, seq, acknowledged_at],
            )? > 0)
        })
    }
}

fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("horloge antérieure à 1970")?
        .as_secs())
}
