//! L'index des Fiches : les lire dans leurs Captures, garder la dernière de chaque Source, écrire l'index.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tantivy::schema::{Field, IndexRecordOption, STORED, Schema, TextFieldIndexing, TextOptions};
use tantivy::tokenizer::{Language, LowerCaser, SimpleTokenizer, TextAnalyzer};
use tantivy::{Index, TantivyDocument, doc};

use super::captures::list_manifests;
use super::model::{Locator, Manifest, StructuredError};
use super::storage::{captures_dir, read_json, repository_dir, sha256_bytes, write_json};
use super::words::{KnowledgeStemmer, knowledge_raw_tokens, knowledge_tokens};
use super::{AgentError, entries, removals, structured_error};
use crate::unique_id::unique_id;

const KNOWLEDGE_INDEX_VERSION: u8 = 6;
const KNOWLEDGE_ANALYZER_VERSION: &str = "knowledge_v2";
/// Préfixes de mise en forme des Fiches : les indexer ferait correspondre
/// presque toutes les Sources à « source » ou « outils ».
/// Énoncé ajouté par la recherche pour la note de la personne, absente de la Fiche.
const NOTE_ID: &str = "note";
/// Énoncé ajouté de même pour une règle de la partie détaillée.
const DETAIL_ID: &str = "detail";
const KNOWLEDGE_STATEMENT_PREFIXES: &[&str] = &["La Source indique :", "Outils cités :"];
/// Énoncé que seule une Fiche décrite par un modèle contient.
const DESCRIPTION_ID: &str = "description-resume";

