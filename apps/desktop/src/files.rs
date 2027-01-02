//! Fichiers déposés n'importe où dans la fenêtre.
//!
//! GTK les reçoit à la place de la page : `WebKitGTK` ne lui en donne aucun
//! (<https://bugs.webkit.org/show_bug.cgi?id=323277>). La page montre le dépôt et choisit ce
//! qu'elle garde. La fenêtre en pose alors une copie là où `mnesie serve` sait la lire, et ne
//! rend que l'identifiant du dépôt, jamais un chemin.

use std::cell::{Cell, RefCell};
use std::fs::DirBuilder;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use webkit6::javascriptcore::{Context, Value};
use webkit6::prelude::*;

use crate::LOG_DOMAIN;

/// Nom que la page connaît : elle y envoie le rang des fichiers à garder.
const CHANNEL: &str = "files";
const ATTRIBUTES: &str = "standard::type,standard::size";

struct Dropped {
    file: gio::File,
    name: String,
    /// Absents pendant le glissement, et pour un fichier qu'on ne peut pas lire.
    info: Option<gio::FileInfo>,
}

impl Dropped {
    fn new(file: gio::File) -> Self {
        let name = file
            .basename()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Self {
            file,
            name,
            info: None,
        }
    }
}

/// Ce que la page apprend, dans l'événement `mnesie-files`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Over,
    Leave,
    Drop,
}

impl Step {
    const fn name(self) -> &'static str {
        match self {
            Self::Over => "over",
            Self::Leave => "leave",
            Self::Drop => "drop",
        }
    }
}

type Last = Rc<RefCell<Vec<gio::File>>>;

/// Reçoit les fichiers déposés sur `window`, tant que l'app est affichée dans `view`.
pub(crate) fn receive(window: &impl IsA<gtk::Widget>, view: &webkit6::WebView) {
    let last = Last::default();
    // GTK annonce aussi la sortie après un dépôt : la page attend alors la suite.
    let is_dropped = Rc::new(Cell::new(false));
    let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    // Avant la page, qui prendrait le dépôt sans rien pouvoir en lire.
    target.set_propagation_phase(gtk::PropagationPhase::Capture);
    // Les noms sont connus pendant le glissement.
    target.set_preload(true);
    target.connect_accept(glib::clone!(
        #[weak]
        view,
        #[upgrade_or]
        false,
        move |_, drop| {
            view.is_mapped() && drop.formats().contains_type(gdk::FileList::static_type())
        }
    ));
    target.connect_value_notify(glib::clone!(
        #[weak]
        view,
        move |target| {
            if let Some(list) = target.value_as::<gdk::FileList>() {
                let files: Vec<_> = list.files().into_iter().map(Dropped::new).collect();
                tell(&view, Step::Over, &files);
            }
        }
    ));
    target.connect_leave(glib::clone!(
        #[weak]
        view,
        #[strong]
        is_dropped,
        move |_| {
            if !is_dropped.take() {
                tell(&view, Step::Leave, &[]);
            }
        }
    ));
    target.connect_drop(glib::clone!(
        #[weak]
        view,
        #[strong]
        last,
        #[upgrade_or]
        false,
        move |_, value, _, _| {
            let Ok(value) = value.get::<gdk::FileList>() else {
                return false;
            };
            is_dropped.set(true);
            let files = value.files();
            last.replace(files.clone());
            glib::spawn_future_local(async move {
                let mut dropped = Vec::new();
                for mut file in files.into_iter().map(Dropped::new) {
                    file.info = file
                        .file
                        .query_info_future(
                            ATTRIBUTES,
                            gio::FileQueryInfoFlags::NONE,
                            glib::Priority::DEFAULT,
                        )
                        .await
                        .ok();
                    dropped.push(file);
                }
                tell(&view, Step::Drop, &dropped);
            });
            true
        }
    ));
    window.add_controller(target);
    answer(view, last);
}

fn tell(view: &webkit6::WebView, step: Step, files: &[Dropped]) {
    let Some(detail) = describe(step, files) else {
        glib::g_warning!(LOG_DOMAIN, "dépôt de fichiers non transmis à la page");
        return;
    };
    let script = format!("dispatchEvent(new CustomEvent('mnesie-files', {{ detail: {detail} }}))");
    view.evaluate_javascript(&script, None, None, gio::Cancellable::NONE, |result| {
        if let Err(error) = result {
            glib::g_warning!(LOG_DOMAIN, "dépôt de fichiers : {error}");
        }
    });
}

/// `{ step, files: [{ name, size, isFolder }] }`, en JSON : un nom de fichier contient ce qu'il veut.
fn describe(step: Step, files: &[Dropped]) -> Option<glib::GString> {
    let context = Context::new();
    let empty = || Value::from_json(&context, "{}");
    let list = files
        .iter()
        .map(|file| {
            let node = empty();
            node.object_set_property("name", &Value::new_string(&context, Some(&file.name)));
            if let Some(info) = &file.info {
                let is_folder = info.file_type() == gio::FileType::Directory;
                node.object_set_property("isFolder", &Value::new_boolean(&context, is_folder));
                // Le JSON n'a qu'une sorte de nombre.
                let size = Value::from_json(&context, &info.size().to_string());
                node.object_set_property("size", &size);
            }
            node
        })
        .collect::<Vec<_>>();
    let detail = empty();
    detail.object_set_property("step", &Value::new_string(&context, Some(step.name())));
    detail.object_set_property("files", &Value::new_array_from_garray(&context, &list));
    detail.to_json(0)
}

