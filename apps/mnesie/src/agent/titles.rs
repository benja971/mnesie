//! Le titre d'un post que personne n'a encore nommé : la première phrase qui dit son sujet.

use super::fold_accents;

pub(super) const MAX_TITLE_CHARS: usize = 90;
/// En dessous, « Wow » ou « Trop bien » ne disent pas de quoi le post parle.
const MIN_WORDS: usize = 3;
/// Une phrase qui commence ainsi s'adresse à l'abonné.
const CALLS: [&str; 13] = [
    "follow ",
    "link in ",
    "lien en bio",
    "lien dans la bio",
    "dm me ",
    "tag a ",
    "tag someone",
    "tag ton ",
    "tag ta ",
    "swipe",
    "double tap",
    "save for later",
    "save this",
];
/// Où qu'ils soient, ces mots demandent un abonnement ou un commentaire.
const REQUESTS: [&str; 6] = [
    "abonne-toi",
    "abonnez-vous",
    "en commentaire",
    "dans les commentaires",
    "in the comments",
    "follow for more",
];
/// Ces verbes peuvent aussi ouvrir un vrai sujet : il faut en plus que la phrase parle du post.
const KEEPING: [&str; 8] = [
    "enregistre ",
    "enregistrez ",
    "sauvegarde ",
    "sauvegardez ",
    "partage ",
    "partagez ",
    "garde ",
    "share ",
];
const THIS_POST: [&str; 8] = [
    "ce reel",
    "ce post",
    "cette video",
    "cette publication",
    "pour plus tard",
    "this reel",
    "this post",
    "this video",
];

/// Ce qui suit le mot à écrire, dans « Comment KPI and I'll send it ».
const AFTER_A_WORD: [&str; 5] = ["to", "for", "pour", "below", "if"];
/// Ce qui suit « et » quand l'auteur promet un envoi, dans « Comment KPI et je t'envoie ».
const PROMISE: [&str; 4] = ["i", "i'll", "je", "j'envoie"];

/// La légende d'abord, puis les paroles, puis le texte à l'écran, souvent mal lu. Si aucun ne
/// dit le sujet, la légende telle quelle.
pub(super) fn of_post(
    caption: Option<&str>,
    transcript: Option<&str>,
    screen: Option<&str>,
) -> Option<String> {
    let subject = |text: &str, min_words: usize| {
        sentences(text)
            .find(|sentence| count_words(sentence) >= min_words && !is_call_to_action(sentence))
            .map(|sentence| shortened(&sentence))
    };
    [caption, transcript, screen]
        .into_iter()
        .flatten()
        .find_map(|text| subject(text, MIN_WORDS))
        .or_else(|| subject(caption?, 1))
        .or_else(|| title_from(caption?))
}

/// Ni la ponctuation isolée, ni un compte, ni une adresse ne disent un sujet.
fn count_words(sentence: &str) -> usize {
    sentence
        .split_whitespace()
        .filter(|word| {
            word.contains(char::is_alphanumeric) && !word.starts_with('@') && !word.contains("://")
        })
        .count()
}

/// Les phrases d'un texte. Un émoji sépare deux phrases.
fn sentences(text: &str) -> impl Iterator<Item = String> {
    text.lines()
        .flat_map(|line| line.split(is_emoji))
        .flat_map(|part| {
            let mut sentences = vec![Vec::new()];
            for word in part.split_whitespace() {
                if let Some(sentence) = sentences.last_mut() {
                    sentence.push(word);
                }
                if ends_a_sentence(word) {
                    sentences.push(Vec::new());
                }
            }
            sentences
        })
        .map(|words| {
            without_tags(&words)
                .trim_start_matches(|character: char| "-–—•·*→>|~:,. ".contains(character))
                .trim_end_matches(['.', ':', ' '])
                .to_string()
        })
        .filter(|sentence| sentence.contains(char::is_alphanumeric))
}

