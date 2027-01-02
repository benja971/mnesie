//! Bibliothèque : une Entrée par Source, assemblée depuis ses Captures et ses
//! Fiches. L'app du PC, celle du téléphone et leurs échanges lisent ce contrat.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use super::additions::Additions;
use super::derive::{Detail, DetailOrigin};
use super::descriptions::{Progress, Undescribed};
use super::removals::Removals;
use super::titles::{self, MAX_TITLE_CHARS, title_from};
use super::{
    ArtifactMetadata, Extraction, KnowledgeCardRecord, KnowledgeStatement, Locator, Manifest,
    Reference, artifact_from_extraction, artifact_from_proof, canonical_batch_source, captures_dir,
    derive, instagram_profile, is_metadata_only_statement, is_not_found, knowledge_cards_of,
    knowledge_facts, knowledge_source_identity, knowledge_statement_content, knowledge_tokens,
    library, list_manifests, now_secs, read_json, rebuild_knowledge_index,
    record_knowledge_degradation, repository_dir, sha256_bytes, structured_error, unique_id,
    write_json, youtube_capture,
};
use crate::config::Config;
use crate::confine::{self, Network};
use crate::remote_derive::THEMES;

const OTHER_THEME: &str = "Autre";
pub(super) const PRIVATE_ADDRESS: &str = "Cette adresse n'est pas publique.";
const MAX_TEXT_CHARS: usize = 50_000;
/// Une fiche doit tenir dans un message du Relais.
const MAX_STATEMENTS: usize = 400;
/// Versions remplacées d'une page qui restent lisibles dans l'app. Toutes restent sur ce PC.
const MAX_EARLIER_PAGES: usize = 3;
const MAX_NOTE_CHARS: usize = 2_000;
const ENTRY_ID_CHARS: usize = 32;
/// Un numéro de post `LinkedIn` en a 19. Les autres nombres d'une adresse sont plus courts.
const LINKEDIN_NUMBER_DIGITS: usize = 15;
const PLAIN_FRAME_RATIO: u64 = 4;
const THUMBNAIL_WIDTH: u32 = 480;
/// Les douze couvertures d'un profil partent au téléphone dans un seul message.
const COVER_WIDTH: u32 = 240;
/// Une Frame de reel y tient entière. Une image plus haute que 8 000 px serait refusée.
const VIEW_WIDTH: u32 = 1080;
const VIEW_HEIGHT: u32 = 1920;

#[derive(Debug, Serialize)]
pub(super) struct Entry {
    /// Stable d'une recapture à l'autre : vient de l'Identité logique de Source.
    pub(super) id: String,
    pub(super) capture_id: String,
    /// `None` pour un fichier partagé.
    url: Option<String>,
    kind: Kind,
    /// Domaine d'une page web, sans `www.`.
    site: Option<String>,
    file_name: Option<String>,
    page_count: Option<u32>,
    platform: Option<String>,
    author: Option<String>,
    handle: Option<String>,
    pub(super) published_at: Option<String>,
    /// Première Capture de la Source, en secondes Unix.
    added_at: u64,
    pub(super) captured_at: u64,
    /// L'Agent qui a fait cet Ajout. `None` si la personne l'a enregistré.
    #[serde(skip_serializing_if = "Option::is_none")]
    added_by: Option<String>,
    pub(super) title: String,
    theme: String,
    /// `false` tant qu'aucun modèle n'a décrit la Source.
    pub(super) described: bool,
    /// Pourquoi aucun modèle ne l'a décrite. `entries` le remplit, et `None` si elle l'est.
    #[serde(skip_serializing_if = "Option::is_none")]
    undescribed: Option<Undescribed>,
    summary: Option<String>,
    points: Vec<String>,
    tools: Option<String>,
    /// Partie détaillée. `None` si la Source n'en demande pas, ou pas encore.
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<EntryDetail>,
    visual: Option<String>,
    caption: Option<String>,
    transcript: Option<String>,
    /// Des passages de `transcript` sont mal lus.
    transcript_uncertain: bool,
    /// Ce que le modèle a entendu dans `transcript` : `speech`, `song` ou `none`.
    #[serde(skip_serializing_if = "Option::is_none")]
    voice: Option<String>,
    /// Texte lu dans une page web ou un fichier, coupé à `MAX_TEXT_CHARS`.
    text: Option<String>,
    duration_secs: Option<f64>,
    media: Vec<Media>,
    has_thumbnail: bool,
    pub(super) note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dictation: Option<Dictation>,
    /// Les Énoncés comparés par la recherche, dans l'ordre de l'Index.
    statements: Vec<Statement>,
    search_terms: Vec<String>,
    /// Derniers posts d'un profil, au jour de sa Capture.
    /// `None` pour toute autre Source.
    #[serde(skip_serializing_if = "Option::is_none")]
    posts: Option<Vec<ProfilePost>>,
    /// Ce que la page disait avant d'être relue, de la plus récente à la plus ancienne.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    earlier: Vec<EarlierPage>,
}

/// Une version remplacée d'une page web.
#[derive(Debug, Serialize)]
struct EarlierPage {
    capture_id: String,
    captured_at: u64,
    summary: Option<String>,
    points: Vec<String>,
    text: Option<String>,
}

/// Ce qui présente et trie une Source sans lire sa Fiche. L'Index le garde.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub(super) struct Facts {
    pub(super) entry_id: String,
    pub(super) capture_id: String,
    /// Captures qui ont une Fiche active.
    pub(super) captures: Vec<String>,
    /// Adresse ou chemin donné à la Capture.
    pub(super) locator: String,
    pub(super) url: Option<String>,
    pub(super) title: String,
    pub(super) theme: String,
    pub(super) author: Option<String>,
    pub(super) handle: Option<String>,
    pub(super) published_at: Option<String>,
    pub(super) added_at: u64,
    pub(super) tools: Option<String>,
    pub(super) summary: Option<String>,
}

impl Facts {
    /// Vrai si `url`, déjà mise en forme par [`SharedSource::into_url`], mène à cette Source.
    fn is_at(&self, url: &str) -> bool {
        let wanted = address(url);
        std::iter::once(&self.locator)
            .chain(&self.url)
            .filter_map(|known| shared_source(known).ok())
            .any(|known| address(&known.into_url()) == wanted)
    }
}

/// Ce qui distingue une adresse, quels que soient `http`, `www`, le `/` final et la provenance
/// du lien. Un post `LinkedIn` en a plusieurs, qui citent son numéro. Même règle que
/// `addressOf` de `packages/interface/phone.js`.
fn address(url: &str) -> String {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    // Un `#/` qui choisit la page, comme un `#` après les paramètres.
    let (query, fragment) = query.split_once('#').unwrap_or((query, ""));
    let bare = path.split_once("://").map_or(path, |(_, rest)| rest);
    let bare = bare.strip_prefix("www.").unwrap_or(bare);
    bare.starts_with("linkedin.com/")
        .then(|| {
            bare.split(|letter: char| !letter.is_ascii_digit())
                .find(|number| number.len() >= LINKEDIN_NUMBER_DIGITS)
        })
        .flatten()
        .map_or_else(
            || {
                let mut address = bare.trim_end_matches('/').to_string();
                let kept = query
                    .split('&')
                    .filter(|pair| {
                        !pair.is_empty()
                            && !is_tracking(pair)
                            && !REFERRERS.contains(&name_of(pair))
                    })
                    .collect::<Vec<_>>()
                    .join("&");
                for (mark, part) in [('?', kept.as_str()), ('#', fragment)] {
                    if !part.is_empty() {
                        address.push(mark);
                        address.push_str(part);
                    }
                }
                address
            },
            ToString::to_string,
        )
}

/// Paramètres qui disent d'où vient un lien. Un site peut aussi s'en servir : ils comptent pour
/// comparer deux adresses, mais restent dans celle que la Capture ouvre.
const REFERRERS: [&str; 3] = ["ref", "ref_src", "si"];

fn name_of(pair: &str) -> &str {
    pair.split('=').next().unwrap_or_default()
}

/// Vrai pour un paramètre de suivi, qui change à chaque partage de la même page.
fn is_tracking(pair: &str) -> bool {
    let name = name_of(pair);
    name.starts_with("utm_")
        || matches!(
            name,
            "fbclid" | "gclid" | "igsh" | "mc_cid" | "mc_eid" | "msclkid" | "srsltid"
        )
}

