//! Relier un appareil depuis l'app : inscription au Relais si besoin, QR code et lien.

use anyhow::{Result, anyhow};
use qrcode::QrCode;
use qrcode::render::svg;
use serde::{Deserialize, Serialize};

use super::{account, background};
use crate::relay::{self, Client, Phone};

const QR_CODE_PIXELS: u32 = 240;

#[derive(Deserialize)]
pub(super) struct Request {
    /// Relais à rejoindre si ce PC n'en a pas. Sans adresse, celui du projet.
    #[serde(default)]
    relay: Option<String>,
    #[serde(default)]
    code: Option<String>,
}

#[derive(Serialize)]
pub(super) struct Invitation {
    name: String,
    link: String,
    /// Image SVG du lien.
    qr_code: String,
}

pub(super) fn invite(request: &Request) -> Result<Invitation> {
    if relay::current_url()?.is_none() {
        let url = request.relay.as_deref().unwrap_or(account::PUBLIC_RELAY);
        account::sign_up(url, request.code.as_deref())?;
    }
    let name = free_name(&relay::phones()?);
    let link = Client::connect()?.pair(&name)?;
    let qr_code = QrCode::new(&link)
        .map_err(|error| anyhow!("preparing the QR code: {error}"))?
        .render::<svg::Color<'_>>()
        .min_dimensions(QR_CODE_PIXELS, QR_CODE_PIXELS)
        .build();
    // L'appareil est relié : le lien doit s'afficher même si la suite échoue.
    if let Err(error) = background::enable() {
        eprintln!("synchronisation en arrière-plan : {error:#}");
    }
    Ok(Invitation {
        name,
        link,
        qr_code,
    })
}

pub(super) fn revoke(name: &str) -> Result<()> {
    Client::connect()?.revoke(name)?;
    if relay::phones()?.is_empty() {
        background::disable()?;
    }
    Ok(())
}

fn free_name(phones: &[Phone]) -> String {
    let is_free = |name: &String| phones.iter().all(|phone| phone.name != *name);
    std::iter::once("telephone".to_string())
        .chain((2..=phones.len().saturating_add(1)).map(|rank| format!("telephone-{rank}")))
        .find(is_free)
        .unwrap_or_default()
}
