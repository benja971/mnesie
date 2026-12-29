//! Relais entre des laptops et leurs téléphones. Il garde des enveloppes
//! chiffrées jusqu'à leur accusé de réception, sans pouvoir les lire.

mod api;
mod config;
mod digest;
mod limits;
mod store;

use std::env;
use std::net::SocketAddr;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};

use crate::api::Admission;
use crate::config::Config;
use crate::store::{OWNER, Store};

/// `SQLite` n'écrit qu'une chose à la fois : plus de fils ne feraient qu'attendre.
const DATABASE_THREADS: usize = 8;
const CLEANUP_INTERVAL: Duration = Duration::from_hours(1);

const USAGE: &str = "usage : scriptor-relay [accounts | erase <compte>]";

fn main() -> Result<()> {
    let arguments = env::args().skip(1).collect::<Vec<_>>();
    let arguments = arguments.iter().map(String::as_str).collect::<Vec<_>>();
    match arguments.as_slice() {
        [] => tokio::runtime::Builder::new_multi_thread()
            .max_blocking_threads(DATABASE_THREADS)
            .enable_all()
            .build()
            .context("démarrage")?
            .block_on(serve()),
        ["accounts"] => list_accounts(),
        ["erase", account] => erase(account),
        _ => bail!(USAGE),
    }
}

fn open_store() -> Result<Store> {
    let path = config::database();
    Store::open(&path, config::quotas()?)
        .with_context(|| format!("ouverture de la base {}", path.display()))
}

fn list_accounts() -> Result<()> {
    for account in open_store()?.accounts()? {
        println!("{}", serde_json::to_string(&account)?);
    }
    Ok(())
}

fn erase(account: &str) -> Result<()> {
    if account == OWNER {
        bail!("le Compte du propriétaire ne s'efface pas ici");
    }
    if !open_store()?.erase(account)? {
        bail!("aucun Compte {account}");
    }
    println!("Compte {account} effacé");
    Ok(())
}

async fn serve() -> Result<()> {
    let config = Config::from_env()?;
    let store = open_store()?;
    if let Some(token) = config.owner {
        store.set_owner(token)?;
    }
    store.expire().context("effacement des données périmées")?;
    if matches!(config.service.admission, Admission::Closed) && store.accounts()?.is_empty() {
        eprintln!(
            "personne ne peut utiliser ce relais : règle SCRIPTOR_RELAY_SIGNUP, voir le README"
        );
    }
    let listener = TcpListener::bind(&config.listen)
        .await
        .with_context(|| format!("écoute sur {}", config.listen))?;
    tokio::spawn(clean_up(store.clone()));
    let router = api::router(store, config.service, config.app.as_deref())
        .into_make_service_with_connect_info::<SocketAddr>();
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

async fn clean_up(store: Store) {
    loop {
        tokio::time::sleep(CLEANUP_INTERVAL).await;
        let store = store.clone();
        match tokio::task::spawn_blocking(move || store.expire()).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => eprintln!("effacement des données périmées : {error:#}"),
            Err(error) => eprintln!("effacement des données périmées : {error}"),
        }
    }
}
