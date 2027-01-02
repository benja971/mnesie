use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::Parser;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::frames;

const PASSAGE_CHARS: usize = 1_000;
const MAX_PASSAGES: usize = 200;
const MIN_SCREEN_WORDS: usize = 3;

#[derive(Parser)]
pub struct Cli {
    #[arg(long)]
    pub request: PathBuf,
    #[arg(long)]
    pub output: PathBuf,
}

#[derive(Deserialize)]
pub struct Request {
    context: RequestContext,
    pub recipe: Recipe,
    pub inputs: Vec<Input>,
}

/// Fiche extractive : Couverture et Énoncés recopiés des textes sélectionnés.
pub struct ExtractiveCard {
    pub coverage: Vec<Value>,
    pub statements: Vec<Value>,
    /// Texte lisible des images choisies, une entrée par image.
    pub screen: Vec<String>,
}

#[derive(Deserialize)]
struct RequestContext {
    path: PathBuf,
}

#[derive(Deserialize)]
pub struct Recipe {
    pub kind: String,
}

#[derive(Deserialize)]
pub struct Input {
    pub reference: Value,
    pub path: PathBuf,
    pub mime: String,
}

#[derive(Deserialize)]
struct InferenceContext {
    excluded_candidates: Vec<ExcludedCandidate>,
}

#[derive(Deserialize)]
struct ExcludedCandidate {
    reference: Value,
    reason: String,
}

pub fn run(arguments: Vec<OsString>) -> Result<()> {
    let cli = Cli::parse_from(arguments);
    let request = read_request(&cli.request)?;
    if request.recipe.kind != "knowledge-card" {
        return write_empty_recipe_output(&cli.output, &request.recipe.kind);
    }
    let card = extractive_card(&request)?;
    write_output(
        &cli.output,
        &json!({
            "format_version": 1,
            "recipe": "knowledge-card",
            "knowledge_core": {
                "coverage": card.coverage,
                "statements": card.statements,
            },
        }),
        &json!({"style": "extractive-local"}),
    )
}

pub fn read_request(path: &PathBuf) -> Result<Request> {
    read_json(path).context("reading Derive request")
}

pub fn extractive_card(request: &Request) -> Result<ExtractiveCard> {
    let context: InferenceContext =
        read_json(&request.context.path).context("reading bounded inference context")?;
    let mut coverage = Vec::new();
    let mut statements = Vec::new();
    let has_caption = request.inputs.iter().any(is_caption);
    let chosen = chosen_images(&request.inputs, frames::MAX_READ_IMAGES)
        .into_iter()
        .filter_map(artifact_id)
        .collect::<HashSet<_>>();
    let mut screen = Vec::new();
    let mut screen_words: HashMap<&str, HashSet<String>> = HashMap::new();

    for (index, input) in request.inputs.iter().enumerate() {
        let id = index.checked_add(1).context("numbering local statements")?;
        if is_capture_metadata(input) {
            coverage.push(covered(&input.reference, "examined", "capture-provenance"));
            continue;
        }
        if input.mime.starts_with("image/") {
            coverage.push(covered(
                &input.reference,
                "unusable",
                "no-local-visual-analysis",
            ));
            continue;
        }
        if has_caption && let Some(image) = read_image(input) {
            let seen = screen_words.entry(frames::media_id(image)).or_default();
            let is_read = !image.contains("-frame-") || chosen.contains(image);
            if let Some(text) = is_read
                .then(|| read_screen(input, seen))
                .transpose()?
                .flatten()
            {
                publish_passages(
                    &input.reference,
                    passages(&text),
                    id,
                    &mut coverage,
                    &mut statements,
                )?;
                screen.push(text);
            } else {
                coverage.push(covered(
                    &input.reference,
                    "unusable",
                    "on-screen-text-unreadable-or-repeated",
                ));
            }
            continue;
        }
        let text =
            if is_text_mime(&input.mime) {
                Some(fs::read_to_string(&input.path).with_context(|| {
                    format!("reading selected text input {}", input.path.display())
                })?)
            } else {
                None
            };
        let cut = if is_caption(input) {
            caption_excerpts
        } else {
            passages
        };
        if publish_passages(
            &input.reference,
            text.as_deref().map(cut).unwrap_or_default(),
            id,
            &mut coverage,
            &mut statements,
        )? {
            continue;
        }
        coverage.push(covered(
            &input.reference,
            "unusable",
            "no-local-text-extraction",
        ));
        statements.push(json!({
            "id": format!("uncertainty-{id}"),
            "kind": "uncertainty",
            "text": "L'artefact sélectionné n'a pas de texte exploitable par le Provider local.",
            "anchors": [{"reference": input.reference}],
            "limitation": "Le Provider local ne réalise ni analyse visuelle ni inférence de contenu binaire.",
        }));
    }
    coverage.extend(
        context
            .excluded_candidates
            .into_iter()
            .map(|candidate| covered(&candidate.reference, "excluded", &candidate.reason)),
    );
    Ok(ExtractiveCard {
        coverage,
        statements,
        screen,
    })
}

