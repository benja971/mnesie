//! Lectures du Référentiel partagées par les interfaces de Mnésie. Chaque
//! fonction retourne une valeur et n'imprime rien.
//! Le schéma annonce les entiers en `i64` : Claude Code ignore le format `uint`.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use rmcp::schemars::{self, JsonSchema};
use serde::Serialize;

use super::additions::{self, Additions};
use super::entries::{Change, EntryDetail, Facts, Labels};
use super::key_images::{self, KeyImage};
use super::removals::{self, Removals};
use super::{
    KnowledgeCardRecord, Manifest, RankedResult, ReadRequest, RemoteProvenance, Why,
    artifact_from_extraction, artifact_from_proof, captures_dir, entries, find_knowledge,
    fold_accents, is_described, is_text_mime, knowledge_cards_of, knowledge_facts,
    knowledge_source_identity, knowledge_tokens, list_manifests, read_json, read_text_artifact,
    structured_error, validate_id, validate_page_limit,
};
use crate::remote_derive::THEMES;

/// Domaines dont un lien se colle souvent sans `https://`.
const LINK_DOMAINS: [&str; 4] = ["instagram.com", "linkedin.com", "youtube.com", "youtu.be"];
const CODE_CHARS: usize = 11;

#[derive(Serialize, JsonSchema)]
pub(super) struct SearchResults {
    /// Set only when the query is a link or the code of a post: whether the user saved that post.
    /// When false, tell the user that it is not in their library.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved: Option<bool>,
    /// Number of matching posts, on all pages.
    #[schemars(with = "i64")]
    pub total: usize,
    pub results: Vec<SearchResult>,
    /// Offset of the next page, absent on the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<i64>")]
    pub next_offset: Option<usize>,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct SearchResult {
    /// Identifier to pass to `get_record`.
    pub capture_id: String,
    pub title: String,
    /// Main subject, from a fixed list.
    pub theme: String,
    /// Address or local path of the post.
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_handle: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    /// The AI assistant that saved this on its own account. Absent when the user saved it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added_by: Option<String>,
    /// Day the user saved the post, in their time zone.
    pub added_on: String,
    /// Tools that the post cites.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<String>,
    /// Nature of `text`: `detail` for a rule of the record's `detail`, `summary` when no words
    /// were searched, else as in `get_record`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The statement or rule of the record that contains the most searched words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Absent when no words were searched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
}

/// Ce qu'on demande à [`search`]. Sans `query`, les ajouts les plus récents d'abord.
#[derive(Default)]
pub(super) struct SearchRequest {
    pub query: Option<String>,
    pub theme: Option<String>,
    pub account: Option<String>,
    pub tool: Option<String>,
    pub added_since: Option<String>,
    pub added_until: Option<String>,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct Record {
    /// Capture that this record describes: the latest one that a model described, else the latest.
    /// It can differ from the requested one when the post was captured again.
    pub capture_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Main subject, from a fixed list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_handle: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    /// The AI assistant that saved this. Absent when the user saved it. Without a `platform` or
    /// a web address, the assistant also wrote the text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added_by: Option<String>,
    /// What the user wrote about the post.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// What the record says about the post. Once a model described it, the sentences copied from
    /// its `texts` are left out: read them with `read_text`.
    pub statements: Vec<Statement>,
    /// What it takes to apply the post without seeing it again. Absent for a mere keepsake, or
    /// when it was never written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<EntryDetail>,
    /// Images whose text was read but left out of `detail`. Ask again with `with_screens` when
    /// the rules lack a value.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<i64>")]
    pub unread_screens: Option<usize>,
    /// What the transcription holds: `speech`, `none`, or `song`, the lyrics of background music,
    /// which say nothing about the post.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// Full texts of the post, to read with `read_text`.
    pub texts: Vec<TextEntry>,
    /// Other described captures of the same post, whose content differed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub other_capture_ids: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct Statement {
    pub id: String,
    /// attributed-declaration: the post says it. attributed-recommendation: the post advises it.
    /// observation: visible in the post. interpretation: concluded by the model that described it.
    /// uncertainty: cannot be established from the post.
    pub kind: String,
    pub text: String,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct TextEntry {
    /// `extraction-caption` is the caption, `…-transcription` the speech, `…-ocr` the on-screen
    /// text of one image.
    pub artifact_id: String,
    #[schemars(with = "i64")]
    pub size_bytes: u64,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct TextContent {
    pub text: String,
    /// Where to continue, absent at the end of the text.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<i64>")]
    pub next_offset: Option<u64>,
}

/// Des images d'une Source, à montrer à un modèle.
pub(super) struct Pictures {
    pub shown: Vec<Picture>,
    /// Nombre d'images proposées, sur toutes les pages.
    pub total: usize,
    pub next_offset: Option<usize>,
}

pub(super) struct Picture {
    pub artifact_id: String,
    pub time_secs: Option<f64>,
    /// L'image d'origine sur ce PC, sans réduction.
    pub path: PathBuf,
    pub jpeg: Vec<u8>,
}

/// Cherche dans les Fiches et retourne une page de Résultats, un par Source. Un lien, ou le
/// code d'un post, rend cette Source seule, ou dit qu'elle n'est pas gardée.
pub(super) fn search(request: &SearchRequest) -> Result<SearchResults> {
    validate_page_limit(request.limit)?;
    let query = request.query.as_deref().map_or("", str::trim);
    let additions = Additions::load()?;
    if let Some(link) = linked(query) {
        let found = entries::saved_post(&link)?;
        return one_post(found, &additions);
    }
    let filter = Filter::of(request)?;
    // Sans aucune Capture, l'Index n'existe pas encore : ce n'est pas une panne.
    if !has_captures()? {
        return page(Vec::new(), request, |facts| presented(facts, &additions));
    }
    if query.is_empty() {
        let mut facts = knowledge_facts()?;
        facts.retain(|facts| filter.keeps(facts));
        facts.sort_unstable_by(|left, right| {
            right
                .added_at
                .cmp(&left.added_at)
                .then_with(|| left.entry_id.cmp(&right.entry_id))
        });
        return page(facts, request, |facts| presented(facts, &additions));
    }
    let is_code = query
        .chars()
        .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'));
    if is_code
        && let Some(found) = knowledge_facts()?
            .into_iter()
            .find(|facts| entries::has_code(facts, query))
    {
        return one_post(Some(found), &additions);
    }
    let mut matches = find_knowledge(query)?.matches;
    if matches.is_empty() && is_code && looks_like_a_code(query) {
        return one_post(None, &additions);
    }
    matches.retain(|found| filter.keeps(&found.facts));
    page(matches, request, |found| {
        let RankedResult { result, why } = found.ranked;
        Ok(SearchResult {
            capture_id: result.reference.capture_id,
            source: result.source.locator,
            kind: Some(result.kind),
            text: Some(result.text),
            why: Some(why),
            ..presented(found.facts, &additions)?
        })
    })
}

/// Le lien que contient une Requête, même collé au milieu d'une phrase ou sans `https://`.
fn linked(query: &str) -> Option<String> {
    query.split_whitespace().find_map(|word| {
        let word = word.trim_matches(['<', '>', '(', ')', '"', ',']);
        let lower = word.to_ascii_lowercase();
        if lower.starts_with("https://") || lower.starts_with("http://") {
            return Some(word.to_string());
        }
        let host = lower.split_once('/').map_or("", |(host, _)| host);
        let is_link = lower.starts_with("www.")
            || LINK_DOMAINS.iter().any(|domain| {
                host.strip_suffix(domain)
                    .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('.'))
            });
        is_link.then(|| format!("https://{word}"))
    })
}

/// Un code de post Instagram ou `YouTube` a onze caractères, où la casse compte.
fn looks_like_a_code(query: &str) -> bool {
    query.len() == CODE_CHARS
        && query.bytes().any(|letter| letter.is_ascii_uppercase())
        && query.bytes().any(|letter| letter.is_ascii_lowercase())
}

fn one_post(found: Option<Facts>, additions: &Additions) -> Result<SearchResults> {
    let results = found.map(|facts| presented(facts, additions)).transpose()?;
    Ok(SearchResults {
        saved: Some(results.is_some()),
        total: usize::from(results.is_some()),
        results: results.into_iter().collect(),
        next_offset: None,
    })
}

fn page<T>(
    found: Vec<T>,
    request: &SearchRequest,
    shown: impl Fn(T) -> Result<SearchResult>,
) -> Result<SearchResults> {
    let total = found.len();
    Ok(SearchResults {
        saved: None,
        total,
        results: found
            .into_iter()
            .skip(request.offset)
            .take(request.limit)
            .map(shown)
            .collect::<Result<_>>()?,
        next_offset: Some(request.offset.saturating_add(request.limit))
            .filter(|next| *next < total),
    })
}

/// Une Source sans mots cherchés : son résumé la présente.
fn presented(facts: Facts, additions: &Additions) -> Result<SearchResult> {
    let added_at = i64::try_from(facts.added_at).context("converting the added date")?;
    let added_by = additions
        .at(&facts.entry_id, &facts.locator)
        .map(|one| one.agent.clone());
    Ok(SearchResult {
        added_by,
        capture_id: facts.capture_id,
        title: facts.title,
        theme: facts.theme,
        source: facts.locator,
        author: facts.author,
        account_handle: facts.handle,
        published_at: facts.published_at,
        added_on: Timestamp::from_second(added_at)
            .context("reading the added date")?
            .to_zoned_datetime(TimeZone::system())
            .date()
            .to_string(),
        tools: facts.tools,
        kind: facts.summary.is_some().then(|| "summary".to_string()),
        text: facts.summary,
        why: None,
    })
}

/// Les filtres d'une Requête, déjà vérifiés.
struct Filter {
    theme: Option<&'static str>,
    account: Option<String>,
    tool: Option<Vec<String>>,
    since: Option<Timestamp>,
    /// Exclu : le lendemain du dernier jour demandé.
    before: Option<Timestamp>,
}

impl Filter {
    fn of(request: &SearchRequest) -> Result<Self> {
        let asked = |value: &Option<String>| {
            value
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToString::to_string)
        };
        let day = |value: &Option<String>| {
            asked(value)
                .map(|day| {
                    day.parse::<Date>().map_err(|_| {
                        structured_error(
                            "invalid_request",
                            format!("{day} is not a date like 2026-01-31"),
                        )
                    })
                })
                .transpose()
        };
        let midnight = |day: Date| -> Result<Timestamp> {
            Ok(day
                .to_zoned_datetime(TimeZone::system())
                .context("reading a day in the local time zone")?
                .timestamp())
        };
        Ok(Self {
            theme: asked(&request.theme)
                .map(|theme| {
                    THEMES
                        .into_iter()
                        .find(|known| folded(known) == folded(&theme))
                        .ok_or_else(|| {
                            structured_error(
                                "invalid_request",
                                format!("unknown theme. Themes: {}", THEMES.join(", ")),
                            )
                        })
                })
                .transpose()?,
            account: asked(&request.account).map(|name| folded(name.trim_start_matches('@'))),
            tool: asked(&request.tool).map(|name| knowledge_tokens(&name)),
            since: day(&request.added_since)?.map(midnight).transpose()?,
            before: day(&request.added_until)?
                .map(|day| midnight(day.tomorrow().context("reading the day after")?))
                .transpose()?,
        })
    }

    fn keeps(&self, facts: &Facts) -> bool {
        let added = i64::try_from(facts.added_at)
            .ok()
            .and_then(|secs| Timestamp::from_second(secs).ok());
        self.theme.is_none_or(|theme| facts.theme == theme)
            && self.account.as_ref().is_none_or(|name| {
                [&facts.author, &facts.handle]
                    .into_iter()
                    .flatten()
                    .any(|known| folded(known).contains(name))
            })
            && self.tool.as_ref().is_none_or(|name| {
                let cited = facts.tools.as_deref().map(knowledge_tokens);
                cited.is_some_and(|cited| {
                    !name.is_empty() && cited.windows(name.len()).any(|words| words == name)
                })
            })
            && self.since.is_none_or(|since| added >= Some(since))
            && self
                .before
                .is_none_or(|before| added.is_some_and(|added| added < before))
    }
}

fn folded(value: &str) -> String {
    fold_accents(&value.to_lowercase())
}

fn has_captures() -> Result<bool> {
    let mut entries = fs::read_dir(captures_dir()?).context("listing Captures")?;
    Ok(entries.any(|entry| {
        entry.is_ok_and(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
    }))
}

fn manifest(capture_id: &str) -> Result<Manifest> {
    validate_id(capture_id, "capture")?;
    read_json(&captures_dir()?.join(capture_id).join("manifest.json"))
}

/// Rang d'une Fiche parmi celles de sa Source : la plus grande la représente.
/// Une recapture sans média ne doit pas cacher la description d'une ancienne.
pub(super) fn card_priority(card: &KnowledgeCardRecord) -> (bool, u64, u64, String) {
    (
        is_described(&card.statements),
        card.capture_published_at,
        card.derivative.created_at,
        card.derivative.reference.artifact_id.clone(),
    )
}

/// Lit la Fiche qui représente une Source, d'après [`card_priority`].
pub(super) fn record(capture_id: &str, with_screens: bool) -> Result<Record> {
    let requested = shown(capture_id)?;
    let additions = Additions::load()?;
    let added_by = additions.of(&requested).map(|one| one.agent.clone());
    let identity = knowledge_source_identity(&requested);
    let captures = captures_of(&identity, &requested)?;
    let mut cards = knowledge_cards_of(&captures)?;
    cards.sort_by_key(|card| Reverse(card_priority(card)));
    let mut cards = cards.into_iter();
    let Some(latest) = cards.next() else {
        let Labels { title, theme, note } = entries::labels(&requested, &additions, None, None)?;
        return Ok(Record {
            title,
            theme,
            added_by,
            note,
            ..describe(requested, Vec::new())
        });
    };
    let latest_id = latest.derivative.reference.capture_id.clone();
    let mut seen = HashSet::from([latest_id.clone()]);
    let others = cards
        .map(|card| card.derivative.reference.capture_id)
        .filter(|id| seen.insert(id.clone()))
        .collect::<Vec<_>>();
    // Une recapture plus récente n'a pas toujours sa propre partie détaillée.
    let mut detail = entries::detail(&captures)?;
    let unread_screens = detail
        .as_mut()
        .filter(|_| !with_screens)
        .map(EntryDetail::leave_screens_out)
        .filter(|count| *count > 0);
    let Labels { title, theme, note } = entries::labels(
        &requested,
        &additions,
        latest.title.clone(),
        latest.theme.clone(),
    )?;
    let described = describe(manifest(&latest_id)?, others);
    Ok(Record {
        detail,
        unread_screens,
        voice: latest.voice.clone(),
        note,
        title,
        theme,
        added_by,
        statements: statements(latest, &described.texts),
        ..described
    })
}

#[derive(Serialize, JsonSchema)]
pub(super) struct Edited {
    /// Identifier of the record from now on. It changes with the text.
    pub(super) capture_id: String,
    /// What the title, the theme and the note were, to go back if the user asks. The previous
    /// text is kept too: saving it again brings that version back.
    previous: Labels,
}

/// Change une Entrée à la demande de la personne, et garde la version d'avant.
pub(super) fn edit(capture_id: &str, change: &Change<'_>, text: Option<&str>) -> Result<Edited> {
    let manifest = shown(capture_id)?;
    entries::validate_change(change)?;
    let capture_id = match text {
        Some(text) => additions::rewrite(&manifest, text)?,
        None => manifest.capture_id,
    };
    Ok(Edited {
        previous: entries::amend(&entry_id_of(&capture_id)?, change)?,
        capture_id,
    })
}

/// Le titre d'une Entrée, tel que la bibliothèque le montre.
pub(super) fn title(capture_id: &str) -> Result<String> {
    let record = record(capture_id, false)?;
    Ok(record.title.unwrap_or(record.source))
}

/// Retire une Entrée. L'appelant a obtenu l'accord de la personne.
pub(super) fn remove(capture_id: &str) -> Result<()> {
    removals::remove(&entry_id_of(&shown(capture_id)?.capture_id)?)
}

pub(super) fn entry_id_of(capture_id: &str) -> Result<String> {
    Ok(entries::entry_id(&knowledge_source_identity(&manifest(
        capture_id,
    )?)))
}

/// La Capture d'une Entrée encore dans la bibliothèque.
fn shown(capture_id: &str) -> Result<Manifest> {
    let manifest = manifest(capture_id)?;
    if Removals::load()?.has(&manifest) {
        return Err(structured_error(
            "removed_by_user",
            "this record was removed from the library",
        ));
    }
    Ok(manifest)
}

/// Les Captures d'une Source. L'Index nomme celles qui ont une Fiche, ce qui évite de lire
/// toute la bibliothèque ; sans lui, les manifestes font foi.
fn captures_of(identity: &str, requested: &Manifest) -> Result<Vec<Manifest>> {
    let id = entries::entry_id(identity);
    let indexed = knowledge_facts()
        .ok()
        .and_then(|facts| facts.into_iter().find(|facts| facts.entry_id == id))
        .and_then(|facts| {
            facts
                .captures
                .iter()
                .map(|capture_id| manifest(capture_id).ok())
                .collect::<Option<Vec<_>>>()
        });
    if let Some(mut captures) = indexed {
        if captures
            .iter()
            .all(|known| known.capture_id != requested.capture_id)
        {
            captures.push(manifest(&requested.capture_id)?);
        }
        return Ok(captures);
    }
    Ok(list_manifests()?
        .into_iter()
        .filter(|manifest| knowledge_source_identity(manifest) == identity)
        .collect())
}

/// Le Provider local répète la même Incertitude pour chaque image sans texte. Une Fiche
/// décrite se passe des phrases recopiées : `texts` les donne en entier.
fn statements(card: KnowledgeCardRecord, texts: &[TextEntry]) -> Vec<Statement> {
    let mut seen = HashSet::new();
    let described = is_described(&card.statements);
    card.statements
        .into_iter()
        .filter(|statement| !described || !entries::is_copy(statement, texts))
        .filter(|statement| seen.insert((statement.kind.clone(), statement.text.clone())))
        .map(|statement| Statement {
            id: statement.id,
            kind: statement.kind,
            text: statement.text,
        })
        .collect()
}

fn describe(manifest: Manifest, other_capture_ids: Vec<String>) -> Record {
    let texts = std::iter::once(&manifest.proof)
        .chain(&manifest.artifacts)
        .map(artifact_from_proof)
        .chain(manifest.extractions.iter().map(artifact_from_extraction))
        .filter(|artifact| is_text_mime(&artifact.mime))
        .map(|artifact| TextEntry {
            artifact_id: artifact.artifact_id,
            size_bytes: artifact.size_bytes,
        })
        .collect();
    let remote = manifest.remote_provenance;
    let from_remote = |field: fn(&RemoteProvenance) -> &Option<String>| {
        remote.as_ref().and_then(|remote| field(remote).clone())
    };
    Record {
        capture_id: manifest.capture_id,
        title: None,
        theme: None,
        source: manifest.source.locator,
        platform: from_remote(|remote| &remote.platform),
        author: from_remote(|remote| &remote.author),
        account_handle: from_remote(|remote| &remote.account_handle),
        published_at: from_remote(|remote| &remote.published_at),
        added_by: None,
        note: None,
        detail: None,
        unread_screens: None,
        voice: None,
        statements: Vec::new(),
        texts,
        other_capture_ids,
    }
}

/// Les images clés d'une Source, la plus utile en premier.
pub(super) fn pictures(capture_id: &str, offset: usize, limit: usize) -> Result<Pictures> {
    validate_page_limit(limit)?;
    let mut images = key_images::list(capture_id)?;
    images.sort_by_key(|image| image.rank);
    let total = images.len();
    Ok(Pictures {
        shown: images
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|image| picture(capture_id, image))
            .collect::<Result<_>>()?,
        total,
        next_offset: Some(offset.saturating_add(limit)).filter(|next| *next < total),
    })
}

/// Les images demandées par leur identifiant, clés ou non.
pub(super) fn named_pictures(capture_id: &str, artifact_ids: &[String]) -> Result<Pictures> {
    let shown = key_images::named(capture_id, artifact_ids)?
        .into_iter()
        .map(|image| picture(capture_id, image))
        .collect::<Result<Vec<_>>>()?;
    Ok(Pictures {
        total: shown.len(),
        shown,
        next_offset: None,
    })
}

fn picture(capture_id: &str, image: KeyImage) -> Result<Picture> {
    let reduced = entries::view(capture_id, &image.artifact_id)?;
    Ok(Picture {
        jpeg: fs::read(&reduced).with_context(|| format!("reading {}", reduced.display()))?,
        artifact_id: image.artifact_id,
        time_secs: image.time_secs,
        path: image.path,
    })
}

/// Lit au plus `length` octets d'un texte publié, à partir de `offset`.
pub(super) fn read_text(
    capture_id: String,
    artifact_id: String,
    offset: u64,
    length: usize,
) -> Result<TextContent> {
    let content = read_text_artifact(
        &ReadRequest {
            capture_id,
            artifact_id,
            expected_sha256: None,
        },
        offset,
        Some(length),
    )?
    .content;
    let read = u64::try_from(content.length).context("converting read result length")?;
    Ok(TextContent {
        next_offset: content
            .truncated
            .then(|| content.offset.saturating_add(read)),
        text: content.text,
    })
}
