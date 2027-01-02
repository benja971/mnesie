//! Échanges avec les téléphones : reçoit les liens partagés, lance leur Capture,
//! puis envoie les Entrées, les miniatures et l'état des Envois.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::mem;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use clap::{Args, Subcommand};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use super::additions;
use super::assistants::{self, Overview};
use super::descriptions::Descriptions;
use super::devices::{self, Kind};
use super::dictations;
use super::entries::{self, Change, Entry, SharedSource, Wording};
use super::sends::{self, Send, SendState, Started};
use super::sessions::Session;
use super::shared_file::{self, Assembly, SharedFile};
use super::{
    StructuredError, background, now_secs, print_json, repository_dir, sha256_bytes, transcriptions,
};
use crate::config::{AiService, Config, config_file_path};
use crate::model::Download;
use crate::relay::{
    self, Address, Client, Delivery, LAPTOP, Pending, Phone, read_private, write_private,
};

const IDLE_WAIT: Duration = Duration::from_secs(25);
/// Pendant une Capture, l'état avance sans nouveau message du téléphone.
const BUSY_WAIT: Duration = Duration::from_secs(3);
const ERROR_DELAY: Duration = Duration::from_secs(15);
/// Un message laissé au Relais est relu après ce délai.
const REREAD_DELAY: Duration = Duration::from_mins(1);
/// Délais avant de relancer une Capture qui échoue ou que l'arrêt du PC a coupée.
const RETRY_DELAYS_SECS: [u64; 2] = [60, 600];
/// Entrées envoyées en même temps à un appareil.
const PARALLEL_DELIVERIES: usize = 8;
/// Une app trop ancienne ignore les réglages : ils repartent, pour qu'elle les ait une fois à jour.
const SETTINGS_REPEAT: Duration = Duration::from_hours(24);
/// Une session active change sans cesse : un téléphone fermé recevrait trop de messages.
const ASSISTANTS_DELAY: Duration = Duration::from_mins(1);
/// Une session ouverte est redite avant que le téléphone la croie finie : voir `LIVE_MS` dans
/// `packages/interface/phone.js`.
const LIVE_REPEAT: Duration = Duration::from_mins(30);
/// Sessions montrées sur un téléphone, les plus récentes.
const PHONE_SESSIONS: usize = 30;
/// Un fichier temporaire plus vieux vient d'un arrêt en plein envoi.
const STALE_TEMPORARY_AGE: Duration = Duration::from_hours(1);

#[derive(Args)]
pub(super) struct SyncCommand {
    /// Fait un seul échange, sans attendre de nouveau message.
    #[arg(long)]
    once: bool,
    /// Lancé par l'app : s'arrête avec le dernier appareil, ou si Mnésie est
    /// désinstallée, et suit ses mises à jour.
    #[arg(long, hide = true, conflicts_with = "once")]
    background: bool,
}

#[derive(Args)]
pub(super) struct DeviceCommand {
    #[command(subcommand)]
    command: DeviceSubcommand,
}

#[derive(Subcommand)]
enum DeviceSubcommand {
    /// Appaire un téléphone ou un navigateur : affiche un QR code à scanner et un
    /// lien à ouvrir. Ils contiennent sa clé.
    Pair { name: String },
    /// Liste les appareils appairés.
    List,
    /// Coupe l'accès d'un appareil.
    Revoke { name: String },
}