/// Instant d'une image dans sa vidéo.
pub fn time_secs(image: &Input) -> Option<f64> {
    image
        .reference
        .pointer("/locator/timestamps_secs/0")
        .and_then(Value::as_f64)
}

/// Textes qu'un modèle lit : ni les métadonnées, ni la lecture automatique des images.
pub fn spoken_and_written(inputs: &[Input]) -> Vec<&Input> {
    inputs
        .iter()
        .filter(|input| is_text_mime(&input.mime) && !is_capture_metadata(input) && !is_ocr(input))
        .collect()
}

/// Images d'une Capture qui sont décrites et dont le texte est lu.
pub fn chosen_images(inputs: &[Input], limit: usize) -> Vec<&Input> {
    let images = inputs
        .iter()
        .filter(|input| input.mime.starts_with("image/"))
        .collect::<Vec<_>>();
    let shots = images
        .iter()
        .map(|image| (artifact_id(image).unwrap_or_default(), time_secs(image)))
        .collect::<Vec<_>>();
    frames::sampled(&shots, limit)
        .into_iter()
        .filter_map(|position| images.get(position).copied())
        .collect()
}

/// Mots lisibles d'une image. `None` si la lecture n'a donné que du bruit, ou si une
/// image précédente du même média montre déjà ce texte.
fn screen_text(text: &str, seen: &mut HashSet<String>) -> Option<String> {
    let total = text.split_whitespace().count();
    let words = text
        .split_whitespace()
        .filter(|word| is_readable(word))
        .collect::<Vec<_>>();
    if words.len() < MIN_SCREEN_WORDS || words.len().saturating_mul(2) < total {
        return None;
    }
    let distinct = words
        .iter()
        .map(|word| word.to_lowercase())
        .collect::<HashSet<_>>();
    let new = distinct.difference(seen).count();
    let is_repeated = new.saturating_mul(3) < distinct.len();
    seen.extend(distinct);
    (!is_repeated).then(|| words.join(" "))
}

/// Une lettre d'un autre alphabet que le latin. Le grec sert aussi aux unités et aux maths.
pub const fn is_foreign(letter: char) -> bool {
    matches!(letter,
        '\u{400}'..='\u{52f}' | '\u{590}'..='\u{11ff}' | '\u{3040}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}')
}

/// Un nombre, ou un mot avec une voyelle : « oo » et « ss » sont des icônes mal lues,
/// « uuuuuu » un motif.
fn is_readable(word: &str) -> bool {
    let core = word.trim_matches(|letter: char| !letter.is_alphanumeric());
    let letters = core.chars().filter(|letter| letter.is_alphabetic()).count();
    let symbols = core
        .chars()
        .filter(|letter| {
            !letter.is_alphanumeric() && !matches!(letter, '-' | '\'' | '’' | '.' | '/' | '@' | '_')
        })
        .count();
    let is_number = core.starts_with(|first: char| first.is_ascii_digit()) && letters <= 2;
    let lower = core.to_lowercase();
    let is_word = letters >= 3 || letters == 2 && lower.chars().next() != lower.chars().last();
    let vowels = [
        'a', 'e', 'i', 'o', 'u', 'y', 'é', 'è', 'ê', 'à', 'ô', 'û', 'î',
    ];
    let letters_in_order = lower.chars().collect::<Vec<_>>();
    let is_pattern = letters_in_order.windows(4).any(|run| {
        run.iter()
            .all(|one| one.is_alphabetic() && Some(one) == run.first())
    });
    symbols == 0 && !is_pattern && (is_number || is_word && lower.contains(vowels))
}

fn covered(reference: &Value, state: &str, reason: &str) -> Value {
    json!({"reference": reference, "state": state, "reason": reason})
}

fn read_screen(input: &Input, seen: &mut HashSet<String>) -> Result<Option<String>> {
    let text = fs::read_to_string(&input.path)
        .with_context(|| format!("reading on-screen text {}", input.path.display()))?;
    Ok(screen_text(&text, seen))
}

fn write_empty_recipe_output(path: &Path, recipe: &str) -> Result<()> {
    write_output(
        path,
        &json!({
            "format_version": 1,
            "recipe": recipe,
            "claims": [],
        }),
        &json!({"style": "extractive-local"}),
    )
}