/// Copie les fichiers que la page garde du dernier dépôt, et lui rend son identifiant.
fn answer(view: &webkit6::WebView, last: Last) {
    let Some(manager) = view.user_content_manager() else {
        return;
    };
    manager.connect_script_message_with_reply_received(Some(CHANNEL), move |_, message, reply| {
        let kept = kept(message, last.take());
        if kept.is_empty() {
            reply.return_error_message("Ces fichiers ne sont plus là. Dépose-les de nouveau.");
            return true;
        }
        let (reply, context) = (reply.clone(), message.context());
        glib::spawn_future_local(async move {
            match (copy(&kept).await, context) {
                (Ok(id), Some(context)) => {
                    reply.return_value(&Value::new_string(&context, Some(&id)));
                }
                (Ok(_), None) => reply.return_error_message("La page a changé."),
                (Err(error), _) => {
                    glib::g_warning!(LOG_DOMAIN, "copie des fichiers déposés : {error}");
                    reply.return_error_message(
                        "Les fichiers n'ont pas pu être copiés. Vérifie qu'ils existent encore et qu'il reste de la place.",
                    );
                }
            }
        });
        true
    });
    if !manager.register_script_message_handler_with_reply(CHANNEL, None) {
        glib::g_warning!(LOG_DOMAIN, "la page ne peut pas recevoir de fichiers");
    }
}

fn kept(ranks: &Value, files: Vec<gio::File>) -> Vec<gio::File> {
    let mut asked = Vec::new();
    for index in 0.. {
        match ranks.object_get_property_at_index(index) {
            Some(rank) if rank.is_number() => asked.push(rank.to_int32()),
            _ => break,
        }
    }
    files
        .into_iter()
        .zip(0..)
        .filter(|(_, rank)| asked.contains(rank))
        .map(|(file, _)| file)
        .collect()
}

#[expect(clippy::future_not_send, reason = "GTK ne vit que sur son fil")]
async fn copy(files: &[gio::File]) -> Result<glib::GString, glib::Error> {
    let id = glib::uuid_string_random();
    let directory = root().join(&id);
    for (rank, file) in files.iter().enumerate() {
        // Deux fichiers déposés peuvent porter le même nom.
        let place = directory.join(rank.to_string());
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&place)
            .map_err(|error| glib::Error::new(gio::IOErrorEnum::Failed, &error.to_string()))?;
        let name = file.basename().unwrap_or_else(|| "Document".into());
        let (copying, _) = file.copy_future(
            &gio::File::for_path(place.join(name)),
            gio::FileCopyFlags::NONE,
            glib::Priority::DEFAULT,
        );
        copying.await?;
    }
    Ok(id)
}

/// `mnesie serve` lit ce même dossier : voir `apps/mnesie/src/agent/dropped_files.rs`.
fn root() -> PathBuf {
    glib::user_data_dir().join("mnesie").join("drops")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(path: &str) -> gio::File {
        gio::File::for_path(path)
    }

    /// `JavaScriptCore` plante parfois quand deux fils le démarrent en même temps. L'app n'en a
    /// qu'un : ces vérifications partagent donc un seul test.
    #[test]
    fn files_go_to_the_page_and_back() {
        a_file_name_cannot_leave_the_message();
        only_the_files_the_page_asks_for_are_kept();
    }

    fn a_file_name_cannot_leave_the_message() {
        let name = "'}));alert(1);<b>\"é.pdf";
        let files = [Dropped::new(at(&format!("/tmp/{name}")))];
        let content = describe(Step::Over, &files).unwrap_or_default();
        let read = Value::from_json(&Context::new(), &content);
        let first = read
            .object_get_property("files")
            .and_then(|files| files.object_get_property_at_index(0))
            .and_then(|file| file.object_get_property("name"));
        assert_eq!(first.map(|name| name.to_str()).as_deref(), Some(name));
        assert!(content.contains("\"step\":\"over\""), "{content}");
    }

    fn only_the_files_the_page_asks_for_are_kept() {
        let context = Context::new();
        for (asked, expected) in [
            ("[0,2]", vec!["/a", "/c"]),
            ("[]", vec![]),
            ("[9,-1]", vec![]),
            ("\"/etc/passwd\"", vec![]),
            ("null", vec![]),
        ] {
            let files = vec![at("/a"), at("/b"), at("/c")];
            let paths: Vec<_> = kept(&Value::from_json(&context, asked), files)
                .iter()
                .filter_map(gio::File::path)
                .collect();
            let expected: Vec<_> = expected.into_iter().map(PathBuf::from).collect();
            assert_eq!(paths, expected, "{asked}");
        }
    }
}