/// Un post vu sur un profil. Il n'a sa propre Entrée que si la personne le garde.
#[derive(Debug, Serialize)]
struct ProfilePost {
    /// Identifiant de l'Entrée de ce post, gardé ou non.
    id: String,
    url: String,
    kind: instagram_profile::PostKind,
    caption: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    published_at: Option<u64>,
    /// Artefact de sa couverture. `None` si elle n'a pas pu être lue.
    #[serde(skip_serializing_if = "Option::is_none")]
    cover: Option<String>,
}

/// Sert à l'app et au MCP : les descriptions en anglais s'adressent au modèle qui la lit.
#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct EntryDetail {
    /// Capture dont viennent ses images.
    #[schemars(description = "The `capture_id` to give to `view_images` for the images below.")]
    capture_id: String,
    #[schemars(description = "Rules or steps, written by a model from the texts and images.")]
    sections: Vec<EntryDetailSection>,
    #[schemars(description = "What was read on each image, on request: see `unread_screens`.")]
    screens: Vec<EntryScreen>,
    #[schemars(description = "What the post does not say and one would need to apply it.")]
    unspecified: Vec<String>,
}

impl EntryDetail {
    /// Une règle par ligne, avec les valeurs que sa phrase ne cite pas. `rules` de
    /// `packages/interface/search.js` rend les mêmes lignes.
    fn rules(&self) -> impl Iterator<Item = String> + '_ {
        self.sections.iter().flat_map(|section| {
            section.items.iter().map(|item| {
                let parts = std::iter::once(item.text.as_str())
                    .chain(
                        item.values
                            .iter()
                            .map(String::as_str)
                            .filter(|value| !item.text.contains(value)),
                    )
                    .chain(item.reason.as_deref())
                    .collect::<Vec<_>>();
                format!("{} : {}", section.title, parts.join(" · "))
            })
        })
    }

    /// Retire le texte lu sur les images, long et répété d'une image à l'autre, et dit combien
    /// il y en avait. Sans règle écrite, il est tout ce que le détail contient : il reste.
    pub(super) fn leave_screens_out(&mut self) -> usize {
        if self.sections.is_empty() {
            return 0;
        }
        std::mem::take(&mut self.screens).len()
    }
}

/// Le texte lu sur une image. La lecture est automatique : l'image reste à côté.
#[derive(Debug, Serialize, JsonSchema)]
struct EntryScreen {
    artifact_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    time_secs: Option<f64>,
    #[schemars(
        description = "Text copied from the image by a model. Small print can be misread: \
                              the image is right."
    )]
    text: String,
    #[schemars(
        description = "What a model believes the image shows. Sometimes wrong: check the \
                              image before relying on it."
    )]
    shows: String,
}

#[derive(Debug, Serialize, JsonSchema)]
struct EntryDetailSection {
    title: String,
    items: Vec<EntryDetailItem>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct EntryDetailItem {
    text: String,
    #[schemars(description = "Numbers, colours, commands and names this item relies on.")]
    values: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(description = "Why, when the post gives a reason.")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "said: its values are in the speech or the caption. written: they \
                              are in the text of the images. Absent: not established."
    )]
    origin: Option<DetailOrigin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(description = "The image that shows it, for `view_images`.")]
    artifact_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    time_secs: Option<f64>,
}

/// Le dernier détail écrit pour cette Source, quelle que soit sa Capture.
pub(super) fn detail(manifests: &[Manifest]) -> Result<Option<EntryDetail>> {
    let mut newest: Option<(u64, &str, Detail)> = None;
    for manifest in manifests {
        if let Some((written_at, detail)) = derive::detail(&manifest.capture_id)?
            && newest
                .as_ref()
                .is_none_or(|(known, ..)| written_at >= *known)
        {
            newest = Some((written_at, &manifest.capture_id, detail));
        }
    }
    Ok(newest.map(|(_, capture_id, detail)| EntryDetail {
        capture_id: capture_id.to_string(),
        sections: detail
            .sections
            .into_iter()
            .map(|section| EntryDetailSection {
                title: section.title,
                items: section
                    .items
                    .into_iter()
                    .map(|item| EntryDetailItem {
                        text: item.text,
                        values: item.values,
                        reason: item.reason,
                        origin: item.origin,
                        time_secs: item.image.as_ref().and_then(time_secs),
                        artifact_id: item.image.map(|image| image.artifact_id),
                    })
                    .collect(),
            })
            .collect(),
        screens: detail
            .screens
            .into_iter()
            .map(|screen| EntryScreen {
                time_secs: time_secs(&screen.image),
                artifact_id: screen.image.artifact_id,
                text: screen.text,
                shows: screen.shows,
            })
            .collect(),
        unspecified: detail.unspecified,
    }))
}

fn time_secs(image: &Reference) -> Option<f64> {
    match &image.locator {
        Some(Locator::MediaTimestamp { timestamps_secs }) => timestamps_secs.first().copied(),
        _ => None,
    }
}

impl Entry {
    /// Vrai si ce lien mène à cette Entrée.
    pub(super) fn is_at(&self, url: &str) -> bool {
        self.url
            .as_deref()
            .is_some_and(|known| is_same_address(known, url))
    }

    pub(super) fn cover_ids(&self) -> impl Iterator<Item = &str> {
        self.posts
            .iter()
            .flatten()
            .filter_map(|post| post.cover.as_deref())
    }

    /// Ce que la recherche compare. `texts` de `packages/interface/search.js` rend les mêmes textes
    /// dans le même ordre.
    pub(super) fn texts(&self) -> Vec<(Origin, String)> {
        std::iter::once((Origin::Title, &self.title))
            .chain(self.statements.iter().map(|one| (one.origin, &one.text)))
            .chain(self.note.iter().map(|note| (Origin::Note, note)))
            .map(|(origin, text)| (origin, text.clone()))
            .chain(self.rules().map(|rule| (Origin::Detail, rule)))
            .chain(
                [&self.author, &self.handle]
                    .into_iter()
                    .flatten()
                    .map(|name| (Origin::Author, name.clone())),
            )
            .chain(
                self.search_terms
                    .iter()
                    .map(|term| (Origin::Terms, term.clone())),
            )
            .collect()
    }

    pub(super) fn rules(&self) -> impl Iterator<Item = String> + '_ {
        self.detail.iter().flat_map(EntryDetail::rules)
    }

    /// `captures` et `locator` viennent des Fiches de la Source.
    pub(super) fn facts(&self, captures: Vec<String>, locator: &str) -> Facts {
        Facts {
            entry_id: self.id.clone(),
            capture_id: self.capture_id.clone(),
            captures,
            locator: locator.to_string(),
            url: self.url.clone(),
            title: self.title.clone(),
            theme: self.theme.clone(),
            author: self.author.clone(),
            handle: self.handle.clone(),
            published_at: self.published_at.clone(),
            added_at: self.added_at,
            tools: self.tools.clone(),
            summary: self.summary.clone(),
        }
    }
}

/// Nature de la Source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Reel,
    Page,
    Pdf,
    Text,
    /// Une app installée avant les profils ne s'affiche plus si elle reçoit une nature
    /// inconnue. Elle le montre donc comme un post ; une app à jour le reconnaît à `posts`.
    #[serde(rename = "reel")]
    Profile,
}

impl Kind {
    fn of(manifest: &Manifest) -> Self {
        if instagram_profile::is_profile(manifest) {
            return Self::Profile;
        }
        if let Some(remote) = &manifest.remote_provenance {
            return if remote.platform.is_some() {
                Self::Reel
            } else {
                Self::Page
            };
        }
        match manifest.proof.mime.as_str() {
            "application/pdf" => Self::Pdf,
            "text/plain" => Self::Text,
            _ => Self::Reel,
        }
    }
}

#[derive(Debug, Serialize)]
struct Media {
    artifact_id: String,
    mime: String,
}

#[derive(Debug, Serialize)]
struct Statement {
    id: String,
    text: String,
    origin: Origin,
}

/// Where a text comes from, most telling first. `ORIGINS` in `packages/interface/search.js` keeps the
/// same order.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub(super) enum Origin {
    Title,
    /// Written by the user.
    Note,
    Summary,
    Point,
    Tools,
    Visual,
    /// A rule or step of the `detail`.
    Detail,
    Caption,
    Transcript,
    /// Speech in the video, partly misread.
    UncertainTranscript,
    /// On-screen text.
    Screen,
    /// Web page or document.
    Text,
    Author,
    /// Search terms that a model added.
    Terms,
    Other,
}