pub fn write_output(path: &Path, output: &Value, effective_parameters: &Value) -> Result<()> {
    fs::write(
        path,
        serde_json::to_vec(&output).context("serializing knowledge-card output")?,
    )
    .with_context(|| format!("writing knowledge-card output {}", path.display()))?;
    println!(
        "{}",
        json!({"mime": "application/json", "effective_parameters": effective_parameters})
    );
    Ok(())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &PathBuf) -> Result<T> {
    serde_json::from_slice(&fs::read(path).with_context(|| format!("reading {}", path.display()))?)
        .with_context(|| format!("parsing JSON {}", path.display()))
}

pub fn is_text_mime(mime: &str) -> bool {
    mime.starts_with("text/") || matches!(mime, "application/json" | "application/xml")
}

fn artifact_id(input: &Input) -> Option<&str> {
    input.reference.get("artifact_id").and_then(Value::as_str)
}

pub fn is_caption(input: &Input) -> bool {
    artifact_id(input).is_some_and(|id| id == "extraction-caption")
}

pub fn is_page_text(input: &Input) -> bool {
    artifact_id(input).is_some_and(|id| id == "extraction-markdown")
}

/// Texte d'un fichier de la personne, ou d'un PDF.
pub fn is_document_text(input: &Input) -> bool {
    artifact_id(input).is_some_and(|id| matches!(id, "proof-source" | "extraction-pdf-text"))
}

/// Paroles dont la transcription a douté.
pub fn is_uncertain(input: &Input) -> bool {
    artifact_id(input).is_some_and(|id| id.ends_with("-uncertain-transcription"))
}

pub fn is_ocr(input: &Input) -> bool {
    read_image(input).is_some()
}

/// Image dont cette Extraction est le texte.
fn read_image(input: &Input) -> Option<&str> {
    artifact_id(input)?.strip_suffix("-ocr")
}

pub fn is_capture_metadata(input: &Input) -> bool {
    artifact_id(input).is_some_and(|id| {
        // Le texte d'une page est dans son Extraction Markdown.
        id.starts_with("proof-instagram-")
            || id == "proof-youtube-metadata"
            || matches!(id, "proof-dom" | "discoveries" | "provenance")
    })
}

fn text_excerpt(text: &str) -> Option<String> {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        None
    } else {
        Some(normalized.chars().take(2_000).collect())
    }
}

/// Un Énoncé par passage. Rend `false` s'il n'y a aucun texte.
fn publish_passages(
    reference: &Value,
    excerpts: Vec<String>,
    id: usize,
    coverage: &mut Vec<Value>,
    statements: &mut Vec<Value>,
) -> Result<bool> {
    if excerpts.is_empty() {
        return Ok(false);
    }
    coverage.push(json!({
        "reference": reference,
        "state": "examined",
        "reason": "local-text-extraction",
    }));
    for (part, text) in excerpts.into_iter().enumerate() {
        let part = part.checked_add(1).context("numbering local statements")?;
        statements.push(json!({
            "id": format!("statement-{id}-{part}"),
            "kind": "attributed-declaration",
            "text": format!("La Source indique : {text}"),
            "anchors": [{"reference": reference}],
        }));
    }
    Ok(true)
}

/// Texte d'un document, d'une page ou d'une vidéo, coupé en passages : sans eux, la recherche ne
/// trouverait que le début d'un long texte.
fn passages(text: &str) -> Vec<String> {
    let mut passages = Vec::new();
    let mut passage = String::new();
    let mut length = 0_usize;
    for word in text.split_whitespace() {
        // Un mot sans fin, comme une image encodée, ne se cherche pas.
        let size = word.chars().count().saturating_add(1);
        if size > PASSAGE_CHARS {
            continue;
        }
        if length.saturating_add(size) > PASSAGE_CHARS {
            passages.push(std::mem::take(&mut passage));
            length = 0;
            if passages.len() == MAX_PASSAGES {
                return passages;
            }
        }
        if !passage.is_empty() {
            passage.push(' ');
        }
        passage.push_str(word);
        length = length.saturating_add(size);
    }
    if !passage.is_empty() {
        passages.push(passage);
    }
    passages
}

fn caption_excerpts(text: &str) -> Vec<String> {
    let mut excerpts = Vec::new();
    let mut paragraph = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            push_paragraph(&mut excerpts, &mut paragraph);
        } else if let Some(item) = line.strip_prefix(['•', '-', '*']).map(str::trim) {
            push_paragraph(&mut excerpts, &mut paragraph);
            if let Some(item) = text_excerpt(item) {
                excerpts.push(item);
            }
        } else {
            paragraph.push(line);
        }
    }
    push_paragraph(&mut excerpts, &mut paragraph);
    excerpts
}

fn push_paragraph(excerpts: &mut Vec<String>, paragraph: &mut Vec<&str>) {
    if let Some(text) = text_excerpt(&paragraph.join(" ")) {
        excerpts.push(text);
    }
    paragraph.clear();
}

