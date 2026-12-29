//! Réglages du Relais, lus dans l'environnement.

use std::env;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};

use crate::api::{Admission, Service};
use crate::digest::Sha256Digest;
use crate::store::Quotas;

const MIB: u64 = 1024 * 1024;

/// Un code plus court se devine.
const CODE_MIN_CHARS: usize = 16;

pub struct Config {
    pub listen: String,
    pub app: Option<PathBuf>,
    pub owner: Option<Sha256Digest>,
    pub service: Service,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let owner = text("SCRIPTOR_RELAY_LAPTOP_TOKEN_SHA256")?
            .map(|digest| {
                Sha256Digest::from_hex(&digest).context(
                    "SCRIPTOR_RELAY_LAPTOP_TOKEN_SHA256 doit contenir 64 chiffres hexadécimaux",
                )
            })
            .transpose()?;
        Ok(Self {
            listen: text("SCRIPTOR_RELAY_LISTEN")?.unwrap_or_else(|| "127.0.0.1:8080".into()),
            app: env::var_os("SCRIPTOR_RELAY_APP")
                .filter(|path| !path.is_empty())
                .map(PathBuf::from),
            owner,
            service: Service {
                admission: admission()?,
                information: text("SCRIPTOR_RELAY_INFORMATION_URL")?,
                is_proxied: match text("SCRIPTOR_RELAY_PROXIED")?.as_deref() {
                    None | Some("false") => false,
                    Some("true") => true,
                    Some(_) => bail!("SCRIPTOR_RELAY_PROXIED doit valoir true ou false"),
                },
            },
        })
    }
}

pub fn database() -> PathBuf {
    env::var_os("SCRIPTOR_RELAY_DATABASE").map_or_else(|| PathBuf::from("relay.db"), PathBuf::from)
}

pub fn quotas() -> Result<Quotas> {
    let bytes = |name, mebibytes: u64| number(name, mebibytes.saturating_mul(MIB));
    Ok(Quotas {
        owner_mailbox_bytes: bytes("SCRIPTOR_RELAY_MAILBOX_BYTES", 500)?,
        guest_mailbox_bytes: bytes("SCRIPTOR_RELAY_GUEST_MAILBOX_BYTES", 100)?,
        guest_account_bytes: bytes("SCRIPTOR_RELAY_GUEST_ACCOUNT_BYTES", 250)?,
        guests_bytes: bytes("SCRIPTOR_RELAY_GUESTS_BYTES", 5 * 1024)?,
        guest_accounts: number("SCRIPTOR_RELAY_GUEST_ACCOUNTS", 500)?,
        guest_devices: number("SCRIPTOR_RELAY_GUEST_DEVICES", 5)?,
    })
}

fn admission() -> Result<Admission> {
    let code = text("SCRIPTOR_RELAY_SIGNUP_CODE")?;
    match text("SCRIPTOR_RELAY_SIGNUP")?.as_deref() {
        None | Some("closed") => Ok(Admission::Closed),
        Some("open") => Ok(Admission::Open),
        Some("paused") => Ok(Admission::Paused),
        Some("code") => {
            let code = code
                .filter(|code| code.len() >= CODE_MIN_CHARS)
                .with_context(|| {
                    format!(
                        "SCRIPTOR_RELAY_SIGNUP_CODE doit contenir {CODE_MIN_CHARS} caractères au moins"
                    )
                })?;
            Ok(Admission::Code(Sha256Digest::of(code.as_bytes())))
        }
        Some(_) => bail!("SCRIPTOR_RELAY_SIGNUP doit valoir closed, code, open ou paused"),
    }
}

/// Une variable vide compte comme absente : c'est ce que donne un `.env`
/// incomplet.
fn text(name: &str) -> Result<Option<String>> {
    match env::var(name) {
        Ok(value) => Ok(Some(value).filter(|value| !value.is_empty())),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => bail!("{name} n'est pas en UTF-8"),
    }
}

fn number(name: &str, default: u64) -> Result<u64> {
    text(name)?.map_or(Ok(default), |value| {
        value
            .parse()
            .with_context(|| format!("{name} n'est pas un nombre entier"))
    })
}
