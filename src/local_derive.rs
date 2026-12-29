use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Parser;
use serde::Deserialize;
use serde_json::{Value, json};

const PASSAGE_CHARS: usize = 1_000;
const MAX_PASSAGES: usize = 200;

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
    recipe: Recipe,
    pub inputs: Vec<Input>,
}

/// Fiche extractive : Couverture et Énoncés recopiés des textes sélectionnés.
pub struct ExtractiveCard {
    pub coverage: Vec<Value>,
    pub statements: Vec<Value>,
}

#[derive(Deserialize)]
struct RequestContext {
    path: PathBuf,
}

#[derive(Deserialize)]
struct Recipe {
    kind: String,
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

    for (index, input) in request.inputs.iter().enumerate() {
        let id = index.checked_add(1).context("numbering local statements")?;
        if is_capture_metadata(input) {
            coverage.push(json!({
                "reference": input.reference,
                "state": "examined",
                "reason": "capture-provenance",
            }));
            continue;
        }
        if input.mime.starts_with("image/") {
            coverage.push(json!({
                "reference": input.reference,
                "state": "unusable",
                "reason": "no-local-visual-analysis",
            }));
            continue;
        }
        if has_caption && is_ocr(input) {
            coverage.push(json!({
                "reference": input.reference,
                "state": "unusable",
                "reason": "ocr-layout-not-reliable-for-extractive-card",
            }));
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
        if is_caption(input)
            && publish_caption(
                &input.reference,
                text.as_deref(),
                id,
                &mut coverage,
                &mut statements,
            )?
        {
            continue;
        }
        if is_document_text(input) {
            let passages = text.as_deref().map(passages).unwrap_or_default();
            if publish_passages(
                &input.reference,
                passages,
                id,
                &mut coverage,
                &mut statements,
            )? {
                continue;
            }
        } else if let Some(text) = text.as_deref().and_then(text_excerpt) {
            coverage.push(json!({
                "reference": input.reference,
                "state": "examined",
                "reason": "local-text-extraction",
            }));
            statements.push(json!({
                "id": format!("statement-{id}"),
                "kind": "attributed-declaration",
                "text": format!("La Source indique : {text}"),
                "anchors": [{"reference": input.reference}],
            }));
            continue;
        }
        coverage.push(json!({
            "reference": input.reference,
            "state": "unusable",
            "reason": "no-local-text-extraction",
        }));
        statements.push(json!({
            "id": format!("uncertainty-{id}"),
            "kind": "uncertainty",
            "text": "L'artefact sélectionné n'a pas de texte exploitable par le Provider local.",
            "anchors": [{"reference": input.reference}],
            "limitation": "Le Provider local ne réalise ni analyse visuelle ni inférence de contenu binaire.",
        }));
    }
    coverage.extend(context.excluded_candidates.into_iter().map(|candidate| {
        json!({
            "reference": candidate.reference,
            "state": "excluded",
            "reason": candidate.reason,
        })
    }));
    Ok(ExtractiveCard {
        coverage,
        statements,
    })
}

fn write_empty_recipe_output(path: &PathBuf, recipe: &str) -> Result<()> {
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

pub fn write_output(path: &PathBuf, output: &Value, effective_parameters: &Value) -> Result<()> {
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

fn is_document_text(input: &Input) -> bool {
    is_page_text(input)
        || artifact_id(input).is_some_and(|id| matches!(id, "proof-source" | "extraction-pdf-text"))
}

pub fn is_ocr(input: &Input) -> bool {
    artifact_id(input).is_some_and(|id| id.ends_with("-ocr"))
}

pub fn is_capture_metadata(input: &Input) -> bool {
    artifact_id(input).is_some_and(|id| {
        // Le texte d'une page est dans son Extraction Markdown.
        id.starts_with("proof-instagram-")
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

fn publish_caption(
    reference: &Value,
    text: Option<&str>,
    id: usize,
    coverage: &mut Vec<Value>,
    statements: &mut Vec<Value>,
) -> Result<bool> {
    let excerpts = text.map(caption_excerpts).unwrap_or_default();
    publish_passages(reference, excerpts, id, coverage, statements)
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
        let part = part
            .checked_add(1)
            .context("numbering caption statements")?;
        statements.push(json!({
            "id": format!("statement-{id}-{part}"),
            "kind": "attributed-declaration",
            "text": format!("La Source indique : {text}"),
            "anchors": [{"reference": reference}],
        }));
    }
    Ok(true)
}

/// Texte d'un document ou d'une page, coupé en passages : sans eux, la recherche ne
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
mod tests {
    use super::{MAX_PASSAGES, PASSAGE_CHARS, caption_excerpts, passages};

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
