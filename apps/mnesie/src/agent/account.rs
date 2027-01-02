//! Le Relais de ce PC : inscription, état et départ.

use anyhow::{Result, bail};
use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::sync::{self, Drained};
use super::{background, print_json};
use crate::relay::{self, Client, Description, Origin, Signup};

/// Relais ouvert à tous, proposé à qui n'héberge pas le sien.
const PUBLIC_RELAY: &str = "https://app-mnesie.benjamin-niddam.dev";

#[derive(Args)]
pub(super) struct RelayCommand {
    #[command(subcommand)]
    command: RelaySubcommand,
}

#[derive(Subcommand)]
enum RelaySubcommand {
    /// Inscrit ce PC sur un relais : le tien, ou celui du projet sans adresse.
    Join {
        #[arg(default_value = PUBLIC_RELAY)]
        url: String,
        /// Code d'inscription, si le relais en demande un.
        #[arg(long)]
        code: Option<String>,
    },
    /// Montre le relais de ce PC et ce qu'il garde.
    Status,
    /// Efface du relais tout ce qui vient de ce PC, et coupe ses appareils.
    Leave,
}

pub(super) fn run(command: &RelayCommand) -> Result<()> {
    match &command.command {
        RelaySubcommand::Join { url, code } => join(url, code.as_deref()),
        RelaySubcommand::Status => {
            let Some(url) = relay::current_url()? else {
                bail!("ce PC n'a pas encore de relais : lance `mnesie relay join`");
            };
            let account = Client::connect()?.account()?;
            print_json(&json!({"url": url, "account": account}))
        }
        RelaySubcommand::Leave => {
            let Some(_lock) = sync::lock(&relay::directory()?)? else {
                bail!(
                    "arrête d'abord `mnesie sync`, ou retire tes appareils dans l'app : ce relais sert encore"
                );
            };
            let url = Client::leave()?;
            println!(
                "{url} a effacé ce PC et ses appareils. Ta bibliothèque reste sur ce PC.\nLes appareils gardent leur copie, sans nouveauté : relie-les après `mnesie relay join`."
            );
            Ok(())
        }
    }
}

fn join(url: &str, code: Option<&str>) -> Result<()> {
    let description = sign_up(url, code)?;
    println!("Ce PC est inscrit. Le relais transmet des messages chiffrés qu'il ne peut pas lire.");
    if let Some(information) = description.information {
        println!("Qui le tient et ce qu'il garde : {information}");
    }
    println!(
        "\nLaisse tourner `mnesie sync`, puis relie un appareil avec `mnesie device pair telephone`."
    );
    Ok(())
}

fn sign_up(url: &str, code: Option<&str>) -> Result<Description> {
    if let Some(current) = relay::current_url()? {
        bail!(
            "ce PC utilise déjà {current}. Change-le dans les Paramètres de l'app, ou lance `mnesie relay leave` : tes appareils seront à relier de nouveau"
        );
    }
    let (client, description) = knock(&relay::parse_url(url)?)?;
    if description.signup == Signup::Code && code.is_none() {
        bail!("ce relais demande un code d'inscription (`--code <code>`)")
    }
    client.sign_up(code)?;
    relay::switch(Some(client), code)?;
    Ok(description)
}

/// Un Relais qui répond et accepte de nouveaux PC.
fn knock(url: &str) -> Result<(Client, Description)> {
    let client = Client::stranger(url.to_string())?;
    let description = client.describe()?;
    if description.signup == Signup::Closed {
        bail!("ce relais n'accepte pas de nouveau PC");
    }
    Ok((client, description))
}

/// Inscrit ce PC sur le Relais du projet s'il n'en a aucun.
pub(super) fn ensure() -> Result<()> {
    if relay::current_url()?.is_none() {
        sign_up(PUBLIC_RELAY, None)?;
    } else if relay::phones()?.is_empty() {
        // Sans appareil, un Relais oublie un PC en deux jours.
        Client::renew()?;
    }
    Ok(())
}

/// Le Relais demandé dans l'app. Sans adresse, celui du projet.
#[derive(Deserialize)]
pub(super) struct Request {
    url: Option<String>,
    code: Option<String>,
}

#[derive(Serialize)]
pub(super) struct Overview {
    /// Celui du projet tant que ce PC n'est inscrit nulle part.
    url: String,
    is_public: bool,
    /// `None` : pas encore inscrit.
    origin: Option<Origin>,
    /// Le Relais de config.toml, quand l'app en a choisi un autre.
    configured_url: Option<String>,
}