/// Ce que la personne ajoute à une Source. Hors de la Capture, qui est immuable.
#[derive(Debug, Default, Deserialize, Serialize)]
struct Annotation {
    #[serde(flatten)]
    labels: Labels,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dictation: Option<Dictation>,
    updated_at: u64,
    /// États d'avant chaque changement fait par un Agent, du plus ancien au plus récent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    history: Vec<Version>,
}

/// Où en est une note dictée, que le modèle distant débarrasse de ses hésitations.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Dictation {
    /// La note est encore telle que dictée.
    Waiting,
    /// La note est nettoyée. `original` garde ce que la personne a dit.
    Tidied { original: String },
}

impl Dictation {
    const fn original(&self) -> Option<&String> {
        match self {
            Self::Waiting => None,
            Self::Tidied { original } => Some(original),
        }
    }
}

/// Comment une note a été écrite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wording {
    Written,
    /// Dictée. La personne demande à la nettoyer, donc à l'envoyer au modèle distant.
    Dictated,
}

impl Annotation {
    fn set_note(&mut self, note: &str, wording: Wording) {
        self.labels.note = chosen(note);
        self.dictation = match (&self.labels.note, wording, self.dictation.take()) {
            (Some(_), Wording::Dictated, _) => Some(Dictation::Waiting),
            (Some(note), Wording::Written, Some(Dictation::Tidied { original }))
                if *note != original =>
            {
                Some(Dictation::Tidied { original })
            }
            (None, _, _) | (Some(_), Wording::Written, _) => None,
        };
    }

    /// `title` est celui de `change`, déjà validé.
    fn apply(&mut self, title: Option<String>, change: &Change<'_>) {
        if let Some(title) = title {
            self.labels.title = chosen(&title);
        }
        if let Some(note) = change.note {
            self.set_note(note, change.wording);
        }
        if let Some(theme) = change.theme {
            self.labels.theme = chosen(theme);
        }
    }
}

/// Une valeur vide efface le choix.
fn chosen(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

/// The title, theme and note that the user chose. An absent one was never chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub(super) struct Labels {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) note: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Version {
    #[serde(flatten)]
    labels: Labels,
    replaced_at: u64,
}

/// Un champ absent garde sa valeur, un champ vide l'efface.
#[derive(Clone, Copy)]
pub(super) struct Change<'a> {
    pub(super) title: Option<&'a str>,
    pub(super) theme: Option<&'a str>,
    pub(super) note: Option<&'a str>,
    pub(super) wording: Wording,
}

pub(super) fn entries() -> Result<Vec<Entry>> {
    let additions = Additions::load()?;
    let removals = Removals::load()?;
    let progress = Progress::load()?;
    let mut manifests: BTreeMap<String, Vec<Manifest>> = BTreeMap::new();
    let mut captures = list_manifests()?;
    captures.retain(|manifest| !removals.has(manifest));
    let active = knowledge_cards_of(&captures)?;
    for manifest in captures {
        manifests
            .entry(knowledge_source_identity(&manifest))
            .or_default()
            .push(manifest);
    }
    let mut cards: HashMap<String, Vec<KnowledgeCardRecord>> = HashMap::new();
    for card in active {
        cards
            .entry(card.source_identity.clone())
            .or_default()
            .push(card);
    }
    let mut entries = manifests
        .into_iter()
        .map(|(identity, manifests)| {
            let cards = cards.remove(&identity).unwrap_or_default();
            let mut entry = entry(&identity, &manifests, cards, &additions)?;
            let captures = manifests
                .iter()
                .map(|manifest| manifest.capture_id.as_str());
            entry.undescribed = (!entry.described).then(|| progress.why(captures));
            Ok(entry)
        })
        .collect::<Result<Vec<_>>>()?;
    entries.sort_by(|left, right| {
        right
            .added_at
            .cmp(&left.added_at)
            .then_with(|| left.id.cmp(&right.id))
    });
    Ok(entries)
}

#[allow(clippy::too_many_lines)]
fn entry(
    identity: &str,
    manifests: &[Manifest],
    mut cards: Vec<KnowledgeCardRecord>,
    additions: &Additions,
) -> Result<Entry> {
    cards.sort_by_key(|card| std::cmp::Reverse(card.derivative.created_at));
    let latest = manifests
        .iter()
        .max_by_key(|manifest| manifest.published_at)
        .context("Library Entry has no Capture")?;
    let newest = cards.iter().max_by_key(|card| library::card_priority(card));
    let manifest = newest
        .and_then(|card| {
            manifests
                .iter()
                .find(|manifest| manifest.capture_id == card.derivative.reference.capture_id)
        })
        .unwrap_or(latest);
    let directory = captures_dir()?.join(&manifest.capture_id);
    let id = entry_id(identity);
    let labels = labels(
        manifest,
        additions,
        newest.and_then(|card| card.title.clone()),
        newest.and_then(|card| card.theme.clone()),
    )?;
    let dictation = read_annotation(&id)?.dictation;
    let addition = additions.of(manifest);
    let remote = manifest.remote_provenance.as_ref();
    let described = |id: &str| statement_text(newest?, id);
    let summary = described("description-resume");
    let visual = described("description-visuel");
    let caption = extraction_text(&directory, manifest, |id| id == "extraction-caption")?;
    let kind = Kind::of(manifest);
    let text = if kind == Kind::Text {
        let path = derive::artifact_path(&directory, &artifact_from_proof(&manifest.proof))?;
        let content = fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        Some(String::from_utf8_lossy(&content).trim().to_string())
    } else {
        extraction_text(&directory, manifest, |id| {
            matches!(id, "extraction-markdown" | "extraction-pdf-text")
        })?
    }
    .map(|text| text.chars().take(MAX_TEXT_CHARS).collect::<String>());
    let file_name = matches!(kind, Kind::Pdf | Kind::Text)
        .then(|| Path::new(&manifest.source.locator).file_name())
        .flatten()
        .map(|name| name.to_string_lossy().into_owned());
    let page_count = manifest
        .extractions
        .iter()
        .find_map(|extraction| match extraction.locator {
            Some(Locator::PdfPages { last_page, .. }) => Some(last_page),
            _ => None,
        });
    let url = file_name.is_none().then(|| {
        remote
            .and_then(|remote| remote.canonical_url.clone())
            .unwrap_or_else(|| manifest.source.locator.clone())
    });
    let platform = remote.and_then(|remote| remote.platform.clone());
    let site = url
        .as_deref()
        .filter(|_| kind == Kind::Page)
        .and_then(|url| Url::parse(url).ok())
        .and_then(|url| url.host_str().map(ToString::to_string))
        .map(|host| host.strip_prefix("www.").unwrap_or(&host).to_string());
    let author = remote.and_then(|remote| remote.author.clone());
    let handle = remote.and_then(|remote| remote.account_handle.clone());
    let transcript = extraction_text(&directory, manifest, |id| id.ends_with("-transcription"))?;
    let transcript_uncertain = manifest
        .extractions
        .iter()
        .any(|extraction| extraction.artifact_id.ends_with("-uncertain-transcription"));
    let screen = newest
        .and_then(|card| {
            card.statements
                .iter()
                .find(|statement| matches!(origin(statement), Origin::Screen))
        })
        .map(|statement| knowledge_statement_content(&statement.text));
    let title = labels
        .title
        .or_else(|| summary.as_deref().and_then(title_from))
        .or_else(|| match kind {
            // Une vidéo YouTube a déjà un titre, en tête de sa légende.
            Kind::Reel if platform.as_deref() != Some(youtube_capture::PLATFORM) => {
                titles::of_post(
                    caption.as_deref(),
                    transcript.as_deref().filter(|_| !transcript_uncertain),
                    screen,
                )
            }
            _ => caption.as_deref().and_then(title_from),
        })
        .or_else(|| {
            let stem = Path::new(file_name.as_deref()?).file_stem()?;
            Some(stem.to_string_lossy().into_owned())
        })
        .or_else(|| title_from(text.as_deref()?.trim_start_matches(['#', ' '])))
        .or_else(|| author.as_ref().map(|author| format!("Post de {author}")))
        .unwrap_or_else(|| manifest.source.locator.clone());
    let search_terms = cards
        .iter()
        .flat_map(|card| card.search_terms.iter().cloned())
        .collect::<Vec<_>>();
    let theme = labels
        .theme
        .filter(|theme| THEMES.contains(&theme.as_str()))
        .unwrap_or_else(|| {
            inferred_theme(&[
                &title,
                visual.as_deref().unwrap_or_default(),
                &search_terms.join(" "),
            ])
            .to_string()
        });
    Ok(Entry {
        id,
        capture_id: manifest.capture_id.clone(),
        url,
        kind,
        site,
        file_name,
        page_count,
        platform,
        author,
        handle,
        published_at: remote.and_then(|remote| remote.published_at.clone()),
        added_at: manifests
            .iter()
            .map(|manifest| manifest.published_at)
            .chain(addition.map(|addition| addition.added_at))
            .min()
            .unwrap_or(manifest.published_at),
        captured_at: manifest.published_at,
        added_by: addition.map(|addition| addition.agent.clone()),
        title,
        theme,
        described: summary.is_some(),
        undescribed: None,
        summary,
        points: newest.map_or_else(Vec::new, points),
        tools: described("description-outils"),
        detail: detail(manifests)?,
        visual,
        caption,
        transcript,
        voice: newest.and_then(|card| card.voice.clone()),
        transcript_uncertain,
        text,
        duration_secs: duration(&directory, manifest),
        media: media(manifest),
        has_thumbnail: thumbnail_source(manifest).is_some(),
        note: labels.note,
        dictation,
        statements: cards
            .iter()
            .flat_map(|card| &card.statements)
            .take(MAX_STATEMENTS)
            .filter(|statement| {
                !is_metadata_only_statement(&statement.text)
                    && !knowledge_tokens(&statement.text).is_empty()
            })
            .map(|statement| Statement {
                id: statement.id.clone(),
                text: knowledge_statement_content(&statement.text).to_string(),
                origin: origin(statement),
            })
            .collect(),
        search_terms,
        posts: (kind == Kind::Profile)
            .then(|| profile_posts(&directory, manifest))
            .transpose()?,
        earlier: if kind == Kind::Page {
            earlier_pages(manifests, manifest, &cards)?
        } else {
            Vec::new()
        },
    })
}

