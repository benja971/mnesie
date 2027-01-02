//! Écran affiché pendant qu'un nouvel essai se prépare.

use gtk::prelude::*;

pub(crate) fn screen(title: &str, detail: &str) -> gtk::WindowHandle {
    let screen = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .spacing(12)
        .build();
    let spinner = gtk::Spinner::builder()
        .spinning(true)
        .width_request(24)
        .height_request(24)
        .margin_bottom(8)
        .build();
    let title = gtk::Label::builder()
        .label(title)
        .css_classes(["waiting-title"])
        .build();
    let detail = gtk::Label::builder()
        .label(detail)
        .justify(gtk::Justification::Center)
        .wrap(true)
        .css_classes(["waiting-detail"])
        .build();
    screen.append(&spinner);
    screen.append(&title);
    screen.append(&detail);
    // Sans la page, tout l'écran sert à déplacer la fenêtre.
    gtk::WindowHandle::builder().child(&screen).build()
}