pub(super) fn overview() -> Result<Overview> {
    let current = relay::current()?;
    let origin = current.as_ref().map(|(_, origin)| *origin);
    let url = current.map_or_else(|| PUBLIC_RELAY.to_string(), |(url, _)| trimmed(&url));
    let configured_url = match origin {
        Some(Origin::Config) => None,
        Some(Origin::App) | None => relay::configured_url()?.map(|url| trimmed(&url)),
    };
    Ok(Overview {
        is_public: url == PUBLIC_RELAY,
        url,
        origin,
        configured_url,
    })
}

fn trimmed(url: &str) -> String {
    url.trim_end_matches('/').to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Health {
    Up,
    Down,
    /// Il répond, mais ne connaît plus ce PC.
    Forgotten,
}

/// `None` tant que ce PC n'est inscrit nulle part : aucun relais n'est joint sans raison.
pub(super) fn health() -> Result<Option<Health>> {
    if relay::current_url()?.is_none() {
        return Ok(None);
    }
    let client = Client::connect()?;
    if client.describe().is_err() {
        return Ok(Some(Health::Down));
    }
    // Sans appareil, l'inscription se refait seule.
    if !relay::phones()?.is_empty() && client.account()?.is_none() {
        return Ok(Some(Health::Forgotten));
    }
    Ok(Some(Health::Up))
}

/// Où mène une demande, une fois le Relais joint.
enum Target {
    /// Le Relais de config.toml, qui connaît déjà ce PC.
    Configured,
    New {
        client: Client,
    },
}

fn aim(request: &Request) -> Result<(String, Target)> {
    let url = match request.url.as_deref() {
        Some(url) => relay::parse_url(url)?,
        None => PUBLIC_RELAY.to_string(),
    };
    let current = relay::current_url()?.map(|current| trimmed(&current));
    if current.as_ref() == Some(&url) && health()? != Some(Health::Forgotten) {
        bail!("ce PC utilise déjà ce relais");
    }
    let configured = relay::configured_url()?.map(|url| trimmed(&url));
    if configured.as_ref() == Some(&url)
        && let Some(client) = Client::configured()?
    {
        client.describe()?;
        if client.account()?.is_none() {
            bail!("ce relais ne reconnaît pas le jeton indiqué dans config.toml");
        }
        return Ok((url, Target::Configured));
    }
    let (client, description) = knock(&url)?;
    if description.signup == Signup::Code && request.code.is_none() {
        bail!("ce relais demande un code d'inscription : demande-le à qui le tient");
    }
    Ok((url, Target::New { client }))
}

/// Vérifie qu'un autre Relais peut servir, sans rien changer. Rend son adresse.
pub(super) fn check(request: &Request) -> Result<String> {
    aim(request).map(|(url, _)| url)
}

/// Passe à un autre Relais. L'ancien reste en place tant que le nouveau n'a pas inscrit ce PC.
/// Rend `false` si l'ancien n'a pas pu tout effacer.
pub(super) fn change(request: &Request) -> Result<bool> {
    let (_, target) = aim(request)?;
    // Un ancien relais en panne ou un jeton perdu ne retient personne.
    let old = relay::current()?.and_then(|(url, origin)| {
        Client::connect()
            .inspect_err(|error| eprintln!("ancien relais {url} : {error:#}"))
            .ok()
            .map(|client| (client, origin))
    });
    let drained = old
        .as_ref()
        .map_or(Ok(Drained::Empty), |(client, _)| sync::drain(client))?;
    if let Target::New { client } = &target {
        client.sign_up(request.code.as_deref())?;
    }
    let phones = relay::phones()?;
    match target {
        Target::Configured => relay::switch(None, None)?,
        Target::New { client } => relay::switch(Some(client), request.code.as_deref())?,
    }
    // Le changement est fait : la suite ne le remet pas en cause.
    let background = background::disable().and_then(|()| match drained {
        Drained::Unfinished => background::start(),
        Drained::Empty | Drained::Unreachable => Ok(()),
    });
    if let Err(error) = background {
        eprintln!("synchronisation en arrière-plan : {error:#}");
    }
    let Some((client, origin)) = old else {
        return Ok(true);
    };
    let erased = match origin {
        Origin::App => client.close(),
        // Le propriétaire d'un relais garde son Compte : config.toml peut resservir.
        Origin::Config => phones
            .iter()
            .try_for_each(|phone| client.remove_device(&phone.name).map(drop)),
    };
    Ok(erased
        .inspect_err(|error| eprintln!("ancien relais pas effacé : {error:#}"))
        .is_ok())
}
