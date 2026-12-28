//! Relais entre le laptop et le téléphone. Il garde des enveloppes chiffrées
//! jusqu'à leur accusé de réception, sans pouvoir les lire.

mod api;
mod digest;
mod store;

use std::env;
use std::path::PathBuf;

use anyhow::{Context, Result};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};

use crate::digest::Sha256Digest;
use crate::store::Store;

const DEFAULT_MAILBOX_BYTES: u64 = 500 * 1024 * 1024;

struct Config {
    listen: String,
    database: PathBuf,
    laptop_token: Sha256Digest,
    mailbox_bytes: u64,
    app: Option<PathBuf>,
}

impl Config {
    fn from_env() -> Result<Self> {
        let laptop_token = env::var("SCRIPTOR_RELAY_LAPTOP_TOKEN_SHA256")
            .context("SCRIPTOR_RELAY_LAPTOP_TOKEN_SHA256 est absente")?;
        let mailbox_bytes = match env::var("SCRIPTOR_RELAY_MAILBOX_BYTES") {
            Ok(value) => value
                .parse()
                .context("SCRIPTOR_RELAY_MAILBOX_BYTES n'est pas un nombre d'octets")?,
            Err(_) => DEFAULT_MAILBOX_BYTES,
        };
        Ok(Self {
            listen: env::var("SCRIPTOR_RELAY_LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".into()),
            database: env::var_os("SCRIPTOR_RELAY_DATABASE")
                .map_or_else(|| PathBuf::from("relay.db"), PathBuf::from),
            laptop_token: Sha256Digest::from_hex(&laptop_token).context(
                "SCRIPTOR_RELAY_LAPTOP_TOKEN_SHA256 doit contenir 64 chiffres hexadécimaux",
            )?,
            mailbox_bytes,
            app: env::var_os("SCRIPTOR_RELAY_APP").map(PathBuf::from),
        })
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let config = Config::from_env()?;
    let store = Store::open(&config.database, config.laptop_token, config.mailbox_bytes)
        .with_context(|| format!("ouverture de la base {}", config.database.display()))?;
    let listener = TcpListener::bind(&config.listen)
        .await
        .with_context(|| format!("écoute sur {}", config.listen))?;
    let router = api::router(store, config.app.as_deref());
    println!("écoute sur {}", listener.local_addr()?);

    let mut terminate = signal(SignalKind::terminate()).context("écoute de SIGTERM")?;
    let mut interrupt = signal(SignalKind::interrupt()).context("écoute de SIGINT")?;
    // Un arrêt n'attend pas les longues attentes en cours : chaque écriture est
    // une transaction, et un client sans réponse recommence.
    tokio::select! {
        served = axum::serve(listener, router) => served.context("service HTTP"),
        _ = terminate.recv() => Ok(()),
        _ = interrupt.recv() => Ok(()),
    }
}
