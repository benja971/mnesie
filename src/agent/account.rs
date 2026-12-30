//! Le Relais de ce PC : inscription, état et départ.

use anyhow::{Result, bail};
use clap::{Args, Subcommand};
use serde_json::json;

use super::{print_json, sync};
use crate::relay::{self, Client, Description, Signup};

/// Relais ouvert à tous, proposé à qui n'héberge pas le sien.
pub(super) const PUBLIC_RELAY: &str = "https://app-scriptor.benjamin-niddam.dev";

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
                bail!("ce PC n'a pas encore de relais : lance `scriptor relay join`");
            };
            let account = Client::connect()?.account()?;
            print_json(&json!({"url": url, "account": account}))
        }
        RelaySubcommand::Leave => {
            let Some(_lock) = sync::lock(&relay::directory()?)? else {
                bail!(
                    "arrête d'abord `scriptor sync`, ou retire tes appareils dans l'app : ce relais sert encore"
                );
            };
            let url = Client::leave()?;
            println!(
                "{url} a effacé ce PC et ses appareils. Ta bibliothèque reste sur ce PC.\nLes téléphones gardent leur copie, sans nouveauté : relie-les après `scriptor relay join`."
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
        "\nLaisse tourner `scriptor sync`, puis relie un téléphone avec `scriptor device pair telephone`."
    );
    Ok(())
}

pub(super) fn sign_up(url: &str, code: Option<&str>) -> Result<Description> {
    if let Some(current) = relay::current_url()? {
        bail!(
            "ce PC utilise déjà {current}. Pour en changer, lance `scriptor relay leave` : tes appareils seront à relier de nouveau"
        );
    }
    let client = Client::stranger(relay::parse_url(url)?)?;
    let description = client.describe()?;
    match description.signup {
        Signup::Closed => bail!("ce relais n'accepte pas de nouveau PC"),
        Signup::Code if code.is_none() => {
            bail!("ce relais demande un code d'inscription (`--code <code>`)")
        }
        Signup::Code | Signup::Open => {}
    }
    client.sign_up(code)?;
    Ok(description)
}