#[cfg(test)]
#[expect(clippy::expect_used, reason = "un test doit échouer bruyamment")]
mod tests {
    use std::collections::HashSet;
    use std::fs;

    use anyhow::Result;
    use serde_json::{Value, json};

    use super::{ExtractiveCard, Input, Recipe, Request, RequestContext, extractive_card};
    use super::{MAX_PASSAGES, PASSAGE_CHARS, caption_excerpts, passages, screen_text};

    #[test]
    fn a_long_text_is_cut_into_bounded_passages_that_keep_every_word() {
        let text = (0..2_000).map(|n| format!("mot{n}")).collect::<Vec<_>>();
        let cut = passages(&text.join("\n"));
        assert!(cut.len() > 1);
        assert!(cut.iter().all(|one| one.chars().count() <= PASSAGE_CHARS));
        assert_eq!(cut.join(" "), text.join(" "));

        assert_eq!(passages(&"mot ".repeat(400_000)).len(), MAX_PASSAGES);
        assert!(passages(&"x".repeat(5_000)).is_empty());
        assert!(passages(" \n ").is_empty());
    }

    fn video_card() -> Result<(Vec<String>, ExtractiveCard)> {
        let root = std::env::temp_dir().join(crate::unique_id::unique_id());
        fs::create_dir_all(&root)?;
        let input = |id: &str, mime: &str, time: Option<f64>, text: &str| -> Result<Input> {
            let path = root.join(id);
            fs::write(&path, text)?;
            Ok(Input {
                reference: json!({"artifact_id": id, "locator": {"timestamps_secs": [time]}}),
                path,
                mime: mime.to_string(),
            })
        };
        let speech = (0..900).map(|n| format!("parole{n}")).collect::<Vec<_>>();
        let mut inputs = vec![
            input("extraction-caption", "text/plain", None, "Une légende")?,
            input(
                "extraction-media-0-transcription",
                "text/plain",
                None,
                &speech.join(" "),
            )?,
            input("media-1", "image/jpeg", None, "")?,
            input("media-1-ocr", "text/plain", None, "Trois erreurs de tarif")?,
        ];
        for index in 0..40 {
            let id = format!("extraction-media-0-frame-{index:04}");
            inputs.push(input(&id, "image/jpeg", Some(f64::from(index)), "")?);
            let text = format!("écran{index}a écran{index}b écran{index}c");
            inputs.push(input(&format!("{id}-ocr"), "text/plain", None, &text)?);
        }
        let context = root.join("context.json");
        fs::write(&context, r#"{"excluded_candidates": []}"#)?;
        let card = extractive_card(&Request {
            context: RequestContext { path: context },
            recipe: Recipe {
                kind: "knowledge-card".to_string(),
            },
            inputs,
        })?;
        fs::remove_dir_all(&root)?;
        Ok((speech, card))
    }

    #[test]
    fn a_video_keeps_all_its_speech_and_the_text_of_the_chosen_frames() {
        let (speech, card) = video_card().expect("Fiche locale");
        let said = card
            .statements
            .iter()
            .filter_map(|statement| statement.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(" ");
        assert!(speech.iter().all(|word| said.contains(word.as_str())));
        assert!(said.contains("Trois erreurs de tarif"));
        // La diapo prend une des seize places ; les Frames, les quinze autres.
        assert_eq!(card.screen.len(), 16);
        assert!(said.contains("écran0a") && said.contains("écran39a"));
    }

    #[test]
    fn on_screen_text_is_kept_when_readable_and_new() {
        let mut seen = HashSet::new();
        let mut read = |text| screen_text(text, &mut seen);
        assert_eq!(
            read("Pricing\n$49\nper\nmonth\n©\n|\nTeam").as_deref(),
            Some("Pricing $49 per month Team")
        );
        assert_eq!(read("Pricing\n$49\nper\nmonth\nTeam\nPro"), None);
        assert_eq!(read("Finance a A° =e ss oo/ @280 wm —_ \\i ‘ Lt"), None);
        assert_eq!(read(" "), None);
        assert_eq!(
            read("Choose your next tool tella uuuuuu eeeeeeeeee").as_deref(),
            Some("Choose your next tool tella")
        );
        assert_eq!(
            read("Cancel anytime without fees").as_deref(),
            Some("Cancel anytime without fees")
        );
    }

    #[test]
    fn caption_excerpts_keep_paragraphs_and_bullets_atomic() {
        assert_eq!(
            caption_excerpts(
                "Titre\n\nContexte utile.\n\n• Première tactique\n• Deuxième tactique"
            ),
            [
                "Titre",
                "Contexte utile.",
                "Première tactique",
                "Deuxième tactique"
            ]
        );
    }
}
