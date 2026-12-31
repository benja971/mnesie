//! Lectures du Référentiel partagées par les interfaces de Mnésie. Chaque
//! fonction retourne une valeur et n'imprime rien.
//! Le schéma annonce les entiers en `i64` : Claude Code ignore le format `uint`.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use rmcp::schemars::{self, JsonSchema};
use serde::Serialize;

use super::additions::{self, Additions};
use super::entries::{Change, EntryDetail, Labels};
use super::key_images::{self, KeyImage};
use super::removals::{self, Removals};
use super::{
    KnowledgeCard, KnowledgeCardRecord, KnowledgeReference, Manifest, RankedResult, ReadRequest,
    RemoteProvenance, Why, artifact_from_extraction, artifact_from_proof, captures_dir, derive,
    entries, find_knowledge, is_described, is_text_mime, knowledge_card_records,
    knowledge_source_identity, read_json, read_text_artifact, structured_error, validate_id,
    validate_page_limit,
};

#[derive(Serialize, JsonSchema)]
pub(super) struct SearchResults {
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Main subject, from a fixed list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// Address or local path of the post.
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    /// The AI assistant that saved this on its own account. Absent when the user saved it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added_by: Option<String>,
    /// Nature of the matching statement, as in `get_record`.
    pub kind: String,
    /// The statement of the record that contains the most searched words.
    pub text: String,
    pub why: Why,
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
    /// What the record says about the post. Empty when the post was never described.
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

/// Cherche dans les Fiches et retourne une page de Résultats, un par Source.
pub(super) fn search(query: &str, offset: usize, limit: usize) -> Result<SearchResults> {
    validate_page_limit(limit)?;
    let matches = find_knowledge(query)?.matches;
    let additions = Additions::load()?;
    let total = matches.len();
    let next_offset = Some(offset.saturating_add(limit)).filter(|next| *next < total);
    Ok(SearchResults {
        total,
        results: matches
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|found| {
                let RankedResult { result, why } = found.ranked;
                let labels = card(&result.reference)?.knowledge_core;
                let manifest = manifest(&result.reference.capture_id)?;
                let labels = entries::labels(&manifest, &additions, labels.title, labels.theme)?;
                Ok(SearchResult {
                    title: labels.title,
                    theme: labels.theme,
                    added_by: additions.of(&manifest).map(|one| one.agent.clone()),
                    capture_id: result.reference.capture_id,
                    source: result.source.locator,
                    published_at: found.published_at,
                    kind: result.kind,
                    text: result.text,
                    why,
                })
            })
            .collect::<Result<_>>()?,
        next_offset,
    })
}

/// L'Index ne contient ni titre ni thème : ils se lisent dans la Fiche.
fn card(reference: &KnowledgeReference) -> Result<KnowledgeCard> {
    let artifact = derive::artifact_for(&reference.capture_id, &reference.artifact_id)?
        .context("unknown artifact identifier")?;
    read_json(&derive::artifact_path(
        &captures_dir()?.join(&reference.capture_id),
        &artifact,
    )?)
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
    let mut cards = knowledge_card_records()?
        .into_iter()
        .filter(|card| card.source_identity == identity)
        .collect::<Vec<_>>();
    cards.sort_by_key(|card| Reverse(card_priority(card)));
    let mut cards = cards.into_iter();
    let Some(latest) = cards.next() else {
        let Labels { title, theme, note } = entries::labels(&requested, &additions, None, None)?;
        return Ok(Record {
            title,
            theme,
            added_by,
            note,
            ..describe(requested, Vec::new(), Vec::new())
        });
    };
    let latest_id = latest.derivative.reference.capture_id.clone();
    let mut seen = HashSet::from([latest_id.clone()]);
    let others = cards
        .map(|card| card.derivative.reference.capture_id)
        .filter(|id| seen.insert(id.clone()))
        .collect::<Vec<_>>();
    // Une recapture plus récente n'a pas toujours sa propre partie détaillée.
    let captures = std::iter::once(&latest_id)
        .chain(&others)
        .map(|id| manifest(id))
        .collect::<Result<Vec<_>>>()?;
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
    Ok(Record {
        detail,
        unread_screens,
        voice: latest.voice.clone(),
        note,
        title,
        theme,
        added_by,
        ..describe(manifest(&latest_id)?, statements(latest), others)
    })
}

#[derive(Serialize, JsonSchema)]
pub(super) struct Edited {
    /// Identifier of the record from now on. It changes with the text.
    capture_id: String,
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

fn entry_id_of(capture_id: &str) -> Result<String> {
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

/// Le Provider local répète la même Incertitude pour chaque image sans texte.
fn statements(card: KnowledgeCardRecord) -> Vec<Statement> {
    let mut seen = HashSet::new();
    card.statements
        .into_iter()
        .filter(|statement| seen.insert((statement.kind.clone(), statement.text.clone())))
        .map(|statement| Statement {
            id: statement.id,
            kind: statement.kind,
            text: statement.text,
        })
        .collect()
}

fn describe(
    manifest: Manifest,
    statements: Vec<Statement>,
    other_capture_ids: Vec<String>,
) -> Record {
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
        statements,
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