fn earlier_pages(
    manifests: &[Manifest],
    shown: &Manifest,
    cards: &[KnowledgeCardRecord],
) -> Result<Vec<EarlierPage>> {
    let mut earlier = manifests
        .iter()
        .filter(|manifest| manifest.capture_version < shown.capture_version)
        .collect::<Vec<_>>();
    earlier.sort_by_key(|manifest| std::cmp::Reverse(manifest.capture_version));
    earlier
        .into_iter()
        .take(MAX_EARLIER_PAGES)
        .map(|manifest| {
            let card = cards
                .iter()
                .filter(|card| card.derivative.reference.capture_id == manifest.capture_id)
                .max_by_key(|card| library::card_priority(card));
            let directory = captures_dir()?.join(&manifest.capture_id);
            Ok(EarlierPage {
                capture_id: manifest.capture_id.clone(),
                captured_at: manifest.published_at,
                summary: card.and_then(|card| statement_text(card, "description-resume")),
                points: card.map_or_else(Vec::new, points),
                text: extraction_text(&directory, manifest, |id| id == "extraction-markdown")?
                    .map(|text| text.chars().take(MAX_TEXT_CHARS).collect()),
            })
        })
        .collect()
}

fn statement_text(card: &KnowledgeCardRecord, id: &str) -> Option<String> {
    card.statements
        .iter()
        .find(|statement| statement.id == id)
        .map(|statement| knowledge_statement_content(&statement.text).to_string())
}

fn profile_posts(directory: &Path, manifest: &Manifest) -> Result<Vec<ProfilePost>> {
    let path = derive::artifact_path(directory, &artifact_from_proof(&manifest.proof))?;
    let has = |id: &String| {
        manifest
            .artifacts
            .iter()
            .any(|cover| cover.artifact_id == *id)
    };
    Ok(instagram_profile::posts(&read_json(&path)?)
        .into_iter()
        .enumerate()
        .map(|(rank, post)| ProfilePost {
            id: post_entry_id(&post.code),
            url: post.url(),
            kind: post.kind,
            published_at: post.published_at,
            cover: Some(instagram_profile::cover_id(rank)).filter(has),
            caption: post.caption,
        })
        .collect())
}

/// La Source déjà gardée que désigne un lien, ou `None`. L'Index répond vite ; une Capture
/// sans Fiche n'y est pas encore, alors les manifestes font foi.
pub(super) fn saved_post(link: &str) -> Result<Option<Facts>> {
    let url = shared_source(link)
        .map_err(|reason| structured_error("invalid_request", reason))?
        .into_url();
    let id = entry_id_for_url(link);
    let is_wanted = |facts: &Facts| id.as_ref() == Some(&facts.entry_id) || facts.is_at(&url);
    if let Ok(indexed) = knowledge_facts()
        && let Some(facts) = indexed.into_iter().find(is_wanted)
    {
        return Ok(Some(facts));
    }
    let removals = Removals::load()?;
    let mut captures = list_manifests()?;
    captures.retain(|manifest| !removals.has(manifest));
    let Some(identity) = captures.iter().find_map(|manifest| {
        let identity = knowledge_source_identity(manifest);
        let remote = manifest.remote_provenance.as_ref();
        let is_here = id.as_ref() == Some(&entry_id(&identity))
            || std::iter::once(&manifest.source.locator)
                .chain(remote.and_then(|remote| remote.canonical_url.as_ref()))
                .filter_map(|known| shared_source(known).ok())
                .any(|known| address(&known.into_url()) == address(&url));
        is_here.then_some(identity)
    }) else {
        return Ok(None);
    };
    let captures = captures
        .into_iter()
        .filter(|manifest| knowledge_source_identity(manifest) == identity)
        .collect::<Vec<_>>();
    let entry = entry(
        &identity,
        &captures,
        knowledge_cards_of(&captures)?,
        &Additions::load()?,
    )?;
    let locator = captures
        .first()
        .map_or("", |manifest| manifest.source.locator.as_str());
    Ok(Some(
        entry.facts(
            captures
                .iter()
                .map(|manifest| manifest.capture_id.clone())
                .collect(),
            locator,
        ),
    ))
}

/// L'Entrée prête que désigne un lien, ou `None` s'il reste à capturer ou à décrire.
pub(super) fn finished(url: &str) -> Result<Option<String>> {
    let id = entry_id_for_url(url);
    let needs_description = Config::load()?.remote_derive.is_some();
    // Sans Index lisible, le lien suit son parcours : sa Capture sera réutilisée.
    Ok(knowledge_facts().ok().and_then(|indexed| {
        indexed
            .into_iter()
            .filter(|facts| facts.summary.is_some() || !needs_description)
            .find(|facts| id.as_ref() == Some(&facts.entry_id) || facts.is_at(url))
            .map(|facts| facts.entry_id)
    }))
}

/// Vrai si cette Capture est celle de la page à cette adresse.
pub(super) fn is_page_at(manifest: &Manifest, url: &str) -> bool {
    let is_page = manifest.proof.mime == "text/html"
        && manifest
            .remote_provenance
            .as_ref()
            .is_some_and(|remote| remote.platform.is_none());
    is_page && is_same_address(&manifest.source.locator, url)
}

/// L'adresse à relire pour la page d'une Entrée : celle qui avait été demandée, dont vient
/// l'Identité de la Source.
pub(super) fn page_source(entry_id: &str) -> Result<String> {
    validate_entry_id(entry_id)?;
    let removals = Removals::load()?;
    let page = list_manifests()?
        .into_iter()
        .filter(|manifest| {
            self::entry_id(&knowledge_source_identity(manifest)) == entry_id
                && !removals.has(manifest)
        })
        .max_by_key(|manifest| manifest.capture_version)
        .context("Cette fiche n'existe pas.")?;
    if Kind::of(&page) != Kind::Page {
        bail!("Seule une page web peut être relue.");
    }
    let remote = page
        .remote_provenance
        .context("Cette page n'a pas d'adresse.")?;
    std::iter::once(remote.requested_url)
        .chain(remote.redirect_chain)
        .chain([page.source.locator])
        .find(|url| sha256_bytes(url.as_bytes()) == page.source.sha256)
        .context("L'adresse d'origine de cette page n'est pas connue.")
}

/// Vrai si deux adresses mènent à la même Source.
pub(super) fn is_same_address(left: &str, right: &str) -> bool {
    let of = |link| shared_source(link).map(|source| address(&source.into_url()));
    matches!((of(left), of(right)), (Ok(left), Ok(right)) if left == right)
}

