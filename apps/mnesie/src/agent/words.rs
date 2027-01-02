//! Les mots d'une Fiche ou d'une recherche, sans accents, et leur racine en français et en anglais.

use std::cell::RefCell;
use std::collections::HashMap;

use tantivy::tokenizer::{Language, RawTokenizer, Stemmer, TextAnalyzer, TokenStream};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Mots sans sujet, ignorés dans une Requête. Écrits sans accent, comme les tokens. Un mot
/// qui a aussi un sujet n'y est pas : « son », « font », « sans », « about », « été ».
/// `STOP_WORDS` de `packages/interface/search.js` garde la même liste.
const KNOWLEDGE_STOP_WORDS: &[&str] = &[
    // Articles, pronoms et déterminants.
    "a an au aux ca ce ceci cela celle celles celui ces cet cette ceux ci des dont du elle elles he",
    "his i il ils it its je la laquelle le lequel les lesquelles lesquels leur leurs lui ma me mes",
    "moi mon my nos notre nous on our plusieurs quel quelle quelles quelqu quelque quelquechose",
    "quelques quels qui quoi rien sa se ses she soi ta te tes that the their them these they this",
    "those toi ton tu un une vos votre vous we what which who y you your",
    // Lettres élidées, et contractions anglaises.
    "c d j jusqu l ll lorsqu m n puisqu qu re s t ve",
    // Liaisons.
    "ainsi alors and as at aussi avec because by chez comme comment dans de depuis donc en et for",
    "from how if in into is lorsque mais ni of or ou par parce pour pourquoi puis puisque quand que",
    "si so sur than then to vers when where why with",
    // Adverbes.
    "all any assez beaucoup bien dedans deja dessus encore here ici jamais just ne not pas peu plus",
    "plutot presque some souvent tellement there too toujours tous tout toute toutes tres trop very",
    "voici voila vraiment",
    // Être, avoir et auxiliaires.
    "aie aient ait am are auraient aurais aurait avaient avais avait avez avoir avons be been being",
    "can could did do does es est etaient etais etait etant etes etiez etions etre faire fais faisais",
    "faisait fait fallait fasse faut fera ferait get had has have having ont peut peuvent peux",
    "pouvais pouvait puisse sera serais serait seront should soient sois soit sommes sont suis va",
    "vais veut veux vont was were will would",
    // Hésitations et mots vagues.
    "bah ben bref chose choses euh hein heu hum machin something stuff thing things truc trucs",
    // Forme de la demande, qui n'est pas son sujet.
    "example examples exemple exemples",
    // Ce que dit la personne de son souvenir.
    "aimais cherchais cherche crois disais disait pensais rappelle sais savais souviens trouvais",
    "voulais",
];
/// « j'ai » n'est pas « AI » : seule la lettre élidée qui précède les distingue.
const KNOWLEDGE_BEFORE_HAVE: &[&str] = &["j", "l", "n", "y"];

/// Un mot de Requête : sa forme exacte et ses racines, comparées chacune au
/// champ indexé de la même façon.
#[derive(Clone)]
pub(super) struct KnowledgeWord {
    pub(super) typed: String,
    pub(super) exact: String,
    pub(super) french: String,
    pub(super) english: String,
}

fn is_stop_word(token: &str) -> bool {
    KNOWLEDGE_STOP_WORDS
        .iter()
        .flat_map(|line| line.split(' '))
        .any(|word| word == token)
}

/// Mots utiles d'une Requête, puis chaque paire de mots utiles qui se suivent, avec les mots
/// vides qui les séparent. Une Requête faite seulement de mots vides les garde.
pub(super) fn knowledge_words(
    query: &str,
    stemmer: &KnowledgeStemmer,
) -> (Vec<KnowledgeWord>, Vec<Vec<KnowledgeWord>>) {
    let all = knowledge_raw_tokens(query)
        .into_iter()
        .map(|token| stemmer.word(token))
        .collect::<Vec<_>>();
    let is_have = |position: usize| {
        all.get(position).is_some_and(|word| word.exact == "ai")
            && position
                .checked_sub(1)
                .and_then(|before| all.get(before))
                .is_some_and(|word| KNOWLEDGE_BEFORE_HAVE.contains(&word.exact.as_str()))
    };
    let mut useful = all
        .iter()
        .enumerate()
        .filter(|(position, word)| !is_stop_word(&word.exact) && !is_have(*position))
        .collect::<Vec<_>>();
    if useful.is_empty() {
        useful = all.iter().enumerate().collect();
    }
    let pairs = useful
        .iter()
        .zip(useful.iter().skip(1))
        .filter_map(|((first, _), (second, _))| {
            all.get(*first..=*second).map(<[KnowledgeWord]>::to_vec)
        })
        .collect();
    let words = useful.into_iter().map(|(_, word)| word.clone()).collect();
    (words, pairs)
}

/// Racines déjà calculées : un mot revient des centaines de fois dans la bibliothèque.
#[derive(Default)]
pub(super) struct KnowledgeStemmer(RefCell<HashMap<(String, Language), String>>);

impl KnowledgeStemmer {
    pub(super) fn word(&self, token: String) -> KnowledgeWord {
        KnowledgeWord {
            exact: fold_accents(&token),
            french: self.stem(&token, Language::French),
            english: self.stem(&token, Language::English),
            typed: token,
        }
    }

    /// Racine d'un mot, sans accent. Les règles françaises lisent les accents : la
    /// racine se calcule donc avant de les retirer.
    pub(super) fn stem(&self, token: &str, language: Language) -> String {
        self.0
            .borrow_mut()
            .entry((token.to_string(), language))
            .or_insert_with(|| {
                let mut analyzer = TextAnalyzer::builder(RawTokenizer::default())
                    .filter(Stemmer::new(language))
                    .build();
                let mut stream = analyzer.token_stream(token);
                let mut stem = token.to_string();
                stream.process(&mut |token| stem.clone_from(&token.text));
                fold_accents(&stem)
            })
            .clone()
    }
}

pub(super) fn fold_accents(value: &str) -> String {
    value
        .nfd()
        .filter(|character| !is_combining_mark(*character))
        .collect()
}

pub(super) fn knowledge_raw_tokens(value: &str) -> Vec<String> {
    value
        .nfc()
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .split(|character: char| !character.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

pub(super) fn knowledge_tokens(value: &str) -> Vec<String> {
    knowledge_raw_tokens(value)
        .iter()
        .map(|token| fold_accents(token))
        .collect()
}
