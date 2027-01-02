//! Copie une Fiche avec ses images. Une page web ne peut copier qu'une image à la fois :
//! la fenêtre copie des fichiers, comme un gestionnaire de fichiers.
//!
//! Le presse-papiers porte deux formes, et l'application où l'on colle prend la sienne : un
//! terminal lit le texte, un navigateur prend les fichiers.

use std::path::{Path, PathBuf};

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use webkit6::javascriptcore::Value;
use webkit6::prelude::*;

use crate::LOG_DOMAIN;

/// Nom que la page connaît.
const CHANNEL: &str = "copy";
/// La Fiche, jointe en fichier pour qui ne prend que les fichiers. Chaque copie le remplace.
const TEXT_FILE: &str = "fiche-mnesie.txt";

pub(crate) fn listen(view: &webkit6::WebView) {
    let Some(manager) = view.user_content_manager() else {
        return;
    };
    manager.connect_script_message_with_reply_received(
        Some(CHANNEL),
        glib::clone!(
            #[weak]
            view,
            #[upgrade_or]
            false,
            move |_, message, reply| {
                match copy(&view.clipboard(), message) {
                    Ok(()) => {
                        let done = message
                            .context()
                            .map(|context| Value::new_boolean(&context, true));
                        if let Some(done) = done {
                            reply.return_value(&done);
                        }
                    }
                    Err(error) => reply.return_error_message(error.message()),
                }
                true
            }
        ),
    );
    if !manager.register_script_message_handler_with_reply(CHANNEL, None) {
        glib::g_warning!(LOG_DOMAIN, "la page ne peut pas copier de fichiers");
    }
}

/// `message` : `text`, le texte à coller ; `attached`, le même pour qui reçoit les fichiers ;
/// `images`, leurs chemins.
fn copy(clipboard: &gdk::Clipboard, message: &Value) -> Result<(), glib::Error> {
    let read = |name: &str| {
        message
            .object_get_property(name)
            .filter(Value::is_string)
            .map(|value| value.to_str())
            .ok_or_else(|| glib::Error::new(gio::IOErrorEnum::InvalidData, "message incomplet"))
    };
    let text = read("text")?;
    let file = write(&glib::user_cache_dir().join("mnesie"), &read("attached")?)?;
    let images = message.object_get_property("images");
    let images = (0..)
        .map_while(|index| images.as_ref()?.object_get_property_at_index(index))
        .take_while(Value::is_string)
        .map(|path| PathBuf::from(path.to_str()));
    let files = std::iter::once(file)
        .chain(images)
        .map(gio::File::for_path)
        .collect::<Vec<_>>();
    // Le texte d'abord : une liste de fichiers sait aussi se donner en texte, par ses chemins.
    let content = gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_value(&text.to_value()),
        gdk::ContentProvider::for_value(&gdk::FileList::from_array(&files).to_value()),
    ]);
    clipboard
        .set_content(Some(&content))
        .map_err(|error| glib::Error::new(gio::IOErrorEnum::Failed, &error.to_string()))
}

fn write(directory: &Path, text: &str) -> Result<PathBuf, glib::Error> {
    let path = directory.join(TEXT_FILE);
    std::fs::create_dir_all(directory)
        .and_then(|()| std::fs::write(&path, text))
        .map_err(|error| glib::Error::new(gio::IOErrorEnum::Failed, &error.to_string()))?;
    Ok(path)
}