pub(super) struct KnowledgeFields {
    pub(super) text: Field,
    pub(super) text_french: Field,
    pub(super) text_english: Field,
    pub(super) terms_french: Field,
    pub(super) terms_english: Field,
    pub(super) title_french: Field,
    pub(super) title_english: Field,
    pub(super) people: Field,
    pub(super) screen_french: Field,
    pub(super) screen_english: Field,
    pub(super) detail_french: Field,
    pub(super) detail_english: Field,
    pub(super) source: Field,
    pub(super) facts: Field,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct KnowledgeReference {
    pub(super) capture_id: String,
    pub(super) artifact_id: String,
    sha256: String,
    locator: Option<Locator>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct KnowledgeResult {
    pub(super) text: String,
    pub(super) kind: String,
    pub(super) reference: KnowledgeReference,
    statement_id: String,
    pub(super) source: KnowledgeSourceSummary,
}

/// Ce que l'Index garde d'une Source, pour montrer un Résultat et l'expliquer.
#[derive(Deserialize, Serialize)]
pub(super) struct KnowledgeSource {
    pub(super) captured_at: u64,
    /// Énoncés qui peuvent représenter la Source.
    pub(super) candidates: Vec<KnowledgeResult>,
    /// Tout ce qui est comparé, dans l'ordre d'`Origin`.
    pub(super) texts: Vec<(entries::Origin, String)>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct KnowledgeSourceSummary {
    pub(super) locator: String,
}

#[derive(Deserialize, Serialize)]
pub(super) struct KnowledgeIndexMetadata {
    version: u8,
    analyzer: String,
    pub(super) snapshot: String,
}

#[derive(Deserialize)]
pub(super) struct KnowledgeDerivativeManifest {
    recipe: KnowledgeRecipe,
    artifact: KnowledgeArtifact,
    pub(super) reference: KnowledgeReference,
    pub(super) created_at: u64,
}

#[derive(Deserialize, Serialize)]
struct KnowledgeRecipe {
    kind: String,
    target: Value,
}

#[derive(Deserialize)]
struct KnowledgeArtifact {
    path: String,
}

#[derive(Deserialize)]
pub(super) struct KnowledgeCard {
    format_version: u8,
    recipe: String,
    pub(super) knowledge_core: KnowledgeCore,
}

#[derive(Deserialize)]
pub(super) struct KnowledgeCore {
    pub(super) statements: Vec<KnowledgeStatement>,
    #[serde(default)]
    search_terms: Vec<String>,
    title: Option<String>,
    theme: Option<String>,
    pub(super) nature: Option<String>,
    voice: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct KnowledgeStatement {
    pub(super) id: String,
    pub(super) kind: String,
    pub(super) text: String,
    #[serde(default)]
    pub(super) anchors: Vec<Value>,
}

pub(super) struct KnowledgeCardRecord {
    pub(super) derivative: KnowledgeDerivativeManifest,
    pub(super) statements: Vec<KnowledgeStatement>,
    pub(super) search_terms: Vec<String>,
    pub(super) title: Option<String>,
    pub(super) theme: Option<String>,
    pub(super) voice: Option<String>,
    pub(super) source_identity: String,
    supersession_key: String,
    source_locator: String,
    pub(super) capture_published_at: u64,
}

#[derive(Serialize)]
pub(super) struct RebuiltKnowledgeIndex {
    pub(super) cards: usize,
}

/// L'Index verrouillé en lecture. Une mise à jour de Mnésie peut en changer le format :
/// il se refait alors ici, car il ne contient rien que les Fiches n'aient déjà.
pub(super) fn lock_readable_knowledge_index() -> Result<(File, KnowledgeIndexMetadata)> {
    let read = || -> Result<(File, KnowledgeIndexMetadata)> {
        // Le verrou se libère aussi à la fermeture du fichier, donc sur chaque erreur.
        let lock = lock_knowledge_index_shared()?;
        if let Some(error) = read_knowledge_degradation()? {
            return Err(error.into());
        }
        let metadata = read_knowledge_metadata().map_err(|error| {
            structured_error(
                "index_unavailable",
                format!("knowledge Index is unavailable: {error:#}"),
            )
        })?;
        Ok((lock, metadata))
    };
    let (mut lock, mut metadata) = read()?;
    if metadata.version < KNOWLEDGE_INDEX_VERSION {
        unlock_knowledge_index(&lock)?;
        rebuild_knowledge_index()?;
        (lock, metadata) = read()?;
    }
    if metadata.version != KNOWLEDGE_INDEX_VERSION
        || metadata.analyzer != KNOWLEDGE_ANALYZER_VERSION
    {
        return Err(structured_error(
            "index_degraded",
            "knowledge Index has an unsupported format or analyzer",
        ));
    }
    Ok((lock, metadata))
}

pub(super) fn open_knowledge_index() -> Result<Index> {
    Index::open_in_dir(knowledge_index_path()?).map_err(|error| {
        structured_error(
            "index_unavailable",
            format!("knowledge Index is unavailable: {error}"),
        )
    })
}

pub(super) fn rebuild_knowledge_index() -> Result<usize> {
    let lock = lock_knowledge_index()?;
    let result = (|| {
        let records = knowledge_card_records()?;
        let count = records.len();
        write_knowledge_index(&records)?;
        clear_knowledge_degradation()?;
        Ok(count)
    })();
    unlock_knowledge_index(&lock)?;
    result
}

fn knowledge_index_path() -> Result<PathBuf> {
    Ok(repository_dir()?.join("knowledge-index"))
}

fn knowledge_metadata_path() -> Result<PathBuf> {
    Ok(knowledge_index_path()?.join("metadata.json"))
}

fn knowledge_status_path() -> Result<PathBuf> {
    Ok(repository_dir()?.join("knowledge-index-status.json"))
}

fn lock_knowledge_index() -> Result<File> {
    let directory = repository_dir()?;
    fs::create_dir_all(&directory)
        .with_context(|| format!("creating knowledge Index directory {}", directory.display()))?;
    let path = directory.join("knowledge-index.lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening knowledge Index lock {}", path.display()))?;
    file.lock_exclusive().context("locking knowledge Index")?;
    Ok(file)
}

pub(super) fn lock_knowledge_index_shared() -> Result<File> {
    let directory = repository_dir()?;
    fs::create_dir_all(&directory)
        .with_context(|| format!("creating knowledge Index directory {}", directory.display()))?;
    let path = directory.join("knowledge-index.lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening knowledge Index lock {}", path.display()))?;
    file.lock_shared()
        .context("locking knowledge Index for reading")?;
    Ok(file)
}

pub(super) fn unlock_knowledge_index(file: &File) -> Result<()> {
    FileExt::unlock(file).context("unlocking knowledge Index")
}

fn knowledge_card_records() -> Result<Vec<KnowledgeCardRecord>> {
    let removals = removals::Removals::load()?;
    let mut manifests = list_manifests()?;
    manifests.retain(|manifest| !removals.has(manifest));
    knowledge_cards_of(&manifests)
}

/// Les Fiches actives de ces Captures. Donner toutes celles d'une Source : une Fiche peut
/// en remplacer une autre d'une Capture à l'autre.
pub(super) fn knowledge_cards_of(manifests: &[Manifest]) -> Result<Vec<KnowledgeCardRecord>> {
    let mut records = Vec::new();
    for manifest in manifests {
        let derivatives_dir = captures_dir()?
            .join(&manifest.capture_id)
            .join("derivatives");
        if !derivatives_dir.try_exists().with_context(|| {
            format!(
                "checking Derivative directory {}",
                derivatives_dir.display()
            )
        })? {
            continue;
        }
        for entry in fs::read_dir(&derivatives_dir)
            .with_context(|| format!("listing Derivatives in {}", derivatives_dir.display()))?
        {
            let entry = entry.context("reading Derivative directory entry")?;
            if !entry
                .file_type()
                .context("reading Derivative entry type")?
                .is_dir()
                || entry.file_name().to_string_lossy().starts_with('.')
            {
                continue;
            }
            let derivative: KnowledgeDerivativeManifest =
                read_json(&entry.path().join("manifest.json"))?;
            if derivative.recipe.kind != "knowledge-card" {
                continue;
            }
            let artifact_path = knowledge_artifact_path(
                &captures_dir()?.join(&manifest.capture_id),
                &derivative.artifact.path,
            )?;
            let card: KnowledgeCard = read_json(&artifact_path)?;
            if card.format_version != 1 || card.recipe != "knowledge-card" {
                bail!("knowledge Index has an unsupported knowledge-card format");
            }
            let source_identity = knowledge_source_identity(manifest);
            let supersession_key = knowledge_supersession_key(manifest, &source_identity)?;
            records.push(KnowledgeCardRecord {
                derivative,
                statements: card.knowledge_core.statements,
                search_terms: card.knowledge_core.search_terms,
                title: card.knowledge_core.title,
                theme: card.knowledge_core.theme,
                voice: card.knowledge_core.voice,
                source_identity,
                supersession_key,
                source_locator: manifest.source.locator.clone(),
                capture_published_at: manifest.published_at,
            });
        }
    }
    Ok(active_knowledge_cards(records))
}

fn knowledge_artifact_path(capture_dir: &Path, artifact_path: &str) -> Result<PathBuf> {
    let relative = Path::new(artifact_path);
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        bail!("invalid artifact path in knowledge Derivative manifest");
    }
    Ok(capture_dir.join(relative))
}

pub(super) fn is_described(statements: &[KnowledgeStatement]) -> bool {
    statements
        .iter()
        .any(|statement| statement.id == DESCRIPTION_ID)
}

/// La Fiche la plus récente de chaque État observé. Une Fiche locale, publiée en
/// attendant le modèle, ne remplace jamais une Fiche décrite.
fn active_knowledge_cards(mut records: Vec<KnowledgeCardRecord>) -> Vec<KnowledgeCardRecord> {
    records.sort_unstable_by(|left, right| {
        left.supersession_key
            .cmp(&right.supersession_key)
            .then_with(|| is_described(&left.statements).cmp(&is_described(&right.statements)))
            .then_with(|| left.derivative.created_at.cmp(&right.derivative.created_at))
            .then_with(|| {
                left.derivative
                    .reference
                    .artifact_id
                    .cmp(&right.derivative.reference.artifact_id)
            })
    });
    let mut active = HashMap::new();
    for record in records {
        active.insert(record.supersession_key.clone(), record);
    }
    active.into_values().collect()
}

pub(super) fn knowledge_social_identity(manifest: &Manifest) -> Option<String> {
    let remote = manifest.remote_provenance.as_ref()?;
    let (platform, post_id) = remote.platform.as_ref().zip(remote.post_id.as_ref())?;
    Some(format!("social:{platform}:{post_id}"))
}

pub(super) fn knowledge_source_identity(manifest: &Manifest) -> String {
    knowledge_social_identity(manifest)
        .unwrap_or_else(|| format!("source:{}", manifest.source.sha256))
}

fn knowledge_supersession_key(manifest: &Manifest, source_identity: &str) -> Result<String> {
    let mut proof_hashes = if knowledge_social_identity(manifest).is_some() {
        // La légende est une preuve de contenu ; la transcription et l'OCR
        // dépendent du Provider et ne créent pas un nouvel État observé.
        manifest
            .extractions
            .iter()
            .filter(|extraction| extraction.artifact_id == "extraction-caption")
            .map(|extraction| extraction.sha256.clone())
            .collect()
    } else {
        vec![manifest.proof.sha256.clone()]
    };
    proof_hashes.extend(manifest.artifacts.iter().map(|proof| proof.sha256.clone()));
    proof_hashes.sort_unstable();
    let observed_state = sha256_bytes(
        &serde_json::to_vec(&proof_hashes).context("serializing knowledge observed state")?,
    );
    // The target is an execution detail (and may contain References to a
    // Capture), not part of the Recipe identity used for supersession.
    Ok(format!(
        "knowledge-card@1|{source_identity}|{observed_state}"
    ))
}

fn write_knowledge_index(records: &[KnowledgeCardRecord]) -> Result<()> {
    let path = knowledge_index_path()?;
    let temporary = path.with_file_name(format!(".knowledge-index-{}", unique_id()));
    fs::create_dir_all(&temporary)
        .with_context(|| format!("creating knowledge Index {}", temporary.display()))?;
    let result = (|| {
        let mut schema_builder = Schema::builder();
        let text_options = TextOptions::default().set_indexing_options(
            TextFieldIndexing::default()
                .set_tokenizer(KNOWLEDGE_ANALYZER_VERSION)
                .set_index_option(IndexRecordOption::WithFreqsAndPositions),
        );
        for name in [
            "text",
            "text_french",
            "text_english",
            "terms_french",
            "terms_english",
            "title_french",
            "title_english",
            "people",
            "screen_french",
            "screen_english",
            "detail_french",
            "detail_english",
        ] {
            schema_builder.add_text_field(name, text_options.clone());
        }
        schema_builder.add_text_field("source", STORED);
        schema_builder.add_text_field("facts", STORED);
        let schema = schema_builder.build();
        let fields = knowledge_fields(&schema)?;
        let index = Index::create_in_dir(&temporary, schema)
            .map_err(|error| anyhow::anyhow!(error))
            .context("creating knowledge Index")?;
        register_knowledge_analyzer(&index);
        let mut writer = index
            .writer(50_000_000)
            .map_err(|error| anyhow::anyhow!(error))
            .context("creating knowledge Index writer")?;
        // Une Source, un document : les mots d'une Requête peuvent venir de
        // plusieurs Énoncés, et un post recapturé ne donne qu'un Résultat.
        let mut sources: BTreeMap<&str, Vec<&KnowledgeCardRecord>> = BTreeMap::new();
        for record in records {
            sources
                .entry(record.source_identity.as_str())
                .or_default()
                .push(record);
        }
        let entries = entries::entries()?
            .into_iter()
            .map(|entry| (entry.id.clone(), entry))
            .collect::<HashMap<_, _>>();
        let stemmer = KnowledgeStemmer::default();
        for (identity, mut cards) in sources {
            let entry = entries
                .get(&entries::entry_id(identity))
                .context("knowledge Source has no Library Entry")?;
            let Some(document) = knowledge_document(&fields, &mut cards, entry, &stemmer)? else {
                continue;
            };
            writer
                .add_document(document)
                .map_err(|error| anyhow::anyhow!(error))
                .context("indexing knowledge Source")?;
        }
        writer
            .commit()
            .map_err(|error| anyhow::anyhow!(error))
            .context("publishing knowledge Index")?;
        let metadata = KnowledgeIndexMetadata {
            version: KNOWLEDGE_INDEX_VERSION,
            analyzer: KNOWLEDGE_ANALYZER_VERSION.to_string(),
            snapshot: unique_id(),
        };
        write_json(&temporary.join("metadata.json"), &metadata)
            .context("writing knowledge Index metadata")?;
        if path
            .try_exists()
            .context("checking previous knowledge Index")?
        {
            let previous =
                path.with_file_name(format!(".knowledge-index-previous-{}", unique_id()));
            fs::rename(&path, &previous)
                .with_context(|| format!("staging previous knowledge Index {}", path.display()))?;
            fs::rename(&temporary, &path)
                .with_context(|| format!("publishing knowledge Index {}", path.display()))?;
            fs::remove_dir_all(&previous).with_context(|| {
                format!("removing previous knowledge Index {}", previous.display())
            })?;
        } else {
            fs::rename(&temporary, &path)
                .with_context(|| format!("publishing knowledge Index {}", path.display()))?;
        }
        Ok(())
    })();
    if result.is_err() {
        drop(fs::remove_dir_all(&temporary));
    }
    result
}

/// Document d'une Source. Ses mots viennent de son Entrée, que l'app compare aussi :
/// les deux recherches lisent le même texte.
fn knowledge_document(
    fields: &KnowledgeFields,
    cards: &mut [&KnowledgeCardRecord],
    entry: &entries::Entry,
    stemmer: &KnowledgeStemmer,
) -> Result<Option<TantivyDocument>> {
    // La Fiche la plus récente d'abord : elle gagne à égalité de mots.
    cards.sort_by_key(|card| std::cmp::Reverse(card.derivative.created_at));
    let mut candidates = knowledge_candidates(cards);
    candidates.extend(
        entry
            .note
            .as_ref()
            .zip(cards.first())
            .map(|(note, card)| knowledge_candidate(card, NOTE_ID, NOTE_ID, note)),
    );
    let Some(card) = cards.first().filter(|_| !candidates.is_empty()) else {
        return Ok(None);
    };
    candidates.extend(
        entry
            .rules()
            .map(|rule| knowledge_candidate(card, DETAIL_ID, DETAIL_ID, &rule)),
    );
    let mut captures = cards
        .iter()
        .map(|card| card.derivative.reference.capture_id.clone())
        .collect::<Vec<_>>();
    captures.sort_unstable();
    captures.dedup();
    let facts = entry.facts(captures, &card.source_locator);
    let mut texts = entry.texts();
    let joined = |selects: &dyn Fn(entries::Origin) -> bool| {
        texts
            .iter()
            .filter(|(origin, _)| selects(*origin))
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let content = joined(&|origin| {
        !matches!(
            origin,
            entries::Origin::Screen
                | entries::Origin::UncertainTranscript
                | entries::Origin::Detail
                | entries::Origin::Author
                | entries::Origin::Terms
        )
    });
    // Lus avec des erreurs : ils comptent moins.
    let screen = joined(&|origin| {
        matches!(
            origin,
            entries::Origin::Screen | entries::Origin::UncertainTranscript
        )
    });
    let detail = joined(&|origin| origin == entries::Origin::Detail);
    let title = joined(&|origin| origin == entries::Origin::Title);
    let people = joined(&|origin| origin == entries::Origin::Author);
    let search_terms = joined(&|origin| origin == entries::Origin::Terms);
    let stems = |value: &str, language: Language| {
        knowledge_raw_tokens(value)
            .iter()
            .map(|token| stemmer.stem(token, language))
            .collect::<Vec<_>>()
            .join(" ")
    };
    texts.sort_by_key(|(origin, _)| *origin);
    Ok(Some(doc!(
        fields.text => knowledge_tokens(&content).join(" "),
        fields.text_french => stems(&content, Language::French),
        fields.text_english => stems(&content, Language::English),
        fields.terms_french => stems(&search_terms, Language::French),
        fields.terms_english => stems(&search_terms, Language::English),
        fields.title_french => stems(&title, Language::French),
        fields.title_english => stems(&title, Language::English),
        fields.people => knowledge_tokens(&people).join(" "),
        fields.screen_french => stems(&screen, Language::French),
        fields.screen_english => stems(&screen, Language::English),
        fields.detail_french => stems(&detail, Language::French),
        fields.detail_english => stems(&detail, Language::English),
        fields.facts => serde_json::to_string(&facts).context("serializing knowledge facts")?,
        fields.source => serde_json::to_string(&KnowledgeSource {
            captured_at: entry.captured_at,
            candidates,
            texts,
        })
        .context("serializing knowledge Source")?,
    )))
}

fn knowledge_candidates(cards: &[&KnowledgeCardRecord]) -> Vec<KnowledgeResult> {
    cards
        .iter()
        .flat_map(|card| {
            card.statements
                .iter()
                .map(move |statement| (card, statement))
        })
        .filter(|(_, statement)| {
            !is_metadata_only_statement(&statement.text)
                && !knowledge_tokens(&statement.text).is_empty()
        })
        .map(|(card, statement)| {
            knowledge_candidate(card, &statement.id, &statement.kind, &statement.text)
        })
        .collect()
}

fn knowledge_candidate(
    card: &KnowledgeCardRecord,
    id: &str,
    kind: &str,
    text: &str,
) -> KnowledgeResult {
    KnowledgeResult {
        text: text.to_string(),
        kind: kind.to_string(),
        reference: card.derivative.reference.clone(),
        statement_id: id.to_string(),
        source: KnowledgeSourceSummary {
            locator: card.source_locator.clone(),
        },
    }
}

pub(super) fn knowledge_statement_content(text: &str) -> &str {
    KNOWLEDGE_STATEMENT_PREFIXES
        .iter()
        .find_map(|prefix| text.strip_prefix(prefix))
        .unwrap_or(text)
        .trim()
}

pub(super) fn is_metadata_only_statement(text: &str) -> bool {
    let text = knowledge_statement_content(text);
    let mut has_marker = false;
    let mut has_token = false;
    for token in text.split_whitespace() {
        let token = token.trim_matches(|character: char| {
            !character.is_alphanumeric() && character != '#' && character != '@'
        });
        if token.is_empty() {
            continue;
        }
        has_token = true;
        if !token.starts_with(['#', '@']) {
            return false;
        }
        has_marker = true;
    }
    has_token && has_marker
}

pub(super) fn register_knowledge_analyzer(index: &Index) {
    index.tokenizers().register(
        KNOWLEDGE_ANALYZER_VERSION,
        TextAnalyzer::builder(SimpleTokenizer::default())
            .filter(LowerCaser)
            .build(),
    );
}

pub(super) fn knowledge_fields(schema: &Schema) -> Result<KnowledgeFields> {
    let field = |name: &str| {
        schema
            .get_field(name)
            .with_context(|| format!("reading knowledge {name} field"))
    };
    Ok(KnowledgeFields {
        text: field("text")?,
        text_french: field("text_french")?,
        text_english: field("text_english")?,
        terms_french: field("terms_french")?,
        terms_english: field("terms_english")?,
        title_french: field("title_french")?,
        title_english: field("title_english")?,
        people: field("people")?,
        screen_french: field("screen_french")?,
        screen_english: field("screen_english")?,
        detail_french: field("detail_french")?,
        detail_english: field("detail_english")?,
        source: field("source")?,
        facts: field("facts")?,
    })
}

pub(super) fn read_knowledge_metadata() -> Result<KnowledgeIndexMetadata> {
    read_json(&knowledge_metadata_path()?).context("reading knowledge Index metadata")
}

pub(super) fn record_knowledge_degradation(error: &anyhow::Error) {
    let result = (|| -> Result<()> {
        let directory = repository_dir()?;
        fs::create_dir_all(&directory).context("creating knowledge Index status directory")?;
        write_json(
            &knowledge_status_path()?,
            &AgentError {
                error: StructuredError {
                    code: "index_degraded".to_string(),
                    message: format!("{error:#}"),
                    capability: None,
                },
            },
        )
    })();
    drop(result);
}

fn clear_knowledge_degradation() -> Result<()> {
    let path = knowledge_status_path()?;
    if path
        .try_exists()
        .context("checking knowledge Index status")?
    {
        fs::remove_file(&path)
            .with_context(|| format!("clearing knowledge Index status {}", path.display()))?;
    }
    Ok(())
}

fn read_knowledge_degradation() -> Result<Option<StructuredError>> {
    let path = knowledge_status_path()?;
    if !path
        .try_exists()
        .context("checking knowledge Index status")?
    {
        return Ok(None);
    }
    let status: AgentError = read_json(&path)?;
    Ok(Some(status.error))
}