/// « M. » et « U.S. » ne finissent pas une phrase.
fn ends_a_sentence(word: &str) -> bool {
    let is_abbreviation = |word: &str| {
        word.contains('.') || (word.chars().count() == 1 && word.contains(char::is_uppercase))
    };
    word.ends_with(['!', '?'])
        || word
            .strip_suffix('.')
            .is_some_and(|word| !is_abbreviation(word))
}

/// Un mot-dièse seul dans la phrase en est un mot. À la fin, ou à plusieurs, ce sont des étiquettes.
fn without_tags(words: &[&str]) -> String {
    let is_tag = |word: &&str| word.starts_with('#') && word.contains(char::is_alphabetic);
    words
        .chunk_by(|left, right| is_tag(left) == is_tag(right))
        .scan(0_usize, |seen, run| {
            *seen = seen.saturating_add(run.len());
            Some((run, *seen == words.len()))
        })
        .filter(|(run, is_last)| !run.first().is_some_and(is_tag) || (run.len() == 1 && !is_last))
        .flat_map(|(run, _)| run)
        .map(|word| {
            if is_tag(word) {
                word.trim_start_matches('#')
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

const fn is_emoji(character: char) -> bool {
    matches!(
        character,
        '\u{1F000}'..='\u{1FAFF}' | '\u{2600}'..='\u{27BF}' | '\u{2B00}'..='\u{2BFF}' | '\u{FE0F}' | '\u{200D}'
    )
}

fn is_call_to_action(sentence: &str) -> bool {
    let plain = fold_accents(&sentence.to_lowercase()).replace('’', "'");
    CALLS.iter().any(|call| plain.starts_with(call))
        || REQUESTS.iter().any(|request| plain.contains(request))
        || (KEEPING.iter().any(|verb| plain.starts_with(verb))
            && THIS_POST.iter().any(|post| plain.contains(post)))
        || asks_for_a_comment(sentence, &plain)
}

/// « Commente BUDGET », « Comment “KPI” ». « Comment choisir » est un sujet.
fn asks_for_a_comment(sentence: &str, plain: &str) -> bool {
    if ["commente ", "commentez "]
        .iter()
        .any(|verb| plain.starts_with(verb))
    {
        return true;
    }
    let words = plain.split_whitespace().skip(1);
    let asked = sentence.split_whitespace().nth(1).unwrap_or_default();
    let is_shouted = asked
        .chars()
        .filter(|character| character.is_alphabetic())
        .count()
        > 1
        && !asked.chars().any(char::is_lowercase);
    plain.starts_with("comment ")
        && (asked.starts_with(['"', '“', '”', '«', '\''])
            || (is_shouted && is_end_of_request(words.skip(1))))
}

fn is_end_of_request<'a>(mut words: impl Iterator<Item = &'a str>) -> bool {
    match words.next() {
        None => true,
        Some("and" | "et") => words.next().is_some_and(|next| PROMISE.contains(&next)),
        Some(next) => AFTER_A_WORD.contains(&next),
    }
}

/// Première phrase, coupée au dernier mot entier.
pub(super) fn title_from(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let sentence = line
        .split_inclusive(['.', '!', '?'])
        .next()
        .unwrap_or(line)
        .trim_end_matches('.')
        .trim();
    (!sentence.is_empty()).then(|| shortened(sentence))
}

/// Coupée au dernier mot entier qui tient dans un titre.
pub(super) fn shortened(sentence: &str) -> String {
    if sentence.chars().count() <= MAX_TITLE_CHARS {
        return sentence.to_string();
    }
    let mut title = String::new();
    for word in sentence.split_whitespace() {
        let length = title
            .chars()
            .count()
            .saturating_add(word.chars().count())
            .saturating_add(1);
        if length > MAX_TITLE_CHARS {
            break;
        }
        if !title.is_empty() {
            title.push(' ');
        }
        title.push_str(word);
    }
    format!("{title}…")
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "un test doit échouer bruyamment")]
mod tests {
    use super::{of_post, title_from};

    fn from_caption(caption: &str) -> Option<String> {
        of_post(Some(caption), None, None)
    }

    #[test]
    fn a_call_to_action_does_not_name_a_post() {
        for (caption, title) in [
            (
                "Commente BUDGET et je t'envoie le tableau 👇\n\nLa règle des trois enveloppes.",
                "La règle des trois enveloppes",
            ),
            (
                "Comment “KPI” and I'll send you the file.\nOne card, one number",
                "One card, one number",
            ),
            (
                "Enregistre ce reel pour plus tard 🔖 Trois façons de tailler un rosier",
                "Trois façons de tailler un rosier",
            ),
            (
                "Comment KPI to get the file. One card, one number",
                "One card, one number",
            ),
            (
                "Écris BUDGET en commentaire. Tenir son budget",
                "Tenir son budget",
            ),
            ("Like et abonne-toi\nTenir son budget", "Tenir son budget"),
            ("Trop bien ! Je sépare mon argent", "Je sépare mon argent"),
            ("Crédit : @studio\nTenir son budget", "Tenir son budget"),
            (
                "Lien ici : https://x.fr\nTenir son budget",
                "Tenir son budget",
            ),
            ("- Tenir son budget #argent #budget", "Tenir son budget"),
            (
                "Comment installer #Docker sur un NAS",
                "Comment installer Docker sur un NAS",
            ),
            (
                "#Rust est plus rapide que Go",
                "Rust est plus rapide que Go",
            ),
            ("#argent #budget\nTenir son budget", "Tenir son budget"),
            (
                "3 git commands you don't use enough 🔥 Follow for more",
                "3 git commands you don't use enough",
            ),
        ] {
            assert_eq!(from_caption(caption).as_deref(), Some(title), "{caption}");
        }
    }

    #[test]
    fn a_real_subject_is_kept_even_if_it_starts_like_a_call() {
        for caption in [
            "Comment choisir ses graphiques ?",
            "Comment CSS a changé en dix ans",
            "Sauvegarde ta base Postgres chaque nuit",
            "Partage d'écran sous Wayland",
            "Comment IA et robotique changent l'usine",
            "M. Dupont explique la fiscalité",
            "The U.S. economy is slowing down",
            "$10,000 in 30 days",
            "[Tuto] Installer Nix",
            "Passer à la v1.2 sans rien casser",
        ] {
            assert_eq!(from_caption(caption).as_deref(), Some(caption));
        }
    }

    #[test]
    fn the_speech_then_the_screen_name_a_post_whose_caption_says_nothing() {
        let caption = Some("Commente BUDGET 👇\n#argent");
        let speech = Some("Stop. Je sépare mon argent en trois enveloppes. Et voilà.");
        let screen = Some("La règle 50 / 30 / 20");

        assert_eq!(
            of_post(caption, speech, screen).as_deref(),
            Some("Je sépare mon argent en trois enveloppes")
        );
        assert_eq!(of_post(caption, None, screen).as_deref(), screen);
        assert_eq!(of_post(None, None, None), None);
    }

    #[test]
    fn a_poor_caption_is_better_than_no_title() {
        assert_eq!(from_caption("Trop bien 😍").as_deref(), Some("Trop bien"));
        assert_eq!(from_caption("Follow").as_deref(), Some("Follow"));
    }

    #[test]
    fn a_long_first_sentence_is_cut_between_words() {
        assert_eq!(
            title_from("Une métrique en haut. Le reste suit.").unwrap(),
            "Une métrique en haut"
        );
        let title = title_from(&"mot ".repeat(60)).unwrap();
        assert!(title.ends_with("mot…"));
        assert!(title.chars().count() <= 91);
        assert_eq!(title_from(" \n "), None);
    }
}