/// La Source que désigne le code d'une adresse, comme `DGh3xYz` dans `/reel/DGh3xYz/`.
pub(super) fn has_code(facts: &Facts, code: &str) -> bool {
    ["instagram", youtube_capture::PLATFORM]
        .iter()
        .any(|platform| facts.entry_id == entry_id(&format!("social:{platform}:{code}")))
}

/// Vrai pour un Énoncé recopié d'un texte de la Source, que `texts` permet de relire.
pub(super) fn is_copy(statement: &KnowledgeStatement, texts: &[super::library::TextEntry]) -> bool {
    let is_copied = matches!(
        origin(statement),
        Origin::Caption
            | Origin::Transcript
            | Origin::UncertainTranscript
            | Origin::Screen
            | Origin::Text
    );
    is_copied
        && anchored_artifact(statement)
            .is_some_and(|id| texts.iter().any(|text| text.artifact_id == id))
}

/// Identifiant de l'Entrée d'une publication Instagram, ou d'un profil.
fn post_entry_id(post: &str) -> String {
    entry_id(&format!("social:instagram:{post}"))
}

pub(super) fn entry_id(identity: &str) -> String {
    sha256_bytes(identity.as_bytes())
        .chars()
        .take(ENTRY_ID_CHARS)
        .collect()
}

/// Identifiant de l'Entrée d'un lien, connu avant sa Capture. `None` pour un post
/// dont seule la Capture lit l'identité.
pub(super) fn entry_id_for_url(url: &str) -> Option<String> {
    match shared_source(url).ok()? {
        SharedSource::Instagram { post, .. } => Some(post_entry_id(&post)),
        SharedSource::YouTube { id, .. } => Some(entry_id(&format!(
            "social:{}:{id}",
            youtube_capture::PLATFORM
        ))),
        SharedSource::LinkedIn { .. } => None,
        SharedSource::Page { url } => Some(entry_id_for_content(&sha256_bytes(url.as_bytes()))),
    }
}

/// Comme [`entry_id_for_url`], sauf pour une page : une redirection peut mener sa Capture à une
/// autre Entrée.
pub(super) fn post_id_for_url(url: &str) -> Option<String> {
    entry_id_for_url(url).filter(|_| !matches!(shared_source(url), Ok(SharedSource::Page { .. })))
}

/// Identifiant de l'Entrée d'un fichier, d'après l'empreinte de son contenu.
pub(super) fn entry_id_for_content(sha256: &str) -> String {
    entry_id(&format!("source:{sha256}"))
}

/// Identifiant de l'Entrée d'un Envoi. Sa Capture fait foi dès qu'elle existe.
pub(super) fn entry_id_for_send(url: &str, capture_id: Option<&str>) -> Option<String> {
    capture_id
        .and_then(|capture_id| capture(capture_id).ok())
        .map(|(_, manifest)| entry_id(&knowledge_source_identity(&manifest)))
        .or_else(|| entry_id_for_url(url))
}

/// Ce qu'un lien partagé désigne. Une nouvelle sorte de lien s'ajoute ici.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SharedSource {
    /// Un post, ou un profil d'après `instagram_profile::post_id`.
    Instagram {
        url: String,
        post: String,
    },
    LinkedIn {
        url: String,
    },
    YouTube {
        url: String,
        id: String,
    },
    Page {
        url: String,
    },
}

impl SharedSource {
    /// Adresse confiée à la Capture, la même pour toutes les formes d'un lien.
    pub(super) fn into_url(self) -> String {
        match self {
            Self::Instagram { url, .. }
            | Self::LinkedIn { url }
            | Self::YouTube { url, .. }
            | Self::Page { url } => url,
        }
    }

    /// Jusqu'où la visite de ce lien peut aller. `l.instagram.com` et certaines adresses de
    /// `LinkedIn` renvoient vers n'importe quel site : seule la forme exacte d'un post compte.
    pub(super) fn reach(&self) -> Reach {
        const POSTS: [&str; 7] = [
            "https://www.instagram.com/",
            "https://www.linkedin.com/posts/",
            "https://www.linkedin.com/feed/update/",
            "https://www.linkedin.com/pulse/",
            "https://linkedin.com/posts/",
            "https://linkedin.com/feed/update/",
            "https://linkedin.com/pulse/",
        ];
        match self {
            Self::YouTube { .. } => Reach::Platform,
            Self::Instagram { url, .. } | Self::LinkedIn { url }
                if POSTS.iter().any(|post| url.starts_with(post))
                    && !url.to_ascii_lowercase().contains("%2f") =>
            {
                Reach::Platform
            }
            Self::Instagram { .. } | Self::LinkedIn { .. } | Self::Page { .. } => Reach::Anywhere,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reach {
    /// Un post ou un profil, lu chez sa plateforme seulement.
    Platform,
    Anywhere,
}

/// Reconnaît un lien partagé, ou dit en français pourquoi il est refusé. Ne lit
/// pas le DNS : la Capture vérifie elle-même où mène l'adresse.
pub(super) fn shared_source(link: &str) -> std::result::Result<SharedSource, &'static str> {
    let canonical = canonical_batch_source(link.trim().to_string());
    let mut url = Url::parse(&canonical).map_err(|_| "Ce lien n'est pas une adresse web.")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Ce lien n'est pas une adresse web.");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Ce lien contient un identifiant ou un mot de passe.");
    }
    if crate::web::has_private_host(&url) {
        return Err(PRIVATE_ADDRESS);
    }
    let host = url.host_str().unwrap_or_default().trim_end_matches('.');
    let belongs_to = |domain: &str| {
        host.strip_suffix(domain)
            .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('.'))
    };
    if belongs_to("instagram.com") {
        let mut segments = url.path_segments().into_iter().flatten();
        let post = match (segments.next(), segments.next()) {
            (Some("p" | "reel" | "tv"), Some(post)) if !post.is_empty() => post.to_string(),
            _ => instagram_profile::username_of(&canonical)
                .map(|username| instagram_profile::post_id(&username))
                .ok_or("Sur Instagram, seuls les posts, les reels et les profils sont acceptés.")?,
        };
        return Ok(SharedSource::Instagram {
            url: canonical,
            post,
        });
    }
    if belongs_to("youtube.com") || belongs_to("youtu.be") {
        return youtube_capture::Target::of(&canonical)
            .map(|target| SharedSource::YouTube {
                url: canonical,
                id: target.into_id(),
            })
            .ok_or(
                "Sur YouTube, seuls les vidéos et les posts sont acceptés, pas les chaînes ni les playlists.",
            );
    }
    let is_linkedin = matches!(host, "linkedin.com" | "www.linkedin.com");
    // Une fragment `#/` ou `#!` choisit la page dans certaines apps web.
    if !url
        .fragment()
        .is_some_and(|fragment| fragment.starts_with(['/', '!']))
    {
        url.set_fragment(None);
    }
    remove_tracking(&mut url);
    let url = url.to_string();
    Ok(if is_linkedin {
        SharedSource::LinkedIn { url }
    } else {
        SharedSource::Page { url }
    })
}

/// Retire les paramètres de suivi, qui changent à chaque partage de la même page.
/// Les autres sont gardés tels quels, sans être réencodés.
fn remove_tracking(url: &mut Url) {
    let Some(query) = url.query() else {
        return;
    };
    let kept = query
        .split('&')
        .filter(|pair| !is_tracking(pair))
        .collect::<Vec<_>>()
        .join("&");
    if kept.len() != query.len() {
        url.set_query((!kept.is_empty()).then_some(kept.as_str()));
    }
}

fn points(card: &KnowledgeCardRecord) -> Vec<String> {
    card.statements
        .iter()
        .filter(|statement| statement.id.starts_with("description-point-"))
        .map(|statement| statement.text.clone())
        .collect()
}

fn origin(statement: &KnowledgeStatement) -> Origin {
    match statement.id.as_str() {
        "description-resume" => return Origin::Summary,
        "description-outils" => return Origin::Tools,
        "description-visuel" => return Origin::Visual,
        id if id.starts_with("description-point-") => return Origin::Point,
        _ => {}
    }
    let artifact_id = anchored_artifact(statement).unwrap_or_default();
    if matches!(
        artifact_id,
        "extraction-caption" | crate::profile_derive::POSTS
    ) {
        Origin::Caption
    } else if artifact_id.ends_with("-uncertain-transcription") {
        Origin::UncertainTranscript
    } else if artifact_id.ends_with("-transcription") {
        Origin::Transcript
    } else if artifact_id.ends_with("-ocr") {
        Origin::Screen
    } else if artifact_id == "extraction-markdown"
        || artifact_id == "extraction-pdf-text"
        || artifact_id == "proof-source"
    {
        Origin::Text
    } else {
        Origin::Other
    }
}

