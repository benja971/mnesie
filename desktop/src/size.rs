//! Taille de la fenêtre, gardée d'une ouverture à l'autre.

use std::path::PathBuf;

use gtk::glib;
use gtk::prelude::*;

const GROUP: &str = "window";
const DEFAULT_WIDTH: i32 = 1280;
const DEFAULT_HEIGHT: i32 = 820;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Size {
    width: i32,
    height: i32,
    maximized: bool,
}

fn parse(content: &str) -> Option<Size> {
    let file = glib::KeyFile::new();
    file.load_from_data(content, glib::KeyFileFlags::NONE)
        .ok()?;
    let side = |name| file.integer(GROUP, name).ok().filter(|side| *side > 0);
    Some(Size {
        width: side("width")?,
        height: side("height")?,
        maximized: file.boolean(GROUP, "maximized").ok()?,
    })
}

fn render(size: Size) -> String {
    let file = glib::KeyFile::new();
    file.set_integer(GROUP, "width", size.width);
    file.set_integer(GROUP, "height", size.height);
    file.set_boolean(GROUP, "maximized", size.maximized);
    file.to_data().into()
}

fn path() -> PathBuf {
    glib::user_state_dir().join("scriptor").join("desktop.ini")
}

/// Une taille absente ou illisible laisse la taille par défaut.
pub(crate) fn restore(window: &gtk::ApplicationWindow) {
    let known = std::fs::read_to_string(path())
        .ok()
        .and_then(|content| parse(&content));
    let size = known.unwrap_or(Size {
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        maximized: false,
    });
    window.set_default_size(size.width, size.height);
    window.set_maximized(size.maximized);
}

pub(crate) fn save(window: &gtk::ApplicationWindow) {
    let (width, height) = window.default_size();
    let content = render(Size {
        width,
        height,
        maximized: window.is_maximized(),
    });
    let path = path();
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, content));
    if let Err(error) = written {
        glib::g_warning!(
            crate::LOG_DOMAIN,
            "taille de la fenêtre non gardée : {error}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_size_is_read_back() {
        let size = Size {
            width: 900,
            height: 700,
            maximized: true,
        };
        assert_eq!(parse(&render(size)), Some(size), "aller-retour");
    }

    #[test]
    fn an_unusable_size_is_ignored() {
        for content in [
            "",
            "width=3",
            "[window]\nwidth=900\n",
            "[window]\nwidth=0\nheight=700\nmaximized=false\n",
            "[window]\nwidth=x\nheight=700\nmaximized=false\n",
        ] {
            assert_eq!(parse(content), None, "{content:?}");
        }
    }
}
