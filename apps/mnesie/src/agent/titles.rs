//! Le titre d'un post que personne n'a encore nommé : la première phrase qui dit son sujet.

use super::entries::{shortened, title_from};
use super::fold_accents;

/// En dessous, « Wow » ou « Trop bien » ne disent pas de quoi le post parle.
const MIN_WORDS: usize = 3;
/// Une phrase qui commence ainsi s'adresse à l'abonné.
const CALLS: [&str; 15] = [
    "abonne-toi",
    "abonnez-vous",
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
const AFTER_A_WORD: [&str; 7] = ["and", "et", "to", "for", "pour", "below", "if"];

/// La légende d'abord, puis les paroles, puis le texte à l'écran, souvent mal lu. Si aucun ne
/// dit le sujet, la légende telle quelle.
pub(super) fn of_post(
    caption: Option<&str>,
    transcript: Option<&str>,
    screen: Option<&str>,
) -> Option<String> {
    let subject = |text: &str, min_words: usize| {
        sentences(text)
            .find(|sentence| {
                sentence.split_whitespace().count() >= min_words && !is_call_to_action(sentence)
            })
            .map(|sentence| shortened(&sentence))
    };
    [caption, transcript, screen]
        .into_iter()
        .flatten()
        .find_map(|text| subject(text, MIN_WORDS))
        .or_else(|| subject(caption?, 1))
        .or_else(|| title_from(caption?))
}

/// Les phrases d'un texte, sans mot-dièse ni émoji. Un émoji sépare deux phrases.
fn sentences(text: &str) -> impl Iterator<Item = String> {
    text.lines()
        .flat_map(|line| line.split(is_emoji))
        .flat_map(|part| {
            let mut sentences = vec![Vec::new()];
            for word in part.split_whitespace() {
                if word.starts_with('#') {
                    continue;
                }
                if let Some(sentence) = sentences.last_mut() {
                    sentence.push(word);
                }
                if word.ends_with(['.', '!', '?']) {
                    sentences.push(Vec::new());
                }
            }
            sentences
        })
        .map(|words| {
            words
                .join(" ")
                .trim_start_matches(|character: char| {
                    !character.is_alphanumeric() && !"«“\"'@(".contains(character)
                })
                .trim_end_matches(['.', ':', ' '])
                .to_string()
        })
        .filter(|sentence| sentence.chars().any(char::is_alphanumeric))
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
    let mut words = plain.split_whitespace();
    let _verb = words.next();
    let asked = sentence.split_whitespace().nth(1).unwrap_or_default();
    let is_shouted = asked
        .chars()
        .filter(|character| character.is_alphabetic())
        .count()
        > 1
        && !asked.chars().any(char::is_lowercase);
    plain.starts_with("comment ")
        && (asked.starts_with(['"', '“', '”', '«', '\''])
            || (is_shouted && words.nth(1).is_none_or(|next| AFTER_A_WORD.contains(&next))))
}

#[cfg(test)]
mod tests {
    use super::of_post;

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
}
