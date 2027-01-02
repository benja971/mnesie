//! La fenêtre : la vue web, ses liens, ses raccourcis et l'attente du service local.

use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use webkit6::prelude::*;
use webkit6::{ContextMenuAction, NetworkError, PolicyDecisionType, WebProcessTerminationReason};

use crate::link::{self, Destination};
use crate::{LOG_DOMAIN, clipboard, files, frame, open_in_browser, size, waiting};

const MAIN: &str = "main";
const CLOSING: &str = "closing";
const APP: &str = "app";
const WAITING: &str = "waiting";
const CRASHED: &str = "crashed";
const RETRY_DELAY: Duration = Duration::from_secs(1);
const SAVE_DELAY: Duration = Duration::from_secs(2);
const ZOOM_STEP: f64 = 1.1;
const ZOOM_RANGE: (f64, f64) = (0.5, 3.0);

/// Raccourcis de la fenêtre. Ceux de l'app (Ctrl K, flèches, lettres) restent dans la page.
const SHORTCUTS: &[(&str, &[&str])] = &[
    ("app.quit", &["<Ctrl>q"]),
    ("window.close", &["<Ctrl>w"]),
    ("win.reload", &["<Ctrl>r", "F5"]),
    ("win.fullscreen", &["F11"]),
    (
        "win.zoom-in",
        &["<Ctrl>plus", "<Ctrl>equal", "<Ctrl>KP_Add"],
    ),
    ("win.zoom-out", &["<Ctrl>minus", "<Ctrl>KP_Subtract"]),
    ("win.zoom-reset", &["<Ctrl>0", "<Ctrl>KP_0"]),
];

