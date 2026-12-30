//! Fenêtre de Mnésie sur le PC.
//!
//! Elle affiche l'app servie par `mnesie serve`, sans navigateur ni copie des écrans.
//! GTK garantit une seule instance : relancer Mnésie ramène la fenêtre ouverte, et
//! `--search` ouvre ou referme la petite fenêtre de recherche.

mod clipboard;
mod environment;
mod files;
mod frame;
mod link;
mod search;
mod size;
mod waiting;
mod window;

use std::cell::Cell;
use std::ops::ControlFlow;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use crate::environment::Change;

/// Nom de l'app pour le bureau : fichier `.desktop`, icône, regroupement des fenêtres.
const APP_ID: &str = "dev.niddam.mnesie";
const LOG_DOMAIN: &str = "mnesie-desktop";
/// Port par défaut de `mnesie serve`.
const DEFAULT_PORT: u16 = 8420;
const SEARCH: &str = "search";

fn main() -> glib::ExitCode {
    // Sous X11, la fenêtre prend ce nom ; sous Wayland, celui de l'application.
    glib::set_prgname(Some(APP_ID));
    let app = gtk::Application::builder().application_id(APP_ID).build();
    let port = Rc::new(Cell::new(DEFAULT_PORT));
    let starts_with_search = Rc::new(Cell::new(false));
    app.add_main_option(
        "port",
        glib::Char::from(0),
        glib::OptionFlags::NONE,
        glib::OptionArg::Int,
        "Port de `mnesie serve` sur ce PC",
        Some("PORT"),
    );
    app.add_main_option(
        "search",
        glib::Char::from(0),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Ouvre ou referme la recherche, seule dans une petite fenêtre",
        None,
    );
    app.connect_handle_local_options(glib::clone!(
        #[strong]
        port,
        #[strong]
        starts_with_search,
        move |app, options| {
            if options.contains("search") {
                if let Err(error) = app.register(gio::Cancellable::NONE) {
                    return refuse(&error.to_string());
                }
                if app.is_remote() {
                    app.activate_action(SEARCH, None);
                    return ControlFlow::Break(glib::ExitCode::SUCCESS);
                }
                starts_with_search.set(true);
            }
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
    app.connect_startup(glib::clone!(
        #[strong]
        port,
        move |app| {
            gtk::Window::set_default_icon_name(APP_ID);
            window::ensure_text_size();
            window::apply_theme();
            window::set_shortcuts(app);
            let port = Rc::clone(&port);
            app.add_action_entries([
                gio::ActionEntry::builder(SEARCH)
                    .activate(move |app: &gtk::Application, _, _| search::toggle(app, port.get()))
                    .build(),
                gio::ActionEntry::builder("quit")
                    .activate(|app: &gtk::Application, _, _| window::quit(app))
                    .build(),
            ]);
        }
    ));
    app.connect_activate(move |app| {
        if starts_with_search.take() {
            search::toggle(app, port.get());
        } else {
            window::present(app, port.get());
        }
    });
    app.run()
}

fn refuse(reason: &str) -> ControlFlow<glib::ExitCode> {
    glib::g_warning!(LOG_DOMAIN, "option refusée : {reason}");
    ControlFlow::Break(glib::ExitCode::FAILURE)
}

/// Ouvre une adresse web dans le navigateur de l'utilisateur, avec son environnement à lui.
fn open_in_browser(window: &gtk::ApplicationWindow, address: &str) {
    let context = RootExt::display(window).app_launch_context();
    for (name, change) in environment::for_other_programs(std::env::vars_os()) {
        match change {
            Change::Set(value) => context.setenv(name, value),
            Change::Unset => context.unsetenv(name),
        }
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
