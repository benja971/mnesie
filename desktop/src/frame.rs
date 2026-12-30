//! Le cadre de la fenêtre. La page monte jusqu'en haut : les boutons sont posés dessus, et son
//! en-tête sert à déplacer la fenêtre.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use webkit6::prelude::*;

use crate::LOG_DOMAIN;

/// Nom que la page connaît : elle y dit qu'on a saisi son en-tête.
const CHANNEL: &str = "frame";
const BUTTONS: [&str; 3] = ["minimize", "maximize", "close"];
const BUTTON_WIDTH: usize = 30;
const MARGIN: usize = 8;

/// Un appui de la souris dans la fenêtre, qu'un déplacement de la fenêtre peut reprendre.
struct Press {
    device: gdk::Device,
    x: f64,
    y: f64,
    time: u32,
}

/// Les boutons que le bureau demande, tous à droite : à gauche, ils couvriraient le logo.
fn buttons(layout: &str) -> Vec<&'static str> {
    BUTTONS
        .into_iter()
        .filter(|button| {
            layout
                .split([',', ':'])
                .any(|asked| asked.trim() == *button)
        })
        .collect()
}

/// Pose les boutons de la fenêtre sur `screens`, et laisse la page la déplacer.
pub(crate) fn wrap(window: &gtk::ApplicationWindow, view: &webkit6::WebView, screens: &gtk::Stack) {
    let layout = gtk::Settings::default().and_then(|settings| settings.gtk_decoration_layout());
    let shown = buttons(layout.as_deref().unwrap_or("close"));
    let controls = gtk::WindowControls::builder()
        .side(gtk::PackType::End)
        .decoration_layout(format!(":{}", shown.join(",")))
        .halign(gtk::Align::End)
        .valign(gtk::Align::Start)
        .build();
    let overlay = gtk::Overlay::builder().child(screens).build();
    overlay.add_overlay(&controls);
    // Une barre de titre vide : GTK garde les bords et les ombres sans dessiner la sienne.
    let none = gtk::Box::builder().visible(false).build();
    window.set_titlebar(Some(&none));
    window.set_child(Some(&overlay));
    leave_room(view, shown.len());
    let press = watch_presses(window);
    listen(window, view, &press);
}

/// Dit à la page qu'elle est dans la fenêtre, et la place que prennent les boutons.
fn leave_room(view: &webkit6::WebView, count: usize) {
    let width = if count == 0 {
        0
    } else {
        count.saturating_mul(BUTTON_WIDTH).saturating_add(MARGIN)
    };
    let script = format!(
        "document.documentElement.dataset.window = '';\
         document.documentElement.style.setProperty('--window', '{width}px');"
    );
    if let Some(manager) = view.user_content_manager() {
        manager.add_script(&webkit6::UserScript::new(
            &script,
            webkit6::UserContentInjectedFrames::TopFrame,
            webkit6::UserScriptInjectionTime::Start,
            &[],
            &[],
        ));
    }
}

/// Retient le dernier appui. La page le reçoit aussi.
fn watch_presses(window: &gtk::ApplicationWindow) -> Rc<RefCell<Option<Press>>> {
    let press = Rc::new(RefCell::new(None));
    let clicks = gtk::GestureClick::builder()
        .button(gdk::BUTTON_PRIMARY)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    clicks.connect_pressed(glib::clone!(
        #[strong]
        press,
        move |clicks, _, x, y| {
            let device = clicks.current_event_device();
            let time = clicks.current_event_time();
            press.replace(device.map(|device| Press { device, x, y, time }));
        }
    ));
    window.add_controller(clicks);
    press
}

fn listen(
    window: &gtk::ApplicationWindow,
    view: &webkit6::WebView,
    press: &Rc<RefCell<Option<Press>>>,
) {
    let Some(manager) = view.user_content_manager() else {
        return;
    };
    manager.connect_script_message_received(
        Some(CHANNEL),
        glib::clone!(
            #[weak]
            window,
            #[strong]
            press,
            move |_, message| match message.to_str().as_str() {
                "move" => {
                    if let Some(press) = press.take() {
                        begin_move(&window, &press);
                    }
                }
                "maximize" => window.set_maximized(!window.is_maximized()),
                other => glib::g_warning!(LOG_DOMAIN, "geste inconnu : {other}"),
            }
        ),
    );
    if !manager.register_script_message_handler(CHANNEL, None) {
        glib::g_warning!(LOG_DOMAIN, "la page ne peut pas déplacer la fenêtre");
    }
}

fn begin_move(window: &gtk::ApplicationWindow, press: &Press) {
    if let Some(toplevel) = window.surface().and_downcast::<gdk::Toplevel>() {
        // Les ombres décalent la fenêtre dans sa surface.
        let (left, top) = window.surface_transform();
        toplevel.begin_move(
            &press.device,
            i32::try_from(gdk::BUTTON_PRIMARY).unwrap_or(1),
            press.x + left,
            press.y + top,
            press.time,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_chooses_the_buttons() {
        for (layout, expected) in [
            ("menu:close", vec!["close"]),
            (
                "close,minimize,maximize:",
                vec!["minimize", "maximize", "close"],
            ),
            ("icon:minimize, close", vec!["minimize", "close"]),
            (":", vec![]),
            ("", vec![]),
        ] {
            assert_eq!(buttons(layout), expected, "{layout:?}");
        }
    }
}