fn anchored_artifact(statement: &KnowledgeStatement) -> Option<&str> {
    statement
        .anchors
        .first()?
        .pointer("/reference/artifact_id")?
        .as_str()
}

fn extraction_text(
    directory: &Path,
    manifest: &Manifest,
    selects: impl Fn(&str) -> bool,
) -> Result<Option<String>> {
    let mut texts = Vec::new();
    for extraction in &manifest.extractions {
        if !selects(&extraction.artifact_id) {
            continue;
        }
        let path = derive::artifact_path(directory, &artifact_from_extraction(extraction))?;
        let text = fs::read_to_string(&path)
            .with_context(|| format!("reading Extraction {}", path.display()))?;
        let text = text.trim();
        if !text.is_empty() {
            texts.push(text.to_string());
        }
    }
    Ok((!texts.is_empty()).then(|| texts.join("\n\n")))
}

/// Thème de repli pour les Fiches décrites avant que le modèle ne le donne.
fn inferred_theme(texts: &[&str]) -> &'static str {
    let tokens = texts
        .iter()
        .flat_map(|text| knowledge_tokens(text))
        .collect::<Vec<_>>();
    let has = |words: &[&str]| tokens.iter().any(|token| words.contains(&token.as_str()));
    let design = has(&[
        "design",
        "ui",
        "ux",
        "interface",
        "interfaces",
        "maquette",
        "maquettes",
    ]);
    if design && has(&["ia", "ai", "prompt", "prompts", "claude", "chatgpt", "llm"]) {
        "Design avec l'IA"
    } else if has(&["dashboard", "dashboards"]) {
        "Dashboard"
    } else if has(&["kanban", "tableau", "tableaux", "table", "tables"]) {
        "Liste"
    } else if design {
        "Interface"
    } else if has(&["saas", "startup", "mrr"]) {
        "Conseil SaaS"
    } else if has(&["agent", "agents", "rag", "mcp", "llm", "claude", "chatgpt"]) {
        "Agents et outils IA"
    } else if has(&["github", "opensource", "docker", "api", "framework"]) {
        "Outils et open source"
    } else {
        OTHER_THEME
    }
}

fn media(manifest: &Manifest) -> Vec<Media> {
    std::iter::once(&manifest.proof)
        .chain(&manifest.artifacts)
        .filter(|proof| {
            proof.mime.starts_with("video/")
                || proof.mime.starts_with("image/")
                || matches!(Kind::of(manifest), Kind::Pdf | Kind::Text)
        })
        .map(|proof| Media {
            artifact_id: proof.artifact_id.clone(),
            mime: proof.mime.clone(),
        })
        .collect()
}

/// Durée donnée par la plateforme, sinon lue dans la première vidéo.
fn duration(directory: &Path, manifest: &Manifest) -> Option<f64> {
    platform_duration(directory, manifest).or_else(|| {
        let video = std::iter::once(&manifest.proof)
            .chain(&manifest.artifacts)
            .find(|proof| proof.mime.starts_with("video/"))?;
        let path = derive::artifact_path(directory, &artifact_from_proof(video)).ok()?;
        video_duration(&path, &video.sha256)
    })
}

/// Durée mesurée par `ffprobe` une fois par vidéo, puis gardée en cache. Une vidéo
/// illisible y laisse un fichier vide, pour ne pas être mesurée à chaque lecture.
fn video_duration(video: &Path, sha256: &str) -> Option<f64> {
    let cache = cache_dir("durations").ok()?;
    let path = cache.join(sha256);
    let measured = if let Ok(measured) = fs::read_to_string(&path) {
        measured
    } else {
        let mut command = Command::new("ffprobe");
        command
            .args(["-v", "error", "-show_entries", "format=duration"])
            .args(["-of", "csv=p=0"])
            .arg(video)
            .stdin(Stdio::null());
        let output = confine::output(&mut command, None, Network::None).ok()?;
        let measured = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let temporary = cache.join(format!(".{}", unique_id()));
        fs::write(&temporary, &measured)
            .and_then(|()| fs::rename(&temporary, &path))
            .ok()?;
        measured
    };
    measured.parse().ok().filter(|seconds| *seconds > 0.0)
}

pub(super) fn cache_dir(name: &str) -> Result<PathBuf> {
    let path = dirs::cache_dir()
        .context("resolving cache directory")?
        .join("mnesie")
        .join(name);
    fs::create_dir_all(&path).with_context(|| format!("creating {}", path.display()))?;
    Ok(path)
}

fn platform_duration(directory: &Path, manifest: &Manifest) -> Option<f64> {
    if manifest.proof.mime != "application/json" {
        return None;
    }
    let path = derive::artifact_path(directory, &artifact_from_proof(&manifest.proof)).ok()?;
    let metadata: Value = read_json(&path).ok()?;
    metadata
        .get("duration")
        .or_else(|| metadata.pointer("/entries/0/duration"))
        .and_then(Value::as_f64)
        .filter(|duration| *duration > 0.0)
}

fn thumbnail_source(manifest: &Manifest) -> Option<ArtifactMetadata> {
    let image = std::iter::once(&manifest.proof)
        .chain(&manifest.artifacts)
        .find(|proof| proof.mime.starts_with("image/") || proof.mime == "application/pdf")
        .map(artifact_from_proof);
    image.or_else(|| cover_frame(&manifest.extractions).map(artifact_from_extraction))
}

/// Première image de la vidéo, sauf si elle est presque unie : son fichier est alors
/// bien plus léger que celui de l'image la plus détaillée, qui la remplace.
fn cover_frame(extractions: &[Extraction]) -> Option<&Extraction> {
    let frames = || {
        extractions
            .iter()
            .filter(|extraction| extraction.mime.starts_with("image/"))
    };
    let first = frames().next()?;
    let detailed = frames().max_by_key(|frame| frame.size_bytes)?;
    let is_plain = first.size_bytes.saturating_mul(PLAIN_FRAME_RATIO) < detailed.size_bytes;
    Some(if is_plain { detailed } else { first })
}

/// Miniature JPEG d'une Entrée, produite une fois puis gardée en cache.
pub(super) fn thumbnail(capture_id: &str) -> Result<Option<PathBuf>> {
    let (directory, manifest) = capture(capture_id)?;
    let Some(source) = thumbnail_source(&manifest) else {
        return Ok(None);
    };
    resized(&directory, &source, THUMBNAIL_WIDTH, None).map(Some)
}

/// Couverture d'un post d'un profil ou image d'une vidéo, réduite.
pub(super) fn cover(capture_id: &str, artifact_id: &str) -> Result<PathBuf> {
    let (directory, manifest) = capture(capture_id)?;
    let source = super::artifact_for(&manifest, artifact_id).context("unknown cover")?;
    resized(&directory, &source, COVER_WIDTH, None)
}

/// Image d'une Source, assez grande pour que Claude en lise les détails.
pub(super) fn view(capture_id: &str, artifact_id: &str) -> Result<PathBuf> {
    let (directory, manifest) = capture(capture_id)?;
    let source = super::artifact_for(&manifest, artifact_id).context("unknown image")?;
    resized(&directory, &source, VIEW_WIDTH, Some(VIEW_HEIGHT))
}

