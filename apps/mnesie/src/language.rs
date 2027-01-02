//! Reconnaît la langue d'un texte à ses mots les plus courants. Sert à juger une
//! transcription : du charabia n'en contient presque pas.

/// Les langues que le Modèle de transcription lit, avec leurs mots courants.
const COMMON_WORDS: [(&str, &str); 25] = [
    ("en", ENGLISH_WORDS),
    (
        "fr",
        "le la les des du de et est que qui pour dans avec une vous sur je tu il elle pas mais ça ce c on un en",
    ),
    (
        "es",
        "el los las la y es que en con por para una un del de se más pero como tu lo esto",
    ),
    (
        "it",
        "il gli di che è per con una un non sono più come questo ma nel della la e le si",
    ),
    (
        "pt",
        "o os as e é que em com por para uma um do da de não mais mas você se isso",
    ),
    (
        "de",
        "der die das und ist nicht ein eine mit für auf ich du sie wir zu es den von so",
    ),
    (
        "nl",
        "de het een en is niet van met voor op ik je we dat dit te zijn maar",
    ),
    (
        "sv",
        "och att det är en som på för med inte jag du vi den ett av till hur",
    ),
    (
        "da",
        "og at det er en som på for med ikke jeg du vi den et af til hvordan",
    ),
    (
        "fi",
        "ja on se että ei tämä mutta kun niin voit miten sitten hän olen ole eikä ensin",
    ),
    (
        "et",
        "ja on see et ei ma sa ta kui aga siis kuidas mis oma ka või",
    ),
    (
        "lv",
        "un ir tas ka ne es tu mēs ar par no uz kā bet lai šis",
    ),
    (
        "lt",
        "ir yra tai kad ne aš tu mes su į iš kaip bet ar šis per",
    ),
    (
        "pl",
        "i w na z że to jest nie się jak ale do po dla co jestem ten tym",
    ),
    (
        "cs",
        "a v na s že to je ne se jak ale do po pro co jsem ten si",
    ),
    (
        "sk",
        "a v na s že to je nie sa ako ale do po pre čo som ten si",
    ),
    (
        "sl",
        "in v na z da to je ne se kako ali do po za kaj sem ta pa",
    ),
    (
        "hr",
        "i u na s da to je ne se kako ali do po za što sam ovo su",
    ),
    (
        "hu",
        "a az és hogy nem egy ez van de meg is ha mint ma majd nagyon",
    ),
    (
        "ro",
        "și să în de la cu pe nu este un o că mai din care acest",
    ),
    (
        "mt",
        "u li ta il fil ma huwa hija dan din għal minn jew biex",
    ),
    (
        "bg",
        "и в на с че това е не се как но да по за какво съм от",
    ),
    ("ru", "и в на с что это не как но я вы мы по за из для у а"),
    ("uk", "і в на з що це не як але я ви ми по за із для у та"),
    (
        "el",
        "και το η ο να είναι που με για σε από δεν τα την του θα ένα",
    ),
];
/// Mots anglais sans homographe français.
const ENGLISH_WORDS: &str =
    "the of and with you your this that they are was for what how can from is to it in we i my a";
/// En dessous, un texte ne dit pas sa langue.
const MIN_WORDS: usize = 12;
/// Part de mots courants qu'une phrase dépasse largement : un tiers dans une vraie langue.
const MIN_COMMON_PERCENT: usize = 12;
/// Part de mots anglais au-delà de laquelle un passage a changé de langue.
const MAX_ENGLISH_PERCENT: usize = 15;
/// Un titre anglais (« The Art of War ») a déjà deux mots courants différents.
const MIN_ENGLISH_WORDS: usize = 3;

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn is_common(word: &str, common: &str) -> bool {
    common.split(' ').any(|one| one == word)
}

/// Langue du texte, `None` si aucune n'est reconnue.
pub fn detect(text: &str) -> Option<&'static str> {
    let words = words(text);
    let (count, code) = COMMON_WORDS
        .iter()
        .map(|(code, common)| {
            let count = words.iter().filter(|word| is_common(word, common)).count();
            (count, *code)
        })
        .max_by_key(|(count, _)| *count)?;
    (count.saturating_mul(100) >= words.len().saturating_mul(MIN_COMMON_PERCENT) && count > 0)
        .then_some(code)
}

/// Faux si un texte assez long n'a presque aucun mot courant d'une langue lue.
pub fn is_readable(text: &str) -> bool {
    words(text).len() < MIN_WORDS || detect(text).is_some()
}

/// Vrai si un passage d'une vidéo en `language` est passé à l'anglais. Un titre ou
/// un nom d'outil anglais ne suffit pas.
pub fn has_drifted(text: &str, language: &str) -> bool {
    let Some((_, native)) = COMMON_WORDS
        .iter()
        .find(|(code, _)| *code == language && *code != "en")
    else {
        return false;
    };
    let words = words(text);
    let mut english = words
        .iter()
        .filter(|word| is_common(word, ENGLISH_WORDS) && !is_common(word, native))
        .collect::<Vec<_>>();
    let native = words.iter().filter(|word| is_common(word, native)).count();
    let share = english.len().saturating_mul(100);
    let limit = english
        .len()
        .saturating_add(native)
        .saturating_mul(MAX_ENGLISH_PERCENT);
    english.sort_unstable();
    english.dedup();
    english.len() >= MIN_ENGLISH_WORDS && share > limit
}

#[cfg(test)]
mod tests {
    use super::{detect, has_drifted, is_readable};

    #[test]
    fn speech_in_a_read_language_is_readable() {
        for (language, text) in [
            (
                "fr",
                "Aujourd'hui je vous montre comment faire un beau site sans écrire de code avec cet outil",
            ),
            (
                "pl",
                "Dzisiaj pokażę wam, jak zrobić ładną stronę. To jest bardzo proste i nie kosztuje nic",
            ),
            (
                "hu",
                "Ma megmutatom, hogyan lehet szép weboldalt készíteni. Nyisd meg a böngészőt, és hozz létre egy új fiókot. Ez nagyon egyszerű",
            ),
        ] {
            assert_eq!(detect(text), Some(language));
            assert!(is_readable(text));
        }
    }

    /// Lecture réelle d'une voix de synthèse arabe, langue que le Modèle ne connaît pas.
    #[test]
    fn gibberish_is_not_readable() {
        assert!(!is_readable(
            "Mbaba kamfi ha alfidu. Ayant shlak mkaifa tabani muk rajmi abu duba kitabahai sap min ashivt."
        ));
    }

    #[test]
    fn a_short_list_of_tools_is_kept_without_doubt() {
        assert!(is_readable("Figma, Notion, Supabase, Vercel"));
    }

    #[test]
    fn only_a_passage_turned_to_english_has_drifted() {
        assert!(has_drifted(
            "dans le jardin, and this is how you can grow the best roses for your garden",
            "fr"
        ));
        assert!(!has_drifted(
            "Le livre The Art of War est dans la liste des livres que je vous donne pour ce soir",
            "fr"
        ));
        assert!(!has_drifted("You can do this with the tool", "en"));
    }
}