pub(super) fn run_device(command: &DeviceCommand) -> Result<()> {
    match &command.command {
        DeviceSubcommand::Pair { name } => {
            let link = Client::connect()?.pair(name)?;
            let code = qrcode::QrCode::new(&link)
                .map_err(|error| anyhow!("preparing the QR code: {error}"))?;
            println!(
                "{}\n\n{link}\n\nScanne le code avec un téléphone, ou ouvre le lien dans le navigateur à relier.\nCe lien donne accès à ta bibliothèque : ne le partage pas.",
                code.render::<qrcode::render::unicode::Dense1x2>().build()
            );
            Ok(())
        }
        DeviceSubcommand::List => {
            let names = relay::phones()?
                .into_iter()
                .map(|phone| phone.name)
                .collect::<Vec<_>>();
            print_json(&json!({"devices": names}))
        }
        DeviceSubcommand::Revoke { name } => {
            Client::connect()?.revoke(name)?;
            print_json(&json!({"revoked": name}))
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum FromPhone {
    Share {
        text: String,
    },
    SharePart {
        share_id: String,
        index: usize,
        data: String,
    },
    ShareFile(SharedFile),
    Retry {
        share_id: String,
    },
    /// Relit la page d'une Entrée déjà gardée.
    Reread {
        record_id: String,
    },
    Annotate {
        #[serde(default)]
        share_id: Option<String>,
        #[serde(default)]
        record_id: Option<String>,
        #[serde(flatten)]
        remark: Remark,
    },
    Resync,
    /// L'Appareil dit comment le reconnaître.
    Device {
        name: String,
        kind: Kind,
    },
    #[serde(other)]
    Unknown,
}

/// La note et le thème donnés sur un téléphone.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Remark {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    /// La personne demande à nettoyer cette note par le modèle distant.
    #[serde(default, skip_serializing_if = "is_false")]
    dictated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    theme: Option<String>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passe une référence"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}

impl Remark {
    /// Ajoute une remarque plus récente. Un champ absent garde sa valeur.
    fn update(&mut self, newer: Self) {
        if newer.note.is_some() {
            self.note = newer.note;
            self.dictated = newer.dictated;
        }
        if newer.theme.is_some() {
            self.theme = newer.theme;
        }
    }

    const fn is_empty(&self) -> bool {
        self.note.is_none() && self.theme.is_none()
    }

    fn change(&self) -> Result<Change<'_>> {
        // Sans modèle distant, personne ne nettoierait cette note.
        let is_tidied = self.dictated && Config::load()?.remote_derive.is_some();
        Ok(Change {
            title: None,
            theme: self.theme.as_deref(),
            note: self.note.as_deref(),
            wording: if is_tidied {
                Wording::Dictated
            } else {
                Wording::Written
            },
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ShareState {
    Queued,
    Running,
    Done,
    Failed,
}

/// Un Envoi reçu d'un téléphone, gardé sur le disque avant son accusé de réception.
#[derive(Debug, Serialize, Deserialize)]
struct Share {
    phone: String,
    /// Vide pour un fichier ou un lien refusé.
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<SharedFile>,
    /// Lien refusé, gardé sur ce PC pour comprendre pourquoi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refused_link: Option<String>,
    record_id: Option<String>,
    /// Relit la page de `record_id`, au lieu de mener à sa Fiche.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_reread: bool,
    /// Capture où mène une relecture : la même si la page n'a pas changé.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    capture_id: Option<String>,
    /// Reçus avant que l'Entrée soit connue.
    #[serde(flatten)]
    remark: Remark,
    /// La note de cet Envoi déjà posée sur l'Entrée : sa version suivante la remplace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    posed_note: Option<String>,
    received_at: u64,
    state: ShareState,
    error: Option<String>,
    /// Lancements déjà faits, le premier compris.
    attempts: usize,
    /// Pas de lancement avant cette date.
    not_before: u64,
    started_at: u64,
}

impl Share {
    fn new(phone: &Phone) -> Self {
        Self {
            phone: phone.name.clone(),
            url: String::new(),
            file: None,
            refused_link: None,
            record_id: None,
            is_reread: false,
            capture_id: None,
            remark: Remark::default(),
            posed_note: None,
            received_at: now_secs(),
            state: ShareState::Queued,
            error: None,
            attempts: 0,
            not_before: 0,
            started_at: 0,
        }
    }

    /// Ce que la Capture doit lire. `None` pour un refus, ou un fichier incomplet.
    fn source(&self) -> Option<&str> {
        self.file.as_ref().map_or_else(
            || Some(self.url.as_str()).filter(|url| !url.is_empty()),
            |file| file.path.as_deref(),
        )
    }

    /// Un lien refusé ne concerne que l'appareil qui l'a envoyé.
    const fn is_shown_everywhere(&self) -> bool {
        self.file.is_some() || !self.url.is_empty()
    }

    fn refuse(&mut self, reason: &str) {
        self.state = ShareState::Failed;
        self.error = Some(reason.to_string());
    }

    fn status(&self, id: &str) -> Value {
        let mut status = json!({
            "share_id": id,
            "state": self.state,
            "record_id": self.record_id,
            "error": self.error,
            "url": self.url,
            "title": self.file.as_ref().map(|file| &file.name),
            "sent_at": self.received_at,
        });
        if self.is_reread
            && let Some(status) = status.as_object_mut()
        {
            status.insert("is_reread".to_string(), json!(true));
            status.insert("capture_id".to_string(), json!(self.capture_id));
        }
        status
    }

    /// La Fiche de ce lien est déjà là.
    fn settle(&mut self, entry_id: String) {
        self.state = ShareState::Done;
        self.error = None;
        self.record_id = Some(entry_id);
        self.annotate();
    }

    fn fail(&mut self, error: String, now: u64) {
        self.error = Some(error);
        let delay = self
            .attempts
            .checked_sub(1)
            .and_then(|index| RETRY_DELAYS_SECS.get(index));
        if let Some(delay) = delay {
            self.state = ShareState::Queued;
            self.not_before = now.saturating_add(*delay);
        } else {
            self.state = ShareState::Failed;
        }
    }

    /// Reprend l'avancement du lot lancé pour ce lien. Rend `true` si la note
    /// gardée vient d'être posée.
    fn follow(&mut self, send: &Send, now: u64) -> bool {
        match send.state {
            SendState::Queued | SendState::Capturing | SendState::Describing => {
                self.state = ShareState::Running;
            }
            SendState::Done => {
                self.state = ShareState::Done;
                self.error = None;
                self.record_id.clone_from(&send.entry_id);
                self.capture_id.clone_from(&send.capture_id);
                return self.annotate();
            }
            SendState::Failed if self.state == ShareState::Running => {
                let failure = send.error.as_ref().map_or_else(
                    || Failure::temporary("La capture a échoué."),
                    Failure::from_error,
                );
                if failure.is_final {
                    self.attempts = usize::MAX;
                }
                self.fail(failure.message, now);
            }
            SendState::Failed => {}
        }
        false
    }
}

impl Share {
    /// Pose la note et le thème gardés, une fois l'Entrée connue.
    fn annotate(&mut self) -> bool {
        let Some(record_id) = &self.record_id else {
            return false;
        };
        let remark = mem::take(&mut self.remark);
        if remark.is_empty() {
            return false;
        }
        let posed = remark.change().and_then(|change| {
            entries::annotate_send(record_id, &change, self.posed_note.as_deref())
        });
        match posed {
            Ok(()) => self.posed_note = remark.note.or_else(|| self.posed_note.take()),
            Err(error) => eprintln!("note de {} ignorée : {error:#}", self.phone),
        }
        true
    }
}

/// Échec d'une Capture, tel que la personne le lit sur son téléphone.
#[derive(Debug, PartialEq, Eq)]
struct Failure {
    message: String,
    /// Une nouvelle tentative échouerait de la même façon.
    is_final: bool,
}

impl Failure {
    fn temporary(message: &str) -> Self {
        Self {
            message: message.to_string(),
            is_final: false,
        }
    }

    fn last(message: &str) -> Self {
        Self {
            message: message.to_string(),
            is_final: true,
        }
    }

    fn from_error(error: &StructuredError) -> Self {
        match error.code.as_str() {
            "web_private_target_refused" => Self::last(entries::PRIVATE_ADDRESS),
            "instagram_profile_private" | "youtube_video_refused" | "web_page_moved" => {
                Self::last(&error.message)
            }
            "web_not_a_page" => Self::last("Cette adresse mène à un fichier, pas à une page web."),
            "web_dns_resolution_failed" => Self::temporary("Le site est introuvable."),
            "web_navigation_failed" => {
                let status = error
                    .message
                    .rsplit(": ")
                    .next()
                    .and_then(|status| status.trim().parse::<u16>().ok());
                match status {
                    Some(status @ (404 | 410)) => {
                        Self::last(&format!("Cette page n'existe pas ou plus ({status})."))
                    }
                    Some(status @ (401 | 402 | 403 | 451)) => {
                        Self::last(&format!("Le site a refusé la lecture ({status})."))
                    }
                    Some(status) => {
                        Self::temporary(&format!("Le site a répondu par une erreur ({status})."))
                    }
                    None => Self::temporary("Le site ne répond pas."),
                }
            }
            _ => Self::temporary(&error.message),
        }
    }
}

type Shares = BTreeMap<String, Share>;

/// Réglages de ce PC à montrer sur un téléphone.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Settings {
    /// Machine qui reçoit ce que ce PC fait lire à un modèle. `None` sans modèle distant.
    model_host: Option<String>,
    /// Absent des réglages envoyés par une version plus ancienne.
    #[serde(default)]
    ai: Option<SharedAi>,
}

/// L'IA de ce PC, telle qu'un téléphone la montre.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SharedAi {
    service: AiService,
    host: String,
    model: String,
    is_on_this_pc: bool,
    #[serde(default)]
    sends_documents: bool,
}

impl Settings {
    fn read() -> Result<Self> {
        let remote = Config::load()?.remote_derive;
        let ai = remote
            .map(|remote| {
                Ok::<_, anyhow::Error>(SharedAi {
                    service: remote.service,
                    host: remote.host()?,
                    is_on_this_pc: remote.is_on_this_pc()?,
                    sends_documents: remote.sends_documents,
                    model: remote.model,
                })
            })
            .transpose()?;
        Ok(Self {
            model_host: ai.as_ref().map(|ai| ai.host.clone()),
            ai,
        })
    }
}

#[derive(Serialize, Deserialize)]
struct SentSettings {
    settings: Settings,
    at: u64,
}

#[derive(Serialize, Deserialize)]
struct SentAssistants {
    digest: String,
    at: u64,
}

impl SentAssistants {
    fn can_wait(&self, digest: &str, has_open: bool, now: u64) -> bool {
        let age = Duration::from_secs(now.saturating_sub(self.at));
        let repeat = if has_open {
            LIVE_REPEAT
        } else {
            SETTINGS_REPEAT
        };
        age < ASSISTANTS_DELAY || (self.digest == digest && age < repeat)
    }
}

/// Ce que le téléphone a déjà reçu.
#[derive(Default, Serialize, Deserialize)]
struct Sent {
    /// Empreinte de la dernière version envoyée, par Entrée.
    records: BTreeMap<String, String>,
    /// Capture dont vient la miniature, par Entrée.
    thumbnails: BTreeMap<String, String>,
    statuses: BTreeMap<String, String>,
    settings: Option<SentSettings>,
    #[serde(default)]
    assistants: Option<SentAssistants>,
    /// La liste complète a été annoncée après le premier envoi.
    complete: bool,
}

enum Outcome {
    Handled,
    /// Le message reste au Relais et sera relu.
    Later,
}

struct Sync {
    client: Client,
    shares_path: PathBuf,
    shares: Shares,
    after: u64,
    reread_at: Instant,
    /// Messages illisibles déjà signalés.
    reported: HashSet<u64>,
    /// État du disque au dernier envoi complet. `None` impose une relecture.
    published: Option<Stamp>,
    /// Date des appairages au dernier envoi.
    phones_modified: Option<SystemTime>,
    descriptions: Descriptions,
}

/// Dates de modification de ce que les téléphones doivent recevoir.
type Stamp = Vec<(PathBuf, Option<SystemTime>)>;

/// `None` si `mnesie sync` tourne déjà.
pub(super) fn lock(directory: &Path) -> Result<Option<File>> {
    let lock = File::create(directory.join("sync.lock")).context("opening the sync lock")?;
    Ok(lock.try_lock_exclusive().is_ok().then_some(lock))
}

pub(super) fn run(command: &SyncCommand) -> Result<()> {
    let directory = relay::directory()?;
    let lock = lock(&directory)?.context("another mnesie sync is already running")?;
    let mut sync = Sync::open(&directory)?;
    remove_stale_temporaries(&directory)?;
    shared_file::remove_stale()?;
    // Un arrêt a pu tomber entre le dernier morceau et la réunion du fichier.
    let ids = sync.shares.keys().cloned().collect::<Vec<_>>();
    for id in &ids {
        sync.assemble(id)?;
    }
    if command.once {
        sync.exchange(Duration::ZERO)?;
        return match dictations::tidy_waiting() {
            Ok(true) => sync.publish(),
            Ok(false) => Ok(()),
            // La note attend le prochain échange.
            Err(error) => {
                eprintln!("nettoyage des notes dictées : {error:#}");
                Ok(())
            }
        };
    }
    thread::spawn(dictations::keep_up);
    let download = Download::default();
    thread::spawn(move || transcriptions::keep_up(&download));
    let installed = background::installed_file();
    let mut failing = false;
    loop {
        if command.background {
            if relay::phones()?.is_empty() && !sync.is_busy() {
                return Ok(());
            }
            let current = background::installed_file();
            if current != installed || background::is_uninstalled() {
                drop(lock);
                return background::follow_update(current.as_ref());
            }
        }
        let wait = if sync.is_busy() { BUSY_WAIT } else { IDLE_WAIT };
        match sync.exchange(wait) {
            Ok(()) if failing => {
                eprintln!("synchronisation rétablie");
                failing = false;
            }
            Ok(()) => {}
            Err(error) => {
                // Un PC hors ligne échoue en boucle : une seule ligne suffit.
                if !failing {
                    eprintln!("synchronisation interrompue : {error:#}");
                }
                failing = true;
                thread::sleep(ERROR_DELAY);
            }
        }
    }
}

/// Combien de temps laisser à une synchronisation en cours pour tout recevoir.
const DRAIN_LIMIT: Duration = Duration::from_secs(20);
/// Un message plus vieux que la synchronisation a laissé au Relais est illisible, ou orphelin.
const STUCK_AGE: Duration = Duration::from_mins(5);

/// Ce qui reste après avoir vidé un Relais.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Drained {
    Empty,
    /// Des Envois reçus attendent encore leur Capture.
    Unfinished,
    /// Le Relais ne répond plus, ou ne connaît plus ce PC.
    Unreachable,
}

/// Reçoit ce qui attend ce PC, avant qu'il quitte ce Relais.
pub(super) fn drain(client: &Client) -> Result<Drained> {
    let directory = relay::directory()?;
    let started = Instant::now();
    loop {
        let waiting = match client.pending(0, Duration::ZERO, || Ok(false)) {
            Ok(waiting) => waiting,
            Err(error) => {
                eprintln!("ancien relais : {error:#}");
                return Ok(Drained::Unreachable);
            }
        };
        if let Some(_lock) = lock(&directory)? {
            let mut sync = Sync::open(&directory)?;
            sync.receive(Duration::ZERO)
                .context("des partages n'ont pas pu être reçus : réessaie dans une minute")?;
            return Ok(if sync.is_busy() {
                Drained::Unfinished
            } else {
                Drained::Empty
            });
        }
        // La synchronisation en cours s'en charge, et finit ses Envois.
        let now = now_secs();
        if waiting
            .iter()
            .all(|message| is_stuck(message.received_at, now))
        {
            return Ok(Drained::Empty);
        }
        if started.elapsed() >= DRAIN_LIMIT {
            bail!("des partages arrivent encore de tes appareils : réessaie dans une minute");
        }
        thread::sleep(Duration::from_millis(500));
    }
}

fn is_stuck(received_at: u64, now: u64) -> bool {
    Duration::from_secs(now.saturating_sub(received_at)) >= STUCK_AGE
}

impl Sync {
    fn open(directory: &Path) -> Result<Self> {
        let shares_path = directory.join("shares.json");
        Ok(Self {
            client: Client::connect()?,
            shares: read_private(&shares_path)?,
            shares_path,
            after: 0,
            reread_at: Instant::now(),
            reported: HashSet::new(),
            published: None,
            phones_modified: relay::phones_modified()?,
            descriptions: Descriptions::default(),
        })
    }

    fn is_busy(&self) -> bool {
        self.shares.values().any(|share| {
            share.state == ShareState::Running
                || (share.state == ShareState::Queued
                    && share.source().is_some()
                    && share.not_before <= now_secs())
        })
    }

    /// L'app a pu choisir un autre Relais depuis le tour précédent.
    fn follow_relay(&mut self) -> Result<()> {
        let client = Client::connect()?;
        if client != self.client {
            self.client = client;
            self.after = 0;
            self.reported.clear();
            self.published = None;
        }
        Ok(())
    }

    fn exchange(&mut self, wait: Duration) -> Result<()> {
        self.follow_relay()?;
        self.descriptions.resume();
        // Publie d'abord : un changement fait sur le PC n'attend pas le téléphone.
        self.publish()?;
        self.publish_assistants()?;
        if self.receive(wait)? {
            self.publish()?;
        }
        Ok(())
    }

    fn publish(&mut self) -> Result<()> {
        self.phones_modified = relay::phones_modified()?;
        // Lu avant la bibliothèque : un changement pendant l'envoi sera vu au
        // tour suivant.
        let stamp = stamp(
            &repository_dir()?,
            &relay::directory()?,
            &config_file_path()?,
        )?;
        // Relire toute la bibliothèque à chaque tour userait la batterie.
        if !self.is_busy() && self.published.as_ref() == Some(&stamp) {
            return Ok(());
        }
        self.published = None;
        let mut entries = entries::entries()?;
        if self.advance(&entries)? {
            entries = entries::entries()?;
        }
        // Une configuration illisible ne retient pas les fiches : le téléphone garde ce qu'il sait.
        let settings = Settings::read()
            .inspect_err(|error| eprintln!("réglages pas envoyés aux téléphones : {error:#}"))
            .ok();
        let mut complete = true;
        for phone in relay::phones()? {
            match self.update_phone(&phone, &entries, settings.as_ref())? {
                Delivery::Delivered => {}
                Delivery::MailboxFull => complete = false,
                Delivery::Gone => eprintln!("{} n'est plus relié au relais", phone.name),
            }
        }
        if complete {
            self.published = Some(stamp);
        }
        Ok(())
    }

    /// À part des fiches : une session ne fait pas relire la bibliothèque.
    fn publish_assistants(&self) -> Result<()> {
        let mut overview = assistants::overview()?;
        overview.known.retain(|assistant| assistant.is_connected);
        overview.sessions.truncate(PHONE_SESSIONS);
        // Un téléphone injoignable ne prive pas les autres.
        let mut outcome = Ok(());
        for phone in relay::phones()? {
            let sent = self
                .outbox(&phone)
                .and_then(|mut outbox| outbox.assistants(&overview));
            outcome = outcome.and(sent);
        }
        outcome
    }

    fn outbox<'a>(&'a self, phone: &'a Phone) -> Result<Outbox<'a>> {
        let path = relay::phone_state_path(&phone.name)?;
        Ok(Outbox {
            client: &self.client,
            phone,
            sent: read_private(&path)?,
            path,
        })
    }

    fn receive(&mut self, wait: Duration) -> Result<bool> {
        if self.reread_at.elapsed() >= REREAD_DELAY {
            self.after = 0;
            self.reread_at = Instant::now();
        }
        let mut handled = false;
        let mut wait = wait;
        loop {
            // Un appareil qu'on vient de relier ou une note nettoyée n'attend pas la fin du délai.
            let messages = self.client.pending(self.after, wait, || {
                Ok(relay::phones_modified()? != self.phones_modified || dictations::take_news())
            })?;
            if messages.is_empty() {
                return Ok(handled);
            }
            let phones = relay::phones()?;
            for message in &messages {
                if matches!(self.handle(message, &phones)?, Outcome::Handled) {
                    // Avant l'accusé de réception, qui peut échouer.
                    self.published = None;
                    self.client.acknowledge(message.seq)?;
                    handled = true;
                }
                self.after = message.seq;
            }
            wait = Duration::ZERO;
        }
    }

    fn handle(&mut self, message: &Pending, phones: &[Phone]) -> Result<Outcome> {
        let Some(phone) = phones.iter().find(|phone| phone.name == message.sender) else {
            // Téléphone révoqué : sa clé n'existe plus.
            return Ok(Outcome::Handled);
        };
        let envelope = self.client.read(message.seq)?;
        let address = Address {
            sender: &phone.name,
            recipient: LAPTOP,
            message_id: &message.message_id,
        };
        let clear = match phone.key.open(address, &envelope) {
            Ok(clear) => clear,
            Err(error) => {
                if self.reported.insert(message.seq) {
                    eprintln!("message {} de {} : {error:#}", message.seq, phone.name);
                }
                return Ok(Outcome::Later);
            }
        };
        if let Err(error) = devices::saw(phone, message.received_at) {
            eprintln!("passage de {} pas gardé : {error:#}", phone.name);
        }
        let content = match serde_json::from_slice(&clear) {
            Ok(content) => content,
            Err(error) => {
                eprintln!("message {} de {} ignoré : {error}", message.seq, phone.name);
                return Ok(Outcome::Handled);
            }
        };
        match content {
            FromPhone::Share { text } => self.receive_share(phone, &message.message_id, &text),
            FromPhone::SharePart {
                share_id,
                index,
                data,
            } => {
                if !self.shares.contains_key(&share_id) || self.awaits_parts(&share_id) {
                    if shared_file::keep_part(&share_id, index, &data)? {
                        self.assemble(&share_id)?;
                    } else {
                        eprintln!("morceau {} de {} ignoré", message.seq, phone.name);
                    }
                }
                Ok(Outcome::Handled)
            }
            FromPhone::ShareFile(file) => self.receive_file(phone, &message.message_id, file),
            FromPhone::Retry { share_id } => {
                if let Some(share) = self
                    .shares
                    .get_mut(&share_id)
                    .filter(|share| share.state == ShareState::Failed && share.source().is_some())
                {
                    share.state = ShareState::Queued;
                    share.error = None;
                    share.attempts = 0;
                    share.not_before = 0;
                    self.save_shares()?;
                }
                Ok(Outcome::Handled)
            }
            FromPhone::Reread { record_id } => {
                self.receive_reread(phone, &message.message_id, record_id)
            }
            // Une note relue sur la Fiche la remplace.
            FromPhone::Annotate {
                record_id: Some(record_id),
                remark,
                ..
            } => {
                let annotated = remark
                    .change()
                    .and_then(|change| entries::annotate(&record_id, &change));
                if let Err(error) = annotated {
                    eprintln!("note de {} ignorée : {error:#}", phone.name);
                }
                Ok(Outcome::Handled)
            }
            // Une note donnée avec un Envoi complète celle de la Fiche.
            FromPhone::Annotate {
                share_id: Some(share_id),
                remark,
                ..
            } => {
                let Some(share) = self.shares.get_mut(&share_id) else {
                    // Son partage n'est pas encore arrivé.
                    return Ok(Outcome::Later);
                };
                share.remark.update(remark);
                share.annotate();
                self.save_shares()?;
                Ok(Outcome::Handled)
            }
            FromPhone::Resync => {
                write_private(&relay::phone_state_path(&phone.name)?, &Sent::default())?;
                Ok(Outcome::Handled)
            }
            FromPhone::Device { name, kind } => {
                devices::introduce(phone, &name, kind)?;
                Ok(Outcome::Handled)
            }
            FromPhone::Annotate { .. } | FromPhone::Unknown => Ok(Outcome::Handled),
        }
    }

    fn receive_share(&mut self, phone: &Phone, id: &str, text: &str) -> Result<Outcome> {
        if self.shares.contains_key(id) {
            return Ok(Outcome::Handled);
        }
        let link = text
            .split_whitespace()
            .find(|word| is_web_link(word))
            .map(|link| link.trim_end_matches(['.', ',', '>', '"']));
        let source = match link {
            Some(link) => shared_url(link)?,
            None => Err("Ce partage ne contient pas de lien."),
        };
        let supported = source.is_ok();
        let error = source.as_ref().err().map(ToString::to_string);
        let url = source.unwrap_or_default();
        self.shares.insert(
            id.to_string(),
            Share {
                record_id: entries::post_id_for_url(&url),
                url,
                refused_link: link.filter(|_| !supported).map(ToString::to_string),
                state: if supported {
                    ShareState::Queued
                } else {
                    ShareState::Failed
                },
                error,
                ..Share::new(phone)
            },
        );
        self.save_shares()?;
        Ok(Outcome::Handled)
    }

    fn receive_reread(&mut self, phone: &Phone, id: &str, entry_id: String) -> Result<Outcome> {
        if self.shares.contains_key(id) {
            return Ok(Outcome::Handled);
        }
        let mut share = Share::new(phone);
        share.is_reread = true;
        match entries::page_source(&entry_id) {
            Ok(url) => share.url = url,
            Err(error) => share.refuse(&format!("{error:#}")),
        }
        share.record_id = Some(entry_id);
        self.shares.insert(id.to_string(), share);
        self.save_shares()?;
        Ok(Outcome::Handled)
    }

    fn receive_file(&mut self, phone: &Phone, id: &str, mut file: SharedFile) -> Result<Outcome> {
        if self.shares.contains_key(id) || !shared_file::is_valid_id(id) {
            return Ok(Outcome::Handled);
        }
        let mut share = Share::new(phone);
        let refusal = file.refusal();
        // Le chemin vient de ce PC, jamais d'un appareil.
        file.path = None;
        share.file = Some(file);
        if let Some(reason) = refusal {
            share.refuse(reason);
            shared_file::remove(id)?;
        }
        self.shares.insert(id.to_string(), share);
        self.save_shares()?;
        self.assemble(id)?;
        Ok(Outcome::Handled)
    }

    fn awaits_parts(&self, id: &str) -> bool {
        self.shares.get(id).is_some_and(|share| {
            share.state == ShareState::Queued
                && share.file.as_ref().is_some_and(|file| file.path.is_none())
        })
    }

    /// Réunit un fichier dès que son annonce et tous ses morceaux sont là.
    fn assemble(&mut self, id: &str) -> Result<()> {
        if !self.awaits_parts(id) {
            return Ok(());
        }
        let Some(share) = self.shares.get_mut(id) else {
            return Ok(());
        };
        let Some(file) = share.file.as_mut() else {
            return Ok(());
        };
        match file.assemble(id)? {
            Assembly::Ready(path) => file.path = Some(path),
            Assembly::Refused(reason) => {
                share.refuse(reason);
                shared_file::remove(id)?;
            }
            Assembly::Incomplete => {
                let age = Duration::from_secs(now_secs().saturating_sub(share.received_at));
                if age < shared_file::MAX_AGE {
                    return Ok(());
                }
                share.refuse("Ce fichier n'est jamais arrivé en entier. Partage-le de nouveau.");
                shared_file::remove(id)?;
            }
        }
        self.save_shares()
    }

    fn save_shares(&self) -> Result<()> {
        write_private(&self.shares_path, &self.shares)
    }

    /// Suit les Captures en cours, puis lance la prochaine. Une seule à la fois :
    /// vingt liens reçus d'un coup ne saturent pas le PC. Rend `true` si une Entrée a
    /// changé : une note gardée avec son Envoi, ou une signature enlevée.
    fn advance(&mut self, entries: &[Entry]) -> Result<bool> {
        if self
            .shares
            .values()
            .all(|share| share.state == ShareState::Done || share.source().is_none())
        {
            return Ok(false);
        }
        let now = now_secs();
        let mut changed = false;
        let sends = sends::list()?;
        for share in self.shares.values_mut() {
            if share.state != ShareState::Done
                && share.attempts > 0
                && let Some(send) = sends
                    .iter()
                    .find(|send| Some(send.source.as_str()) == share.source())
                && share.started_at <= send.sent_at
            {
                changed |= share.follow(send, now);
            }
        }
        // Une Source déjà décrite n'est pas capturée de nouveau. Partagée, elle est à la personne.
        for share in self.shares.values_mut() {
            if share.state == ShareState::Queued
                && !share.is_reread
                && !share.url.is_empty()
                && let Some(entry) = entries.iter().find(|entry| {
                    entry.described
                        && (Some(&entry.id) == share.record_id.as_ref() || entry.is_at(&share.url))
                })
            {
                additions::claim_link(&share.url)?;
                share.settle(entry.id.clone());
                changed = true;
            }
        }
        if !self
            .shares
            .values()
            .any(|share| share.state == ShareState::Running)
            && let Some(share) = self
                .shares
                .values_mut()
                .filter(|share| {
                    share.state == ShareState::Queued
                        && share.source().is_some()
                        && share.not_before <= now
                })
                .min_by_key(|share| share.received_at)
        {
            share.attempts = share.attempts.saturating_add(1);
            share.started_at = now;
            share.state = ShareState::Running;
            let started = match share.file.as_ref().and_then(|file| file.path.as_deref()) {
                Some(path) => sends::start_file(path).map(|()| Started::InProgress(now)),
                None => match &share.record_id {
                    Some(entry_id) if share.is_reread => {
                        sends::read_again(entry_id).map(Started::InProgress)
                    }
                    _ => sends::start(&share.url),
                },
            };
            match started {
                // Le PC capture peut-être déjà ce lien : cet Envoi suit le même lot.
                Ok(Started::InProgress(sent_at)) => share.started_at = sent_at,
                Ok(Started::Known(entry_id)) => {
                    share.settle(entry_id);
                    changed = true;
                }
                Err(error) => share.fail(format!("{error:#}"), now),
            }
        }
        for (id, share) in &mut self.shares {
            if share.state == ShareState::Done
                && let Some(file) = share.file.as_mut()
                && file.path.take().is_some()
            {
                shared_file::remove(id)?;
            }
        }
        self.save_shares()?;
        Ok(changed)
    }

    fn update_phone(
        &self,
        phone: &Phone,
        entries: &[Entry],
        settings: Option<&Settings>,
    ) -> Result<Delivery> {
        let mut outbox = self.outbox(phone)?;
        let statuses = |outbox: &mut Outbox<'_>, done: bool| -> Result<Delivery> {
            for (id, share) in &self.shares {
                if (share.phone == phone.name || share.is_shown_everywhere())
                    && (share.state == ShareState::Done) == done
                {
                    let delivery = outbox.status(id, share)?;
                    if delivery != Delivery::Delivered {
                        return Ok(delivery);
                    }
                }
            }
            Ok(Delivery::Delivered)
        };
        // « Terminé » part après la fiche : le téléphone peut alors l'ouvrir.
        let mut delivery = match settings {
            Some(settings) => outbox.settings(settings)?,
            None => Delivery::Delivered,
        };
        if delivery == Delivery::Delivered {
            delivery = statuses(&mut outbox, false)?;
        }
        if delivery == Delivery::Delivered {
            delivery = outbox.library(entries)?;
        }
        if delivery == Delivery::Delivered {
            delivery = statuses(&mut outbox, true)?;
        }
        Ok(delivery)
    }
}

/// Une Capture, une Dérivation, une note ou un Job est publié par un renommage : la date
/// de son dossier change. Les Jobs disent pourquoi une fiche n'est pas décrite.
fn stamp(repository: &Path, relay: &Path, config: &Path) -> Result<Stamp> {
    let captures = repository.join("captures");
    let mut paths = vec![
        relay.join("phones.json"),
        config.to_path_buf(),
        repository.join("annotations"),
        repository.join("additions"),
        repository.join("removed"),
        repository.join("jobs"),
        captures.clone(),
    ];
    match fs::read_dir(&captures) {
        Ok(directory) => {
            for capture in directory {
                let capture = capture.context("reading Capture directory entry")?;
                paths.push(capture.path().join("derivatives"));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("listing Captures"),
    }
    paths.sort_unstable();
    paths
        .into_iter()
        .map(|path| match fs::metadata(&path) {
            Ok(metadata) => {
                let modified = metadata
                    .modified()
                    .with_context(|| format!("reading the date of {}", path.display()))?;
                Ok((path, Some(modified)))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok((path, None)),
            Err(error) => Err(error).with_context(|| format!("checking {}", path.display())),
        })
        .collect()
}

fn remove_stale_temporaries(directory: &Path) -> Result<()> {
    for entry in fs::read_dir(directory).context("listing relay state")? {
        let entry = entry.context("reading relay state entry")?;
        let path = entry.path();
        let stale = path.extension().is_some_and(|extension| extension == "tmp")
            && entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| {
                    modified
                        .elapsed()
                        .is_ok_and(|age| age >= STALE_TEMPORARY_AGE)
                });
        if stale {
            fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
        }
    }
    Ok(())
}

struct Outbox<'a> {
    client: &'a Client,
    phone: &'a Phone,
    sent: Sent,
    path: PathBuf,
}

impl Outbox<'_> {
    fn deliver(&self, kind: &str, mut message: Value) -> Result<Delivery> {
        if let Some(message) = message.as_object_mut() {
            message.insert("v".to_string(), json!(1));
            message.insert("type".to_string(), json!(kind));
            message.insert(
                "updated_at".to_string(),
                json!(format!("{:.3}", jiff::Timestamp::now())),
            );
        }
        // Retiré, ou relié de nouveau avec une autre clé, pendant cet envoi.
        if !relay::is_paired(self.phone)? {
            return Ok(Delivery::Gone);
        }
        self.client.deliver(self.phone, &message)
    }

    fn save(&self) -> Result<()> {
        // Un appareil relié de nouveau sous ce nom n'a encore rien reçu.
        if relay::is_paired(self.phone)? {
            write_private(&self.path, &self.sent)?;
        }
        Ok(())
    }

    fn status(&mut self, id: &str, share: &Share) -> Result<Delivery> {
        let status = share.status(id);
        let digest = sha256_bytes(status.to_string().as_bytes());
        if self.sent.statuses.get(id) == Some(&digest) {
            return Ok(Delivery::Delivered);
        }
        let delivery = self.deliver("share_status", status)?;
        if delivery == Delivery::Delivered {
            self.sent.statuses.insert(id.to_string(), digest);
            self.save()?;
        }
        Ok(delivery)
    }

    fn settings(&mut self, settings: &Settings) -> Result<Delivery> {
        let now = now_secs();
        let is_known = self.sent.settings.as_ref().is_some_and(|sent| {
            sent.settings == *settings && now.saturating_sub(sent.at) < SETTINGS_REPEAT.as_secs()
        });
        if is_known {
            return Ok(Delivery::Delivered);
        }
        let delivery = self.deliver("settings", json!(settings))?;
        if delivery == Delivery::Delivered {
            self.sent.settings = Some(SentSettings {
                settings: settings.clone(),
                at: now,
            });
            self.save()?;
        }
        Ok(delivery)
    }

    /// Un envoi qui n'aboutit pas est repris au tour suivant.
    fn assistants(&mut self, overview: &Overview) -> Result<()> {
        let is_empty = overview.known.is_empty() && overview.sessions.is_empty();
        let digest = sha256_bytes(json!(overview).to_string().as_bytes());
        let now = now_secs();
        let has_open = overview.sessions.iter().any(Session::is_open);
        let can_wait = self
            .sent
            .assistants
            .as_ref()
            .map_or(is_empty, |sent| sent.can_wait(&digest, has_open, now));
        if can_wait {
            return Ok(());
        }
        if self.deliver("assistants", json!(overview))? == Delivery::Delivered {
            self.sent.assistants = Some(SentAssistants { digest, at: now });
            self.save()?;
        }
        Ok(())
    }

    fn library(&mut self, entries: &[Entry]) -> Result<Delivery> {
        // Un dossier de données absent ne doit pas vider le téléphone.
        if entries.is_empty() {
            return Ok(Delivery::Delivered);
        }
        let changed = entries
            .iter()
            .map(|entry| self.parcel(entry))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        for parcels in changed.chunks(PARALLEL_DELIVERIES) {
            let delivery = self.deliver_together(parcels)?;
            if delivery != Delivery::Delivered {
                return Ok(delivery);
            }
        }
        let known = entries
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<HashSet<_>>();
        let removed = self
            .sent
            .records
            .keys()
            .filter(|id| !known.contains(id.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        for id in removed {
            let delivery = self.deliver("record_removed", json!({"record_id": id}))?;
            if delivery != Delivery::Delivered {
                return Ok(delivery);
            }
            self.sent.records.remove(&id);
            self.sent.thumbnails.remove(&id);
            self.save()?;
        }
        if !self.sent.complete {
            let ids = entries.iter().map(|entry| &entry.id).collect::<Vec<_>>();
            let delivery = self.deliver("library", json!({"record_ids": ids}))?;
            if delivery != Delivery::Delivered {
                return Ok(delivery);
            }
            self.sent.complete = true;
            self.save()?;
        }
        Ok(Delivery::Delivered)
    }

    /// Ce que l'appareil n'a pas encore de cette Entrée. `None` s'il est à jour.
    fn parcel<'a>(&self, entry: &'a Entry) -> Result<Option<Parcel<'a>>> {
        let record = serde_json::to_value(entry).context("serializing Library Entry")?;
        let digest = sha256_bytes(record.to_string().as_bytes());
        let record =
            (self.sent.records.get(&entry.id) != Some(&digest)).then_some((record, digest));
        let needs_thumbnail = self.sent.thumbnails.get(&entry.id) != Some(&entry.capture_id);
        Ok((record.is_some() || needs_thumbnail).then_some(Parcel {
            entry,
            record,
            needs_thumbnail,
        }))
    }

    /// Envoie plusieurs Entrées à la fois : un premier envoi compte des centaines de
    /// messages. Ce qui est arrivé est noté même si une autre Entrée échoue.
    // Sans `collect`, chaque envoi attendrait la fin du précédent.
    #[allow(clippy::needless_collect)]
    fn deliver_together(&mut self, parcels: &[Parcel<'_>]) -> Result<Delivery> {
        let outbox = &*self;
        let results = thread::scope(|scope| {
            let workers = parcels
                .iter()
                .map(|parcel| scope.spawn(move || outbox.deliver_parcel(parcel)))
                .collect::<Vec<_>>();
            workers
                .into_iter()
                .map(|worker| {
                    worker
                        .join()
                        .unwrap_or_else(|_| Err(anyhow!("a delivery stopped unexpectedly")))
                })
                .collect::<Vec<_>>()
        });
        let mut outcome = Ok(Delivery::Delivered);
        for (parcel, result) in parcels.iter().zip(results) {
            match result {
                Ok(Delivery::Delivered) => {
                    let id = &parcel.entry.id;
                    if let Some((_, digest)) = &parcel.record {
                        self.sent.records.insert(id.clone(), digest.clone());
                    }
                    if parcel.needs_thumbnail {
                        self.sent
                            .thumbnails
                            .insert(id.clone(), parcel.entry.capture_id.clone());
                    }
                }
                other => outcome = other,
            }
        }
        self.save()?;
        outcome
    }

    fn deliver_parcel(&self, parcel: &Parcel<'_>) -> Result<Delivery> {
        let entry = parcel.entry;
        if let Some((record, _)) = &parcel.record {
            let message = json!({"record_id": entry.id, "record": record});
            let delivery = self.deliver("record", message)?;
            if delivery != Delivery::Delivered {
                return Ok(delivery);
            }
        }
        if !parcel.needs_thumbnail {
            return Ok(Delivery::Delivered);
        }
        match thumbnail(entry) {
            Ok(Some(data)) => {
                let mut message =
                    json!({"record_id": entry.id, "mime": "image/jpeg", "data": data});
                let covers = covers(entry);
                if let Some(message) = message.as_object_mut().filter(|_| !covers.is_empty()) {
                    message.insert("covers".to_string(), json!(covers));
                }
                return self.deliver("thumbnail", message);
            }
            Ok(None) => {}
            Err(error) => eprintln!("miniature de {} absente : {error:#}", entry.id),
        }
        Ok(Delivery::Delivered)
    }
}

/// Une Entrée à envoyer, en tout ou partie.
struct Parcel<'a> {
    entry: &'a Entry,
    /// La fiche et son empreinte, si elle a changé.
    record: Option<(Value, String)>,
    needs_thumbnail: bool,
}

fn thumbnail(entry: &Entry) -> Result<Option<String>> {
    entries::thumbnail(&entry.capture_id)?
        .map(|path| encoded(&path))
        .transpose()
}

fn encoded(image: &Path) -> Result<String> {
    fs::read(image)
        .map(|image| STANDARD.encode(image))
        .with_context(|| format!("reading thumbnail {}", image.display()))
}

/// Couvertures des posts d'un profil, par artefact. Une image illisible manque seule.
fn covers(entry: &Entry) -> BTreeMap<&str, String> {
    entry
        .cover_ids()
        .filter_map(|id| {
            let image = entries::cover(&entry.capture_id, id).and_then(|path| encoded(&path));
            image
                .map_err(|error| eprintln!("couverture {id} de {} absente : {error:#}", entry.id))
                .ok()
                .map(|image| (id, image))
        })
        .collect()
}

fn is_web_link(word: &str) -> bool {
    word.starts_with("https://") || word.starts_with("http://")
}

/// Adresse à capturer pour un lien partagé, ou la raison de son refus. Une panne
/// de réseau est une erreur : le lien sera relu.
fn shared_url(link: &str) -> Result<std::result::Result<String, &'static str>> {
    let accepted = |link: &str| entries::shared_source(link).map(SharedSource::into_url);
    let is_share_link = Url::parse(link).is_ok_and(|url| {
        url.scheme() == "https"
            && matches!(url.host_str(), Some("instagram.com" | "www.instagram.com"))
            && url.port().is_none()
            && url.path().starts_with("/share/")
    });
    if !is_share_link {
        return Ok(accepted(link));
    }
    // Instagram redirige un lien `/share/` vers le post. Une seule redirection
    // est lue, sans la suivre : la requête ne quitte pas Instagram.
    let output = Command::new("curl")
        .args(["-q", "--silent", "--show-error", "--proto", "=https"])
        .args(["--max-time", "20", "--output", "/dev/null"])
        .args(["--write-out", "%{redirect_url}", "--", link])
        .stdin(Stdio::null())
        .output()
        .context("launching curl")?;
    if !output.status.success() {
        bail!(
            "resolving an Instagram share link: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let target = String::from_utf8_lossy(&output.stdout);
    let target = target.trim();
    // Sans redirection, le lien d'origine est refusé avec sa raison.
    Ok(accepted(if target.is_empty() { link } else { target }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::fs::{self, File};
    use std::time::{Duration, SystemTime};

    use assert_fs::TempDir;

    use super::{Failure, StructuredError, remove_stale_temporaries, stamp};

    #[test]
    fn only_an_old_message_is_left_behind() {
        assert!(!super::is_stuck(1_000, 1_000 + 299));
        assert!(super::is_stuck(1_000, 1_000 + 300));
    }

    #[test]
    fn an_open_session_is_repeated_before_the_phone_believes_it_ended() {
        let sent = super::SentAssistants {
            digest: "connu".to_string(),
            at: 1_000,
        };
        let can_wait =
            |digest: &str, has_open: bool, age: u64| sent.can_wait(digest, has_open, 1_000 + age);
        assert!(can_wait("nouveau", true, 59));
        assert!(!can_wait("nouveau", true, 60));
        assert!(can_wait("connu", true, 30 * 60 - 1));
        assert!(!can_wait("connu", true, 30 * 60));
        assert!(can_wait("connu", false, 24 * 3_600 - 1));
        assert!(!can_wait("connu", false, 24 * 3_600));
    }

    #[test]
    fn the_stamp_changes_with_each_thing_a_phone_must_receive() {
        let repository = TempDir::new().unwrap();
        let relay = TempDir::new().unwrap();
        let config = relay.path().join("config.toml");
        let read = || stamp(repository.path(), relay.path(), &config).unwrap();
        let old = SystemTime::now() - Duration::from_mins(1);
        let mut previous = read();
        assert_eq!(previous, read());

        for created in [
            "captures/one/derivatives",
            "captures/one/derivatives/card",
            "captures/two",
            "annotations",
            "annotations/note.json",
            "jobs",
            "jobs/description.json",
        ] {
            fs::create_dir_all(repository.path().join(created)).unwrap();
            assert_ne!(previous, read(), "{created}");
            for directory in [
                "captures",
                "captures/one/derivatives",
                "annotations",
                "jobs",
            ] {
                if let Ok(directory) = File::open(repository.path().join(directory)) {
                    directory.set_modified(old).unwrap();
                }
            }
            previous = read();
        }
        fs::write(relay.path().join("phones.json"), "[]").unwrap();
        assert_ne!(previous, read());
        previous = read();
        fs::write(&config, "").unwrap();
        assert_ne!(previous, read());
    }

    #[test]
    fn a_failed_page_is_explained_and_retried_only_when_it_can_help() {
        for (code, message, expected, is_final) in [
            (
                "web_navigation_failed",
                "web_navigation_failed: 403",
                "(403)",
                true,
            ),
            (
                "web_navigation_failed",
                "web_navigation_failed: 404",
                "(404)",
                true,
            ),
            (
                "web_navigation_failed",
                "web_navigation_failed: 503",
                "(503)",
                false,
            ),
            (
                "web_navigation_failed",
                "web_navigation_failed: timeout",
                "ne répond pas",
                false,
            ),
            ("web_private_target_refused", "", "publique", true),
            (
                "web_not_a_page",
                "web_not_a_page: application/pdf",
                "fichier",
                true,
            ),
            (
                "web_dns_resolution_failed",
                "ENOTFOUND",
                "introuvable",
                false,
            ),
            ("capture_failed", "détail", "détail", false),
        ] {
            let failure = Failure::from_error(&StructuredError {
                code: code.to_string(),
                message: message.to_string(),
                capability: None,
            });
            assert!(failure.message.contains(expected), "{failure:?}");
            assert_eq!(failure.is_final, is_final, "{code} {message}");
        }
    }

    #[test]
    fn only_old_temporary_files_are_removed() {
        let directory = TempDir::new().unwrap();
        let old = SystemTime::now() - Duration::from_hours(2);
        for (name, stale) in [("old.tmp", true), ("new.tmp", false), ("phones.json", true)] {
            let file = File::create(directory.path().join(name)).unwrap();
            if stale {
                file.set_modified(old).unwrap();
            }
        }

        remove_stale_temporaries(directory.path()).unwrap();

        let left = |name: &str| directory.path().join(name).exists();
        assert!(!left("old.tmp"));
        assert!(left("new.tmp"));
        assert!(left("phones.json"));
    }
}
