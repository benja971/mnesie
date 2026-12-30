//! La recherche seule, dans une petite fenêtre qu'un raccourci du bureau ouvre et referme.
//!
//! Elle est cachée, jamais fermée : elle revient sans attendre, et ce qui vient d'être copié
//! reste collable. Sous Wayland, le presse-papiers disparaît avec le programme qui l'a rempli.

use gtk::prelude::*;
use gtk::{gdk, glib};
use webkit6::prelude::*;

use crate::{LOG_DOMAIN, link, window};

const NAME: &str = "search";
const SCREEN: &str = "#/recherche-rapide";
/// Nom que la page connaît : elle y envoie l'écran à montrer, ou rien pour s'effacer.
const CHANNEL: &str = "mnesie";
const SIZE: (i32, i32) = (840, 540);

pub(crate) fn toggle(app: &gtk::Application, port: u16) {
    let known = app
        .windows()
        .into_iter()
        .find(|window| window.widget_name() == NAME);
    match known {
        Some(window) if window.is_visible() => window.set_visible(false),
        Some(window) => window.present(),
        None => match build(app, port) {
            Some(window) => window.present(),
            None => window::present(app, port),
        },
    }
}

fn build(app: &gtk::Application, port: u16) -> Option<gtk::ApplicationWindow> {
    let address = link::screen_address(port, SCREEN)?;
    let view = window::web_view(&webkit6::NetworkSession::new_ephemeral());
    view.set_background_color(&gdk::RGBA::TRANSPARENT);
    let screens = window::screens(&view, port);
    screens.set_size_request(SIZE.0, SIZE.1);
    // D'une taille fixe, elle flotte au centre, même là où les fenêtres se rangent en tuiles.
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Recherche Mnésie")
        .name(NAME)
        .decorated(false)
        .resizable(false)
        .hide_on_close(true)
        .child(&screens)
        .build();
    // Cachée, elle garde sa page jusqu'à l'arrêt de Mnésie.
    app.connect_shutdown(glib::clone!(
        #[weak]
        view,
        move |_| window::stop(&view)
    ));
    listen(&view, &window, port);
    window::follow_links(&window, &view, port);
    // Un clic ailleurs la referme, comme un menu.
    window.connect_is_active_notify(|window| {
        if !window.is_active() {
            window.set_visible(false);
        }
    });
    // L'écran d'attente n'a pas de page pour traiter Échap.
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key == gdk::Key::Escape {
                window.set_visible(false);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    window.add_controller(keys);
    view.load_uri(&address);
    view.grab_focus();
    Some(window)
}

fn listen(view: &webkit6::WebView, window: &gtk::ApplicationWindow, port: u16) {
    let Some(manager) = view.user_content_manager() else {
        return;
    };
    manager.connect_script_message_received(
        Some(CHANNEL),
        glib::clone!(
            #[weak]
            window,
            move |_, message| {
                let address = link::screen_address(port, &message.to_str());
                if let (Some(address), Some(app)) = (address, window.application()) {
                    window::present_screen(&app, port, &address);
                }
                window.set_visible(false);
            }
        ),
    );
    if !manager.register_script_message_handler(CHANNEL, None) {
        glib::g_warning!(LOG_DOMAIN, "la recherche ne peut pas parler à la fenêtre");
    }
}