pub(crate) fn apply_theme() {
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(true);
    }
    if let Some(display) = gdk::Display::default() {
        let style = gtk::CssProvider::new();
        style.load_from_string(include_str!("window.css"));
        gtk::style_context_add_provider_for_display(
            &display,
            &style,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

pub(crate) fn set_shortcuts(app: &gtk::Application) {
    for (action, keys) in SHORTCUTS {
        app.set_accels_for_action(action, keys);
    }
}

/// La fenêtre principale, quand elle est ouverte.
fn find(app: &gtk::Application) -> Option<gtk::Window> {
    app.windows()
        .into_iter()
        .find(|window| window.widget_name() == MAIN)
}

fn view_of(window: &gtk::Window) -> Option<webkit6::WebView> {
    window
        .child()
        .and_downcast::<gtk::Overlay>()?
        .child()
        .and_downcast::<gtk::Stack>()?
        .child_by_name(APP)
        .and_downcast()
}

/// Donne une taille de texte à GTK quand le bureau n'en annonce pas (-1, sous un Wayland sans
/// réglages) : `WebKitGTK` en tire le zoom des vues, et la deuxième resterait vide.
pub(crate) fn ensure_text_size() {
    if let Some(settings) = gtk::Settings::default()
        && settings.gtk_xft_dpi() <= 0
    {
        settings.set_gtk_xft_dpi(96 * 1024);
    }
}

/// Arrête Mnésie, avec sa recherche cachée. La fenêtre fermée d'abord retient sa taille et la
/// note en cours.
pub(crate) fn quit(app: &gtk::Application) {
    let Some(window) = find(app) else {
        app.quit();
        return;
    };
    window.connect_destroy(glib::clone!(
        #[weak]
        app,
        move |_| app.quit()
    ));
    window.close();
}

/// Ramène la fenêtre principale devant, ou l'ouvre.
pub(crate) fn present(app: &gtk::Application, port: u16) {
    find(app)
        .unwrap_or_else(|| build(app, port, &link::app_address(port)))
        .present();
}

/// Ramène la fenêtre principale devant, sur cet écran de l'app.
pub(crate) fn present_screen(app: &gtk::Application, port: u16, address: &str) {
    let window = find(app).unwrap_or_else(|| build(app, port, address));
    if let Some(view) = view_of(&window)
        && view.uri().is_none_or(|current| current != address)
    {
        view.load_uri(address);
    }
    window.present();
}

/// Détruit la fenêtre, déjà cachée, une fois la note en cours de frappe enregistrée par la page.
/// Une page qui ne répond pas ne retient pas la fermeture.
fn close_once_saved(window: gtk::ApplicationWindow, view: webkit6::WebView) {
    glib::spawn_future_local(async move {
        let saved = view.call_async_javascript_function_future(
            "await globalThis.saveNotes?.()",
            None,
            None,
            None,
        );
        if glib::future_with_timeout(SAVE_DELAY, saved).await.is_err() {
            glib::g_warning!(LOG_DOMAIN, "la page n'a pas fini d'enregistrer à temps");
        }
        stop(&view);
        window.destroy();
    });
}

/// Arrête la page d'une vue qui va disparaître. Laissée à elle-même, elle finit d'abord ce
/// qu'elle dessine, et son processus reste parfois plus de 30 s après la fenêtre.
pub(crate) fn stop(view: &webkit6::WebView) {
    view.terminate_web_process();
}

/// La vue de l'app et les écrans qui la remplacent quand elle ne peut pas s'afficher.
pub(crate) fn screens(view: &webkit6::WebView, port: u16) -> gtk::Stack {
    let screens = gtk::Stack::new();
    screens.add_named(view, Some(APP));
    let no_answer = format!(
        "Le service local n'est pas joignable sur localhost:{port}.\n\
         La bibliothèque s'ouvrira dès qu'il aura démarré.\n\
         Si Scriptor, son ancien nom, tourne encore sur ce PC, ferme-le puis relance Mnésie."
    );
    screens.add_named(
        &waiting::screen("Mnésie ne répond pas encore", &no_answer),
        Some(WAITING),
    );
    screens.add_named(
        &waiting::screen("L'affichage s'est arrêté", "Il redémarre tout seul."),
        Some(CRASHED),
    );
    wait_for_service(view, &screens, port);
    trim_context_menu(view);
    screens
}

fn build(app: &gtk::Application, port: u16, address: &str) -> gtk::Window {
    let view = web_view(&kept_session());
    let screens = screens(&view, port);
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Mnésie")
        .name(MAIN)
        .width_request(360)
        .height_request(320)
        .build();
    frame::wrap(&window, &view, &screens);
    size::restore(&window);
    window.connect_close_request(glib::clone!(
        #[weak]
        view,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |window| {
            size::save(window);
            // Sans son nom, une nouvelle ouverture de Mnésie ne ramène pas cette fenêtre.
            window.set_widget_name(CLOSING);
            window.set_visible(false);
            close_once_saved(window.clone(), view);
            glib::Propagation::Stop
        }
    ));
    add_actions(&window, &view);
    follow_links(&window, &view, port);
    files::receive(&window, &view);
    view.load_uri(address);
    view.grab_focus();
    window.upcast()
}

/// Garde sur le disque les réglages de la page, comme l'affichage en grille.
fn kept_session() -> webkit6::NetworkSession {
    let within = |directory: std::path::PathBuf| {
        let path = directory.join("mnesie").join("fenetre");
        path.to_str().map(str::to_owned)
    };
    let data = within(glib::user_state_dir());
    let cache = within(glib::user_cache_dir());
    webkit6::NetworkSession::new(data.as_deref(), cache.as_deref())
}

pub(crate) fn web_view(session: &webkit6::NetworkSession) -> webkit6::WebView {
    // L'app est locale : aucun proxy ne doit la voir passer.
    session.set_proxy_settings(webkit6::NetworkProxyMode::NoProxy, None);
    // Un clic sur une couverture lance la vidéo avec le son.
    let policies = webkit6::WebsitePolicies::builder()
        .autoplay(webkit6::AutoplayPolicy::Allow)
        .build();
    let view = webkit6::WebView::builder()
        .network_session(session)
        .website_policies(&policies)
        .build();
    // Pas de page blanche avant le premier affichage.
    view.set_background_color(&gdk::RGBA::new(0.035, 0.039, 0.043, 1.0));
    clipboard::listen(&view);
    view
}

fn add_actions(window: &gtk::ApplicationWindow, view: &webkit6::WebView) {
    let on_view = |name: &str, act: fn(&webkit6::WebView)| {
        gio::ActionEntry::builder(name)
            .activate(glib::clone!(
                #[weak]
                view,
                move |_: &gtk::ApplicationWindow, _, _| act(&view)
            ))
            .build()
    };
    let fullscreen = gio::ActionEntry::builder("fullscreen")
        .activate(|window: &gtk::ApplicationWindow, _, _| {
            window.set_fullscreened(!window.is_fullscreen());
        })
        .build();
    window.add_action_entries([
        on_view("reload", WebViewExt::reload),
        on_view("zoom-in", |view| zoom(view, ZOOM_STEP)),
        on_view("zoom-out", |view| zoom(view, ZOOM_STEP.recip())),
        on_view("zoom-reset", |view| view.set_zoom_level(1.0)),
        fullscreen,
    ]);
}

fn zoom(view: &webkit6::WebView, factor: f64) {
    let (smallest, largest) = ZOOM_RANGE;
    view.set_zoom_level((view.zoom_level() * factor).clamp(smallest, largest));
}

/// Garde l'app dans la fenêtre et confie les autres sites au navigateur.
pub(crate) fn follow_links(window: &gtk::ApplicationWindow, view: &webkit6::WebView, port: u16) {
    view.connect_decide_policy(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        false,
        move |_, decision, kind| {
            let Some(navigation) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>()
            else {
                return false;
            };
            let address = navigation
                .navigation_action()
                .and_then(|action| action.request())
                .and_then(|request| request.uri())
                .unwrap_or_default();
            match link::destination(&address, port) {
                Destination::Window if kind == PolicyDecisionType::NavigationAction => {
                    return false;
                }
                // Une seconde fenêtre sur l'app n'existe pas.
                Destination::Window => {}
                Destination::Browser => open_in_browser(&window, &address),
                Destination::Nowhere => {
                    glib::g_warning!(LOG_DOMAIN, "adresse refusée : {address}");
                }
            }
            decision.ignore();
            true
        }
    ));
}

/// Attend `mnesie serve` : au démarrage du PC, la fenêtre peut s'ouvrir avant lui.
fn wait_for_service(view: &webkit6::WebView, screens: &gtk::Stack, port: u16) {
    let retry = glib::clone!(
        #[weak]
        view,
        #[weak]
        screens,
        move |screen: &str, address: String| {
            screens.set_visible_child_name(screen);
            glib::timeout_add_local_once(
                RETRY_DELAY,
                glib::clone!(
                    #[weak]
                    view,
                    move || view.load_uri(&address)
                ),
            );
        }
    );
    view.connect_load_changed(glib::clone!(
        #[weak]
        screens,
        move |view, event| {
            if event == webkit6::LoadEvent::Committed {
                screens.set_visible_child_name(APP);
                // L'écran d'attente avait pris le clavier.
                view.grab_focus();
            }
        }
    ));
    view.connect_load_failed(glib::clone!(
        #[strong]
        retry,
        move |_, _, address, error| {
            // Un lien confié au navigateur ou un rechargement interrompu ne sont pas des pannes.
            let is_down = error
                .kind::<NetworkError>()
                .is_none_or(|kind| kind != NetworkError::Cancelled)
                && !error.is::<webkit6::PolicyError>();
            if is_down {
                retry(WAITING, address.to_owned());
            }
            true
        }
    ));
    view.connect_web_process_terminated(move |view, reason| {
        if reason == WebProcessTerminationReason::TerminatedByApi {
            return;
        }
        glib::g_warning!(LOG_DOMAIN, "la vue web s'est arrêtée : {reason:?}");
        let address = view
            .uri()
            .map_or_else(|| link::app_address(port), Into::into);
        retry(CRASHED, address);
    });
}

/// Ne garde du menu contextuel que ce qui sert ici : ni téléchargement, ni nouvelle fenêtre.
fn trim_context_menu(view: &webkit6::WebView) {
    const KEPT: &[ContextMenuAction] = &[
        ContextMenuAction::Copy,
        ContextMenuAction::Cut,
        ContextMenuAction::Paste,
        ContextMenuAction::Delete,
        ContextMenuAction::SelectAll,
        ContextMenuAction::CopyLinkToClipboard,
        ContextMenuAction::CopyImageToClipboard,
    ];
    view.connect_context_menu(|_, menu, _| {
        for item in menu.items() {
            if !KEPT.contains(&item.stock_action()) {
                menu.remove(&item);
            }
        }
        menu.n_items() == 0
    });
}
