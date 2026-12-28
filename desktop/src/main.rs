//! Fenêtre de Scriptor sur le PC.
//!
//! Elle affiche l'app servie par `scriptor serve`, sans navigateur ni copie des écrans.
//! GTK garantit une seule instance : relancer Scriptor ramène la fenêtre ouverte.

mod link;
mod size;
mod waiting;
mod window;

use std::cell::Cell;
use std::ops::ControlFlow;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

/// Nom de l'app pour le bureau : fichier `.desktop`, icône, regroupement des fenêtres.
const APP_ID: &str = "dev.niddam.scriptor";
const LOG_DOMAIN: &str = "scriptor-desktop";
/// Port par défaut de `scriptor serve`.
const DEFAULT_PORT: u16 = 8420;
/// Posées par le lanceur du paquet Nix pour `WebKitGTK`, et pour lui seul.
const GRAPHICS_VARIABLES: [&str; 3] = [
    "LIBGL_DRIVERS_PATH",
    "GBM_BACKENDS_PATH",
    "__EGL_VENDOR_LIBRARY_FILENAMES",
];

fn main() -> glib::ExitCode {
    // Sous X11, la fenêtre prend ce nom ; sous Wayland, celui de l'application.
    glib::set_prgname(Some(APP_ID));
    let app = gtk::Application::builder().application_id(APP_ID).build();
    let port = Rc::new(Cell::new(DEFAULT_PORT));
    app.add_main_option(
        "port",
        glib::Char::from(0),
        glib::OptionFlags::NONE,
        glib::OptionArg::Int,
        "Port de `scriptor serve` sur ce PC",
        Some("PORT"),
    );
    app.connect_handle_local_options(glib::clone!(
        #[strong]
        port,
        move |_, options| {
            match options.lookup::<i32>("port") {
                Ok(None) => ControlFlow::Continue(()),
                Ok(Some(asked)) => u16::try_from(asked).map_or_else(
                    |_| refuse("le port doit être compris entre 0 et 65535"),
                    |asked| {
                        port.set(asked);
                        ControlFlow::Continue(())
                    },
                ),
                Err(error) => refuse(&error.to_string()),
            }
        }
    ));
    app.connect_startup(|app| {
        gtk::Window::set_default_icon_name(APP_ID);
        window::apply_theme();
        window::set_shortcuts(app);
    });
    app.connect_activate(move |app| {
        app.active_window()
            .unwrap_or_else(|| window::build(app, port.get()))
            .present();
    });
    app.run()
}

fn refuse(reason: &str) -> ControlFlow<glib::ExitCode> {
    glib::g_warning!(LOG_DOMAIN, "option --port : {reason}");
    ControlFlow::Break(glib::ExitCode::FAILURE)
}

/// Ouvre une adresse web dans le navigateur de l'utilisateur, avec son pilote graphique à lui.
fn open_in_browser(window: &gtk::ApplicationWindow, address: &str) {
    let context = RootExt::display(window).app_launch_context();
    for name in GRAPHICS_VARIABLES {
        context.unsetenv(name);
    }
    gio::AppInfo::launch_default_for_uri_async(
        address,
        Some(&context),
        gio::Cancellable::NONE,
        glib::clone!(
            #[weak]
            window,
            move |result| {
                if let Err(error) = result {
                    glib::g_warning!(LOG_DOMAIN, "ouverture du navigateur : {error}");
                    gtk::AlertDialog::builder()
                        .message("Le lien ne s'est pas ouvert")
                        .detail("Vérifie qu'un navigateur par défaut est choisi sur ce PC.")
                        .build()
                        .show(Some(&window));
                }
            }
        ),
    );
}
