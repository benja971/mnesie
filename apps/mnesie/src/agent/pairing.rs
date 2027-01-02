//! Relier un appareil depuis l'app : inscription au Relais du projet si besoin, QR code et lien.

use anyhow::{Result, anyhow};
use qrcode::QrCode;
use qrcode::render::svg;
use serde::Serialize;

use super::{account, background};
use crate::relay::{self, Client, Phone};

const QR_CODE_PIXELS: u32 = 240;

#[derive(Serialize)]
pub(super) struct Invitation {
    name: String,
    link: String,
    /// Image SVG du lien.
    qr_code: String,
}

pub(super) fn invite() -> Result<Invitation> {
    account::ensure()?;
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
    std::iter::once("appareil".to_string())
        .chain((2..=phones.len().saturating_add(1)).map(|rank| format!("appareil-{rank}")))
        .find(is_free)
        .unwrap_or_default()
}
