//! Les Appareils tels que l'app les montre : leur nom, leur genre, et quand ils sont passés.
//! Le nom reste ici : le Relais ne connaît que l'identifiant de l'appairage.

use std::fs;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::relay::{self, LAPTOP, Phone, read_private, write_private};

const MAX_NAME_CHARS: usize = 40;
/// Un fichier partagé arrive en morceaux : chacun ne réécrit pas la date.
const SEEN_STEP_SECS: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Phone,
    Tablet,
    Browser,
    #[serde(other)]
    Other,
}

/// Ce qu'un Appareil a dit de lui. Écrit par `mnesie sync` seulement.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Presence {
    name: Option<String>,
    kind: Option<Kind>,
    seen_at: Option<u64>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(super) struct Device {
    id: String,
    /// `None` tant que ni la personne ni l'Appareil ne l'ont donné.
    name: Option<String>,
    kind: Option<Kind>,
    /// `None` pour un Appareil relié avant que Mnésie garde cette date.
    added_at: Option<u64>,
    seen_at: Option<u64>,
}

#[derive(Serialize)]
pub(super) struct Overview {
    pub(super) devices: Vec<Device>,
    /// Le nom de ce PC.
    pub(super) here: Option<String>,
}

pub(super) fn overview() -> Result<Overview> {
    let devices = relay::phones()?
        .into_iter()
        .map(device)
        .collect::<Result<_>>()?;
    let chosen = read_private::<Option<String>>(&relay::directory()?.join("this-pc.json"))?;
    Ok(Overview {
        devices,
        here: chosen.or_else(host_name),
    })
}

fn device(phone: Phone) -> Result<Device> {
    let presence = read_private::<Presence>(&relay::presence_path(&phone.name)?)?;
    Ok(Device {
        id: phone.name,
        name: phone.label.or(presence.name),
        kind: presence.kind,
        added_at: phone.added_at,
        seen_at: presence.seen_at,
    })
}

fn host_name() -> Option<String> {
    fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .and_then(|name| clean(&name))
}

/// Donne le nom choisi par la personne. Il passe avant celui que l'Appareil propose.
pub(super) fn rename(id: &str, name: &str) -> Result<()> {
    let name = clean(name).context("écris un nom pour cet appareil")?;
    if id == LAPTOP {
        return write_private(&relay::directory()?.join("this-pc.json"), &Some(name));
    }
    relay::rename(id, name)
}

/// L'Appareil dit son nom et son genre.
pub(super) fn introduce(phone: &Phone, name: &str, kind: Kind) -> Result<()> {
    let path = relay::presence_path(&phone.name)?;
    let presence = read_private::<Presence>(&path)?;
    write_private(
        &path,
        &Presence {
            name: clean(name).or(presence.name),
            kind: Some(kind),
            ..presence
        },
    )
}

/// L'Appareil a envoyé un message, reçu par le Relais à cette date.
pub(super) fn saw(phone: &Phone, at: u64) -> Result<()> {
    let path = relay::presence_path(&phone.name)?;
    let presence = read_private::<Presence>(&path)?;
    if !is_news(presence.seen_at, at) {
        return Ok(());
    }
    write_private(
        &path,
        &Presence {
            seen_at: Some(at),
            ..presence
        },
    )
}

fn is_news(seen: Option<u64>, at: u64) -> bool {
    seen.is_none_or(|seen| at >= seen.saturating_add(SEEN_STEP_SECS))
}

fn clean(name: &str) -> Option<String> {
    let name = name
        .split(|character: char| character.is_whitespace() || character.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let name = name.chars().take(MAX_NAME_CHARS).collect::<String>();
    Some(name.trim_end().to_string()).filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{Kind, clean, is_news};

    #[test]
    fn a_visit_is_kept_once_a_minute() {
        assert!(is_news(None, 0));
        assert!(!is_news(Some(100), 159));
        assert!(is_news(Some(100), 160));
    }

    #[test]
    fn a_name_is_one_short_line() {
        assert_eq!(clean("  Pixel\n9\u{7} "), Some("Pixel 9".to_string()));
        assert_eq!(clean(" \n\t"), None);
        assert_eq!(clean(&"é".repeat(40)), Some("é".repeat(40)));
        assert_eq!(clean(&"é".repeat(41)), Some("é".repeat(40)));
    }

    #[test]
    fn a_kind_of_a_later_version_is_still_read() {
        assert!(matches!(
            serde_json::from_str("\"montre\""),
            Ok(Kind::Other)
        ));
    }
}
