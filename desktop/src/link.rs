//! Où s'ouvre une adresse : dans la fenêtre, ou dans le navigateur.

use gtk::glib;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Destination {
    /// L'app elle-même.
    Window,
    /// Un site web : l'original d'un reel, par exemple.
    Browser,
    /// Tout le reste (`file:`, `javascript:`…).
    Nowhere,
}

/// Adresse de l'app, servie sur ce PC par `scriptor serve`.
pub(crate) fn app_address(port: u16) -> String {
    format!("http://localhost:{port}/")
}

/// Adresse d'un écran, donné par son ancre : `#/reel/…`. Toute autre valeur est refusée.
pub(crate) fn screen_address(port: u16, screen: &str) -> Option<String> {
    screen
        .starts_with("#/")
        .then(|| format!("{}{screen}", app_address(port)))
}

pub(crate) fn destination(address: &str, port: u16) -> Destination {
    let Ok(uri) = glib::Uri::parse(address, glib::UriFlags::NONE) else {
        return Destination::Nowhere;
    };
    let is_app = uri.scheme() == "http"
        && uri.host().is_some_and(|host| host == "localhost")
        && uri.port() == i32::from(port)
        && uri.userinfo().is_none();
    match uri.scheme().as_str() {
        _ if is_app => Destination::Window,
        "http" | "https" => Destination::Browser,
        _ => Destination::Nowhere,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_destination(address: &str, expected: Destination) {
        assert_eq!(destination(address, 8420), expected, "{address}");
    }

    #[test]
    fn app_pages_stay_in_the_window() {
        assert_destination(&app_address(8420), Destination::Window);
        assert_destination("http://localhost:8420/#/reel/abc", Destination::Window);
    }

    #[test]
    fn only_a_screen_of_the_app_has_an_address() {
        assert_eq!(
            screen_address(8420, "#/reel/abc").as_deref(),
            Some("http://localhost:8420/#/reel/abc")
        );
        for other in ["", "/", "https://exemple.fr/", "@exemple.fr/#/"] {
            assert_eq!(screen_address(8420, other), None, "{other}");
        }
    }

    #[test]
    fn websites_open_in_the_browser() {
        assert_destination("https://www.instagram.com/reel/abc/", Destination::Browser);
        assert_destination("http://localhost:8421/", Destination::Browser);
        assert_destination("https://localhost:8420/", Destination::Browser);
        assert_destination("http://localhost.example:8420/", Destination::Browser);
        assert_destination("http://user@localhost:8420/", Destination::Browser);
    }

    #[test]
    fn anything_else_is_refused() {
        for address in [
            "",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "about:blank",
            "/reel",
        ] {
            assert_destination(address, Destination::Nowhere);
        }
    }
}
