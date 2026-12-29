//! Variables que le lanceur de Scriptor pose pour lui-même, et qu'un autre programme ne doit
//! pas recevoir.

use std::ffi::OsString;

/// Pilote graphique du paquet, et réglages de `GTK`, `GLib` et `WebKitGTK` dans l'`AppImage`.
const OWN_VARIABLES: [&str; 6] = [
    "LIBGL_DRIVERS_PATH",
    "GBM_BACKENDS_PATH",
    "__EGL_VENDOR_LIBRARY_FILENAMES",
    "GSK_RENDERER",
    "GIO_LAUNCH_DESKTOP",
    "WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS",
];
/// Début des chemins de l'`AppImage`, que Scriptor est seul à pouvoir suivre.
const BUNDLE: &str = "/proc/self/fd/";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Change {
    Set(String),
    Unset,
}

/// Ce qu'il faut changer dans `variables` avant de lancer un autre programme.
pub(crate) fn for_other_programs(
    variables: impl Iterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, Change)> {
    variables
        .filter_map(|(name, value)| {
            if OWN_VARIABLES.iter().any(|own| name == *own) {
                return Some((name, Change::Unset));
            }
            let value = value.to_str()?;
            if !value.contains(BUNDLE) {
                return None;
            }
            let kept: Vec<_> = value
                .split(':')
                .filter(|path| !path.starts_with(BUNDLE))
                .collect();
            let change = if kept.is_empty() {
                Change::Unset
            } else {
                Change::Set(kept.join(":"))
            };
            Some((name, change))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(name: &str, value: &str) -> Option<Change> {
        for_other_programs(std::iter::once((name.into(), value.into())))
            .pop()
            .map(|(_, change)| change)
    }

    #[test]
    fn own_settings_are_removed() {
        assert_eq!(change("GSK_RENDERER", "gl"), Some(Change::Unset));
        assert_eq!(
            change("LIBGL_DRIVERS_PATH", "/nix/store/mesa/lib/dri"),
            Some(Change::Unset)
        );
    }

    #[test]
    fn bundle_paths_are_taken_out_of_lists() {
        assert_eq!(
            change(
                "XDG_DATA_DIRS",
                "/proc/self/fd/99/gtk/share:/usr/local/share:/usr/share"
            ),
            Some(Change::Set("/usr/local/share:/usr/share".to_owned()))
        );
    }

    #[test]
    fn a_variable_with_only_bundle_paths_is_removed() {
        assert_eq!(
            change("GDK_PIXBUF_MODULE_FILE", "/proc/self/fd/99/loaders.cache"),
            Some(Change::Unset)
        );
    }

    #[test]
    fn the_rest_is_untouched() {
        assert_eq!(
            change("XDG_DATA_DIRS", "/nix/store/gtk/share:/usr/share"),
            None
        );
        assert_eq!(change("LANG", "fr_FR.UTF-8"), None);
    }
}
