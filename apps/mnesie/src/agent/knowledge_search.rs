//! La recherche dans les Fiches : leur classement, et pourquoi chacune répond.

use std::collections::{BTreeSet, HashMap, HashSet};

use anyhow::{Context, Result, bail};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use tantivy::collector::{Count, DocSetCollector, TopDocs};
use tantivy::query::{
    AllQuery, BooleanQuery, BoostQuery, DisjunctionMaxQuery, PhraseQuery, TermQuery,
};
use tantivy::schema::{Field, IndexRecordOption, Term};
use tantivy::{DocAddress, TantivyDocument, doc};

use super::cursor::{
    KnowledgeCursor, decode_knowledge_cursor, encode_knowledge_cursor, validate_page_limit,
};
use super::knowledge_index::{
    KnowledgeFields, KnowledgeResult, KnowledgeSource, knowledge_fields,
    knowledge_statement_content, lock_knowledge_index_shared, lock_readable_knowledge_index,
    open_knowledge_index, read_knowledge_metadata, register_knowledge_analyzer,
    unlock_knowledge_index,
};
use super::text_search::stored_search_string;
use super::words::{
    KnowledgeStemmer, KnowledgeWord, knowledge_raw_tokens, knowledge_tokens, knowledge_words,
};
use super::{entries, print_json, structured_error};

const KNOWLEDGE_PHRASE_BOOST: f32 = 2.0;
/// Deux mots voisins comptent aussi sous une autre forme, moins : « graphique animé ».
const KNOWLEDGE_CLOSE_PHRASE_BOOST: f32 = 1.0;
const KNOWLEDGE_EXACT_BOOST: f32 = 2.0;
const KNOWLEDGE_TERMS_BOOST: f32 = 0.5;
/// Le nom d'un compte retrouve ses posts, sans passer devant leur sujet.
const KNOWLEDGE_PEOPLE_BOOST: f32 = 0.5;
/// Le texte lu par OCR est abondant et parfois faux.
const KNOWLEDGE_SCREEN_BOOST: f32 = 0.5;
/// Une règle cite des mots de passage : elle retrouve une Source sans passer devant son sujet.
const KNOWLEDGE_DETAIL_BOOST: f32 = 0.5;
/// Dès trois mots utiles, un seul mot trouvé ne dit rien du sujet.
const KNOWLEDGE_LONG_QUERY: usize = 3;
const KNOWLEDGE_LONG_QUERY_MATCHES: usize = 2;

/// Un Résultat et la raison de sa place.
#[derive(Clone, Deserialize, Serialize)]
pub(super) struct RankedResult {
    #[serde(flatten)]
    pub(super) result: KnowledgeResult,
    pub(super) why: Why,
}