/// Image JPEG d'un artefact, à cette largeur et cette hauteur au plus, produite une fois.
fn resized(
    directory: &Path,
    source: &ArtifactMetadata,
    width: u32,
    height: Option<u32>,
) -> Result<PathBuf> {
    let cache = cache_dir("thumbnails")?;
    let size = height.map_or_else(|| width.to_string(), |height| format!("{width}x{height}"));
    let path = cache.join(format!("{}-{size}.jpg", source.sha256));
    if path
        .try_exists()
        .with_context(|| format!("checking thumbnail {}", path.display()))?
    {
        return Ok(path);
    }
    let temporary = cache.join(format!(".{}.jpg", unique_id()));
    let original = derive::artifact_path(directory, source)?;
    let mut command = if source.mime == "application/pdf" {
        // `pdftoppm` ajoute lui-même `.jpg`.
        let mut command = Command::new("pdftoppm");
        command
            .args([
                "-jpeg",
                "-singlefile",
                "-f",
                "1",
                "-l",
                "1",
                "-scale-to-y",
                "-1",
            ])
            .args(["-scale-to-x", &width.to_string()])
            .arg(&original)
            .arg(temporary.with_extension(""));
        command
    } else {
        let scale = height.map_or_else(
            || format!("scale='min({width},iw)':-2"),
            |height| {
                format!("scale='min({width},iw)':'min({height},ih)':force_original_aspect_ratio=decrease")
            },
        );
        let mut command = Command::new("ffmpeg");
        command
            .args(["-nostdin", "-v", "error", "-y", "-i"])
            .arg(&original)
            .args(["-vf", &scale])
            .args(["-frames:v", "1", "-q:v", "4"])
            .arg(&temporary);
        command
    };
    let output = confine::output(command.stdin(Stdio::null()), Some(&cache), Network::None)?;
    if !output.status.success() {
        drop(fs::remove_file(&temporary));
        bail!(
            "the thumbnail could not be prepared: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    fs::rename(&temporary, &path)
        .with_context(|| format!("publishing thumbnail {}", path.display()))?;
    Ok(path)
}

/// Chemin et type d'une image ou d'une vidéo conservée comme preuve.
pub(super) fn media_file(capture_id: &str, artifact_id: &str) -> Result<Option<(PathBuf, String)>> {
    let (directory, manifest) = capture(capture_id)?;
    let is_media = media(&manifest)
        .iter()
        .any(|media| media.artifact_id == artifact_id);
    super::artifact_for(&manifest, artifact_id)
        // Une image tirée d'une vidéo se regarde aussi en entier.
        .filter(|artifact| is_media || artifact.mime.starts_with("image/"))
        .map(|artifact| {
            Ok((
                derive::artifact_path(&directory, &artifact)?,
                artifact.mime.clone(),
            ))
        })
        .transpose()
}

pub(super) fn capture(capture_id: &str) -> Result<(PathBuf, Manifest)> {
    super::validate_id(capture_id, "capture")?;
    let directory = captures_dir()?.join(capture_id);
    let manifest = read_json(&directory.join("manifest.json"))?;
    Ok((directory, manifest))
}

/// Enregistre la note et le thème choisis. Un champ absent garde sa valeur, un
/// champ vide l'efface. Une note déjà plus longue que la limite se corrige sans s'allonger, et
/// son texte d'origine peut toujours revenir.
pub(super) fn annotate(entry_id: &str, change: &Change<'_>) -> Result<()> {
    let known = read_annotation(entry_id)?;
    let max_note = known
        .labels
        .note
        .iter()
        .chain(known.dictation.iter().filter_map(Dictation::original))
        .map(|note| note.chars().count())
        .fold(MAX_NOTE_CHARS, usize::max);
    change_annotation(entry_id, change, max_note, History::Skip).map(drop)
}

/// Pose la note et le thème donnés avec un Envoi. Une note déjà là est gardée : la nouvelle la
/// suit, même si les deux ensemble dépassent la limite. Elle prend la place de `replaced`, la
/// version que ce même Envoi avait posée.
pub(super) fn annotate_send(
    entry_id: &str,
    change: &Change<'_>,
    replaced: Option<&str>,
) -> Result<()> {
    let Some(note) = change.note else {
        return annotate(entry_id, change);
    };
    let title = validate_change(change)?;
    let Annotation {
        labels, dictation, ..
    } = read_annotation(entry_id)?;
    let shown = labels.note.unwrap_or_default();
    let original = dictation.as_ref().and_then(Dictation::original);
    if let (Wording::Written, None, Some(original)) = (change.wording, replaced, original) {
        let longer = joined(original, None, note);
        let change = Change {
            note: Some(&joined(&shown, None, note)),
            ..*change
        };
        return revise(entry_id, History::Skip, |annotation| {
            annotation.apply(title, &change);
            annotation.dictation = Some(Dictation::Tidied { original: longer });
        })
        .map(drop);
    }
    // `replaced` et ce qui reste à nettoyer se lisent dans le texte d'origine.
    let whole = joined(original.map_or(&shown, |original| original), replaced, note);
    let change = Change {
        note: Some(&whole),
        ..*change
    };
    revise(entry_id, History::Skip, |annotation| {
        annotation.apply(title, &change);
    })
    .map(drop)
}

/// Ajoute une note à la suite d'une autre, sauf si elle y est déjà.
fn joined(known: &str, replaced: Option<&str>, note: &str) -> String {
    let kept = replaced
        .and_then(|replaced| known.strip_suffix(replaced.trim()))
        .filter(|kept| kept.is_empty() || kept.ends_with('\n'))
        .unwrap_or(known)
        .trim();
    let note = note.trim();
    if format!("\n{kept}\n").contains(&format!("\n{note}\n")) {
        return kept.to_string();
    }
    format!("{kept}\n{note}").trim().to_string()
}

/// Les notes dictées qui attendent leur nettoyage, avec l'identifiant de leur Entrée.
pub(super) fn waiting_dictations() -> Result<Vec<(String, String)>> {
    let files = match fs::read_dir(annotations_dir()?) {
        Ok(files) => files,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context("listing Annotations"),
    };
    let mut waiting = Vec::new();
    for file in files {
        let path = file.context("reading Annotation directory entry")?.path();
        let Some(entry_id) = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|id| validate_entry_id(id).is_ok())
        else {
            continue;
        };
        match read_annotation(entry_id) {
            Ok(Annotation {
                labels: Labels {
                    note: Some(note), ..
                },
                dictation: Some(Dictation::Waiting),
                ..
            }) => waiting.push((entry_id.to_string(), note)),
            Ok(_) => {}
            Err(error) => eprintln!("annotation {entry_id} illisible : {error:#}"),
        }
    }
    Ok(waiting)
}

/// Remplace une note dictée par sa version nettoyée, et garde l'originale. Sans version
/// nettoyée, la note reste telle que dictée. Une note changée entre-temps n'est pas touchée.
pub(super) fn tidy(entry_id: &str, dictated: &str, tidied: Option<String>) -> Result<()> {
    revise(entry_id, History::Skip, |annotation| {
        if annotation.dictation != Some(Dictation::Waiting)
            || annotation.labels.note.as_deref() != Some(dictated)
        {
            return;
        }
        annotation.dictation = None;
        if let Some(tidied) = tidied.filter(|tidied| tidied != dictated) {
            annotation.labels.note = Some(tidied);
            annotation.dictation = Some(Dictation::Tidied {
                original: dictated.to_string(),
            });
        }
    })
    .map(drop)
}

/// Fait un changement que la personne a dicté à un Agent. L'état d'avant est gardé et rendu.
pub(super) fn amend(entry_id: &str, change: &Change<'_>) -> Result<Labels> {
    change_annotation(entry_id, change, MAX_NOTE_CHARS, History::Keep)
}

#[derive(Clone, Copy)]
enum History {
    Keep,
    Skip,
}

fn change_annotation(
    entry_id: &str,
    change: &Change<'_>,
    max_note: usize,
    history: History,
) -> Result<Labels> {
    let title = validate(change, max_note)?;
    revise(entry_id, history, |annotation| {
        annotation.apply(title, change);
    })
}

/// Modifie une Annotation sur le disque. Rend l'état d'avant.
fn revise(entry_id: &str, history: History, edit: impl FnOnce(&mut Annotation)) -> Result<Labels> {
    let path = annotation_path(entry_id)?;
    let mut annotation = read_annotation(entry_id)?;
    let previous = annotation.labels.clone();
    edit(&mut annotation);
    let is_changed = annotation.labels != previous;
    if matches!(history, History::Keep) && is_changed {
        annotation.history.push(Version {
            labels: previous.clone(),
            replaced_at: now_secs(),
        });
    }
    annotation.updated_at = now_secs();
    write_annotation(&path, &annotation)?;
    if is_changed && let Err(error) = rebuild_knowledge_index() {
        record_knowledge_degradation(&error);
    }
    Ok(previous)
}

/// Une correction garde ce que la personne avait ajouté à la version d'avant.
pub(super) fn copy_annotation(from: &str, to: &str) -> Result<()> {
    match read_json::<Annotation>(&annotation_path(from)?) {
        Ok(annotation) => write_annotation(&annotation_path(to)?, &annotation),
        Err(error) if is_not_found(&error) => Ok(()),
        Err(error) => Err(error),
    }
}

fn write_annotation(path: &Path, annotation: &Annotation) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    write_json(path, annotation)
}