/// Why a result was found. The points add up to its rank score.
#[derive(Clone, Deserialize, Serialize, JsonSchema)]
pub(super) struct Why {
    words: Vec<WordMatch>,
    /// Searched words that the post does not contain.
    missing: Vec<String>,
    phrase: PhraseMatch,
    /// true when the post holds less than half of the searched words: a weak result.
    fallback: bool,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
struct WordMatch {
    /// The searched word.
    query: String,
    /// The word of the post that matched it.
    found: String,
    how: MatchKind,
    /// Where it was found, most telling place first.
    origins: Vec<entries::Origin>,
    points: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum MatchKind {
    /// Same word.
    Exact,
    /// Another form of the word.
    Close,
    /// Only in the search terms that a model added.
    Related,
}

/// Searched words that follow each other in the post as in the query.
#[derive(Clone, Deserialize, Serialize, JsonSchema)]
struct PhraseMatch {
    found: bool,
    points: f64,
}

/// Une Source trouvée, avec ce qui la présente.
pub(super) struct KnowledgeMatch {
    pub(super) ranked: RankedResult,
    pub(super) facts: entries::Facts,
}

/// Sources qui correspondent à une Requête, dans l'ordre de Pertinence lexicale.
pub(super) struct KnowledgeMatches {
    normalized_query: String,
    snapshot: String,
    pub(super) matches: Vec<KnowledgeMatch>,
}

#[derive(Serialize)]
struct KnowledgePage {
    results: Vec<RankedResult>,
    next_cursor: Option<String>,
}

pub(super) fn search_knowledge(query: &str, cursor: Option<&str>, limit: usize) -> Result<()> {
    validate_page_limit(limit)?;
    if let Some(cursor) = cursor {
        let normalized_query = normalized_knowledge_query(query)?;
        let cursor = decode_knowledge_cursor(cursor)?;
        let lock = lock_knowledge_index_shared()?;
        let metadata = read_knowledge_metadata()?;
        if cursor.version != 2
            || cursor.query != normalized_query
            || cursor.snapshot != metadata.snapshot
            || cursor.position > cursor.results.len()
        {
            unlock_knowledge_index(&lock)?;
            bail!("pagination cursor does not match this operation or snapshot");
        }
        let page = knowledge_page(cursor, limit)?;
        unlock_knowledge_index(&lock)?;
        return print_json(&page);
    }
    let found = find_knowledge(query)?;
    print_json(&knowledge_page(
        KnowledgeCursor {
            version: 2,
            query: found.normalized_query,
            snapshot: found.snapshot,
            position: 0,
            results: found.matches.into_iter().map(|one| one.ranked).collect(),
        },
        limit,
    )?)
}

fn normalized_knowledge_query(query: &str) -> Result<String> {
    let tokens = knowledge_tokens(query);
    if tokens.is_empty() {
        return Err(structured_error(
            "invalid_request",
            "knowledge search query must contain at least one token",
        ));
    }
    Ok(tokens.join(" "))
}

pub(super) fn find_knowledge(query: &str) -> Result<KnowledgeMatches> {
    let normalized_query = normalized_knowledge_query(query)?;
    let (lock, metadata) = lock_readable_knowledge_index()?;
    let matches = ranked_knowledge(query)?;
    unlock_knowledge_index(&lock)?;
    Ok(KnowledgeMatches {
        normalized_query,
        snapshot: metadata.snapshot,
        matches,
    })
}

/// Ce qui présente chaque Source de l'Index, sans ordre.
pub(super) fn knowledge_facts() -> Result<Vec<entries::Facts>> {
    let (lock, _) = lock_readable_knowledge_index()?;
    let index = open_knowledge_index()?;
    let field = knowledge_fields(&index.schema())?.facts;
    let searcher = index
        .reader()
        .map_err(|error| anyhow::anyhow!(error))
        .context("opening knowledge Index reader")?
        .searcher();
    let facts = searcher
        .search(&AllQuery, &DocSetCollector)
        .map_err(|error| anyhow::anyhow!(error))
        .context("listing knowledge Sources")?
        .into_iter()
        .map(|address| {
            let document: TantivyDocument = searcher
                .doc(address)
                .map_err(|error| anyhow::anyhow!(error))
                .context("reading knowledge Source")?;
            stored_facts(&document, field)
        })
        .collect::<Result<_>>()?;
    unlock_knowledge_index(&lock)?;
    Ok(facts)
}

fn stored_facts(document: &TantivyDocument, field: Field) -> Result<entries::Facts> {
    serde_json::from_str(&stored_search_string(document, field, "facts")?)
        .context("parsing knowledge Source facts")
}

fn ranked_knowledge(query: &str) -> Result<Vec<KnowledgeMatch>> {
    let index = open_knowledge_index()?;
    register_knowledge_analyzer(&index);
    let fields = knowledge_fields(&index.schema())?;
    let stemmer = KnowledgeStemmer::default();
    let (words, pairs) = knowledge_words(query, &stemmer);
    let searcher = index
        .reader()
        .map_err(|error| anyhow::anyhow!(error))
        .context("opening knowledge Index reader")?
        .searcher();
    let result_limit =
        usize::try_from(searcher.num_docs()).context("counting knowledge Sources")?;
    // Une recherche par mot : ses points classent la Source et expliquent sa place.
    let points = |query: &dyn tantivy::query::Query| -> Result<HashMap<DocAddress, f64>> {
        if result_limit == 0 {
            return Ok(HashMap::new());
        }
        // Seul, `TopDocs` additionne les champs d'un `DisjunctionMaxQuery` au lieu de garder
        // le meilleur. `Count` évite ce raccourci de tantivy.
        let collector = (TopDocs::with_limit(result_limit).order_by_score(), Count);
        Ok(searcher
            .search(query, &collector)
            .map_err(|error| anyhow::anyhow!(error))
            .context("searching knowledge Sources")?
            .0
            .into_iter()
            .map(|(points, address)| (address, f64::from(points)))
            .collect())
    };
    let by_word = words
        .iter()
        .map(|word| points(&knowledge_word_query(&fields, word)))
        .collect::<Result<Vec<_>>>()?;
    let by_pair = pairs
        .iter()
        .map(|pair| points(&knowledge_phrase_query(&fields, pair)))
        .collect::<Result<Vec<_>>>()?;
    let addresses = by_word
        .iter()
        .flat_map(HashMap::keys)
        .copied()
        .collect::<HashSet<_>>();
    let mut matches = addresses
        .into_iter()
        .map(|address| {
            let document: TantivyDocument = searcher
                .doc(address)
                .map_err(|error| anyhow::anyhow!(error))
                .context("reading knowledge Search result")?;
            let source: KnowledgeSource =
                serde_json::from_str(&stored_search_string(&document, fields.source, "source")?)
                    .context("parsing knowledge Source")?;
            let word_points = by_word
                .iter()
                .map(|points| points.get(&address).copied())
                .collect::<Vec<_>>();
            let paired = by_pair
                .iter()
                .filter_map(|points| points.get(&address))
                .sum::<f64>();
            let score = word_points.iter().flatten().sum::<f64>() + paired;
            let why = explain(&source.texts, &words, &word_points, paired, &stemmer);
            let result = knowledge_result_for(source.candidates, &words, &stemmer)?;
            #[expect(
                clippy::as_conversions,
                clippy::cast_possible_truncation,
                reason = "l'app arrondit de même : mêmes égalités, donc même ordre"
            )]
            let score = score as f32;
            Ok((
                score,
                source.captured_at,
                KnowledgeMatch {
                    ranked: RankedResult { result, why },
                    facts: stored_facts(&document, fields.facts)?,
                },
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    let needed = if words.len() < KNOWLEDGE_LONG_QUERY {
        1
    } else {
        KNOWLEDGE_LONG_QUERY_MATCHES
    };
    matches.retain(|(_, _, one)| one.ranked.why.words.len() >= needed);
    // Les points seuls classent : une phrase complète contient toujours des mots absents
    // de la bonne Fiche, qui ne doit pas passer derrière pour autant.
    matches.sort_unstable_by(
        |(left_score, left_date, left), (right_score, right_date, right)| {
            right_score
                .total_cmp(left_score)
                .then_with(|| right.facts.published_at.cmp(&left.facts.published_at))
                .then_with(|| right_date.cmp(left_date))
                .then_with(|| {
                    left.ranked
                        .result
                        .reference
                        .artifact_id
                        .cmp(&right.ranked.result.reference.artifact_id)
                })
        },
    );
    Ok(matches.into_iter().map(|(_, _, one)| one).collect())
}

/// Dit où chaque mot de la Requête a été trouvé, d'après les points du classement.
fn explain(
    texts: &[(entries::Origin, String)],
    words: &[KnowledgeWord],
    points: &[Option<f64>],
    paired: f64,
    stemmer: &KnowledgeStemmer,
) -> Why {
    let tokens = texts
        .iter()
        .flat_map(|(origin, text)| {
            knowledge_raw_tokens(text)
                .into_iter()
                .map(|token| (*origin, stemmer.word(token)))
        })
        .collect::<Vec<_>>();
    let mut matched = Vec::new();
    let mut missing = Vec::new();
    for (word, points) in words.iter().zip(points) {
        let found = points.and_then(|points| {
            let hits = tokens
                .iter()
                .filter_map(|(origin, token)| {
                    Some((match_kind(*origin, word, token)?, *origin, token))
                })
                .collect::<Vec<_>>();
            // `min_by_key` rend le premier : `texts` suit l'ordre d'`Origin`.
            let (how, _, token) = hits.iter().min_by_key(|(how, _, _)| *how)?;
            Some(WordMatch {
                query: word.typed.clone(),
                found: token.typed.clone(),
                how: *how,
                origins: hits
                    .iter()
                    .map(|(_, origin, _)| *origin)
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect(),
                points,
            })
        });
        match found {
            Some(found) => matched.push(found),
            None => missing.push(word.typed.clone()),
        }
    }
    Why {
        fallback: matched.len() < words.len().div_ceil(2),
        words: matched,
        missing,
        phrase: PhraseMatch {
            found: paired > 0.0,
            points: paired,
        },
    }
}

fn match_kind(
    origin: entries::Origin,
    word: &KnowledgeWord,
    token: &KnowledgeWord,
) -> Option<MatchKind> {
    let is_same = word.exact == token.exact;
    let is_close = word.french == token.french || word.english == token.english;
    match origin {
        entries::Origin::Terms => is_close.then_some(MatchKind::Related),
        // Un nom ne se décline pas.
        entries::Origin::Author => is_same.then_some(MatchKind::Exact),
        _ if is_same => Some(MatchKind::Exact),
        _ => is_close.then_some(MatchKind::Close),
    }
}

fn knowledge_page(mut cursor: KnowledgeCursor, limit: usize) -> Result<KnowledgePage> {
    let end = cursor
        .position
        .saturating_add(limit)
        .min(cursor.results.len());
    let results = cursor
        .results
        .get(cursor.position..end)
        .context("reading bounded knowledge Search page")?
        .to_vec();
    let next_cursor = if end < cursor.results.len() {
        cursor.position = end;
        Some(encode_knowledge_cursor(&cursor)?)
    } else {
        None
    };
    Ok(KnowledgePage {
        results,
        next_cursor,
    })
}

/// Meilleure correspondance d'un mot, parmi ses formes et les champs de l'Index. Un mot
/// du titre ajoute ses points : il dit le sujet, une simple mention ne le dit pas.
fn knowledge_word_query(fields: &KnowledgeFields, word: &KnowledgeWord) -> BooleanQuery {
    let term = |field: Field, token: &str, boost: f32| -> Box<dyn tantivy::query::Query> {
        Box::new(BoostQuery::new(
            Box::new(TermQuery::new(
                Term::from_field_text(field, token),
                IndexRecordOption::WithFreqs,
            )),
            boost,
        ))
    };
    let anywhere = DisjunctionMaxQuery::new(vec![
        term(fields.text, &word.exact, KNOWLEDGE_EXACT_BOOST),
        term(fields.text_french, &word.french, 1.0),
        term(fields.text_english, &word.english, 1.0),
        term(fields.terms_french, &word.french, KNOWLEDGE_TERMS_BOOST),
        term(fields.terms_english, &word.english, KNOWLEDGE_TERMS_BOOST),
        term(fields.people, &word.exact, KNOWLEDGE_PEOPLE_BOOST),
        term(fields.screen_french, &word.french, KNOWLEDGE_SCREEN_BOOST),
        term(fields.screen_english, &word.english, KNOWLEDGE_SCREEN_BOOST),
        term(fields.detail_french, &word.french, KNOWLEDGE_DETAIL_BOOST),
        term(fields.detail_english, &word.english, KNOWLEDGE_DETAIL_BOOST),
    ]);
    let title = DisjunctionMaxQuery::new(vec![
        term(fields.title_french, &word.french, 1.0),
        term(fields.title_english, &word.english, 1.0),
    ]);
    BooleanQuery::union(vec![Box::new(anywhere), Box::new(title)])
}

/// La phrase garde les mots vides, présents dans l'Index : « tableau de bord ».
fn knowledge_phrase_query(fields: &KnowledgeFields, pair: &[KnowledgeWord]) -> DisjunctionMaxQuery {
    let phrase = |field: Field,
                  form: fn(&KnowledgeWord) -> &str,
                  boost: f32|
     -> Box<dyn tantivy::query::Query> {
        Box::new(BoostQuery::new(
            Box::new(PhraseQuery::new(
                pair.iter()
                    .map(|word| Term::from_field_text(field, form(word)))
                    .collect(),
            )),
            boost,
        ))
    };
    DisjunctionMaxQuery::new(vec![
        phrase(fields.text, |word| &word.exact, KNOWLEDGE_PHRASE_BOOST),
        phrase(
            fields.text_french,
            |word| &word.french,
            KNOWLEDGE_CLOSE_PHRASE_BOOST,
        ),
        phrase(
            fields.text_english,
            |word| &word.english,
            KNOWLEDGE_CLOSE_PHRASE_BOOST,
        ),
    ])
}

/// Choisit l'Énoncé de la Source qui contient le plus de mots de la Requête. À
/// égalité, le premier Énoncé de la Fiche la plus récente.
fn knowledge_result_for(
    candidates: Vec<KnowledgeResult>,
    words: &[KnowledgeWord],
    stemmer: &KnowledgeStemmer,
) -> Result<KnowledgeResult> {
    candidates
        .into_iter()
        .rev()
        .max_by_key(|candidate| knowledge_word_matches(&candidate.text, words, stemmer))
        .context("knowledge Source has no Result")
}

fn knowledge_word_matches(
    text: &str,
    words: &[KnowledgeWord],
    stemmer: &KnowledgeStemmer,
) -> usize {
    let tokens = knowledge_raw_tokens(knowledge_statement_content(text))
        .into_iter()
        .map(|token| stemmer.word(token))
        .collect::<Vec<_>>();
    let found = |matches: &dyn Fn(&KnowledgeWord, &KnowledgeWord) -> bool| {
        words
            .iter()
            .filter(|word| tokens.iter().any(|token| matches(word, token)))
            .count()
    };
    let exact = found(&|word, token| word.exact == token.exact);
    let close = found(&|word, token| {
        word.exact == token.exact || word.french == token.french || word.english == token.english
    });
    // Un mot proche compte, un mot exact départage.
    close
        .saturating_mul(words.len().saturating_add(1))
        .saturating_add(exact)
}