/// Refuse un changement impossible avant de rien écrire. Rend son titre, sur une ligne.
pub(super) fn validate_change(change: &Change<'_>) -> Result<Option<String>> {
    validate(change, MAX_NOTE_CHARS)
}

fn validate(change: &Change<'_>, max_note: usize) -> Result<Option<String>> {
    if let Some(theme) = change.theme
        && !theme.is_empty()
        && !THEMES.contains(&theme)
    {
        bail!("unknown theme");
    }
    validate_note(change.note, max_note)?;
    change.title.map(valid_title).transpose()
}

fn validate_note(note: Option<&str>, max: usize) -> Result<()> {
    if note.is_some_and(|note| note.chars().count() > max) {
        bail!("note must not exceed {max} characters");
    }
    Ok(())
}

/// Titre sur une ligne, vide ou non.
pub(super) fn valid_title(title: &str) -> Result<String> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.chars().count() > MAX_TITLE_CHARS {
        return Err(structured_error(
            "invalid_title",
            format!("title must not exceed {MAX_TITLE_CHARS} characters"),
        ));
    }
    Ok(title)
}

/// Titre et thème montrés partout : ceux de la personne, sinon de la Fiche, sinon de l'Ajout.
pub(super) fn labels(
    manifest: &Manifest,
    additions: &Additions,
    card_title: Option<String>,
    card_theme: Option<String>,
) -> Result<Labels> {
    let chosen = read_annotation(&entry_id(&knowledge_source_identity(manifest)))?.labels;
    let addition = additions.of(manifest);
    Ok(Labels {
        title: chosen
            .title
            .or_else(|| card_title.filter(|title| !title.trim().is_empty()))
            .or_else(|| addition.and_then(|addition| addition.title.clone())),
        theme: chosen
            .theme
            .or(card_theme)
            .or_else(|| addition.and_then(|addition| addition.theme.clone())),
        note: chosen.note,
    })
}

fn read_annotation(entry_id: &str) -> Result<Annotation> {
    match read_json(&annotation_path(entry_id)?) {
        Ok(annotation) => Ok(annotation),
        Err(error) if is_not_found(&error) => Ok(Annotation::default()),
        Err(error) => Err(error),
    }
}

pub(super) fn validate_entry_id(entry_id: &str) -> Result<()> {
    if entry_id.len() != ENTRY_ID_CHARS || !entry_id.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("invalid Library Entry identifier");
    }
    Ok(())
}

pub(super) fn annotations_dir() -> Result<PathBuf> {
    Ok(repository_dir()?.join("annotations"))
}

fn annotation_path(entry_id: &str) -> Result<PathBuf> {
    validate_entry_id(entry_id)?;
    Ok(annotations_dir()?.join(format!("{entry_id}.json")))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{
        OTHER_THEME, SharedSource, THEMES, entry_id, entry_id_for_url, inferred_theme,
        is_same_address, shared_source,
    };

    #[test]
    fn the_same_post_has_one_identifier_whatever_its_link() {
        let expected = Some(entry_id("social:instagram:EXAMPLE"));

        for link in [
            "https://www.instagram.com/reel/EXAMPLE/?igsh=abc",
            "https://instagram.com/p/EXAMPLE",
            "https://www.instagram.com/someone/reel/EXAMPLE/",
            "https://www.instagram.com/reels/EXAMPLE/",
        ] {
            assert_eq!(entry_id_for_url(link), expected, "{link}");
        }
        let profile = Some(entry_id("social:instagram:@someone"));
        for link in [
            "https://www.instagram.com/Someone?cnvx=abc",
            "https://instagram.com/someone/",
        ] {
            assert_eq!(entry_id_for_url(link), profile, "{link}");
        }
        assert_eq!(
            entry_id_for_url("https://www.instagram.com/reels/audio/123/"),
            None
        );
    }

    #[test]
    fn links_to_one_page_are_recognised_as_the_same() {
        let page = "https://example.com/a?id=2";
        for same in [
            "http://www.example.com/a/?id=2",
            "https://example.com/a?ref=newsletter&id=2&si=x",
            "https://example.com/a?id=2&utm_source=x#part",
        ] {
            assert!(is_same_address(page, same), "{same}");
        }
        for other in [
            "https://example.com/a",
            "https://example.com/a?id=3",
            "https://example.com/a?id=2#/autre",
            "https://blog.example.com/a?id=2",
            "pas un lien",
        ] {
            assert!(!is_same_address(page, other), "{other}");
        }
    }

    #[test]
    fn a_page_has_one_address_whatever_its_tracking_parameters() {
        for (link, expected) in [
            (
                "https://example.com/a?utm_source=x&id=2&fbclid=y#part",
                "https://example.com/a?id=2",
            ),
            (
                "https://example.com/a?q=a+b%20c",
                "https://example.com/a?q=a+b%20c",
            ),
            ("https://example.com/?igsh=abc", "https://example.com/"),
            (
                "https://example.com/app#/page/2",
                "https://example.com/app#/page/2",
            ),
            (
                "https://notinstagram.com/reel/EXAMPLE/",
                "https://notinstagram.com/reel/EXAMPLE/",
            ),
        ] {
            let page = SharedSource::Page {
                url: expected.to_string(),
            };
            assert_eq!(shared_source(link).unwrap(), page);
            assert_eq!(entry_id_for_url(link), entry_id_for_url(expected));
        }
        assert_eq!(entry_id_for_url("https://www.linkedin.com/posts/a"), None);
    }

    #[test]
    fn every_link_to_a_video_leads_to_one_entry() {
        let expected = shared_source("https://www.youtube.com/watch?v=7gT8VyDOW-I").unwrap();
        for link in [
            "https://youtu.be/7gT8VyDOW-I?si=abc",
            "https://m.youtube.com/watch?v=7gT8VyDOW-I&t=60",
            "https://www.youtube.com/shorts/7gT8VyDOW-I",
        ] {
            assert_eq!(shared_source(link).unwrap(), expected, "{link}");
            assert_eq!(
                entry_id_for_url(link),
                Some(entry_id("social:youtube:7gT8VyDOW-I"))
            );
        }
    }

    #[test]
    fn a_youtube_post_has_its_own_entry() {
        let id = "UgkxlhxIqTnUKILd1IqlP7G6aSiP4W-RwFia";
        let expected = Some(entry_id(&format!("social:youtube:{id}")));
        for host in ["youtube.com", "www.youtube.com", "m.youtube.com"] {
            let link = format!("https://{host}/post/{id}?si=abc");
            assert_eq!(
                shared_source(&link).unwrap().into_url(),
                format!("https://www.youtube.com/post/{id}")
            );
            assert_eq!(entry_id_for_url(&link), expected, "{link}");
        }
    }

    #[test]
    fn a_link_that_cannot_be_captured_is_refused_with_its_reason() {
        for (link, reason) in [
            ("ftp://example.com/", "adresse web"),
            ("https://user:secret@example.com/", "mot de passe"),
            ("http://localhost:8420/", "publique"),
            ("http://192.168.1.1/", "publique"),
            ("http://[::ffff:10.0.0.1]/", "publique"),
            ("https://www.instagram.com/explore/", "Instagram"),
            ("https://youtu.be/abc", "YouTube"),
            ("https://www.youtube.com/@chaine", "YouTube"),
        ] {
            assert!(shared_source(link).unwrap_err().contains(reason), "{link}");
        }
    }

    #[test]
    fn a_theme_is_inferred_from_what_the_card_says() {
        assert_eq!(inferred_theme(&["Un dashboard sombre"]), "Dashboard");
        assert_eq!(
            inferred_theme(&["Prompts pour créer une interface"]),
            "Design avec l'IA"
        );
        assert_eq!(inferred_theme(&["Un kanban compact"]), "Liste");
        assert_eq!(
            inferred_theme(&["Mémoire d'un agent avec un RAG"]),
            "Agents et outils IA"
        );
        assert_eq!(
            inferred_theme(&["Un outil à lancer avec Docker"]),
            "Outils et open source"
        );
        assert_eq!(inferred_theme(&["Recette de crêpes"]), "Autre");
    }

    #[test]
    fn the_app_knows_every_theme() {
        let phone = include_str!("../../../../packages/interface/phone.js");
        let views = include_str!("../../../../packages/interface/filters.js");
        for theme in THEMES {
            assert!(phone.contains(theme), "{theme} is missing from phone.js");
            assert!(
                theme == OTHER_THEME || views.contains(theme),
                "{theme} is missing from filters.js"
            );
        }
    }
}
