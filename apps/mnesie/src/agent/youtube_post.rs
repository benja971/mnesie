//! Post `YouTube` : son texte, ses images et ce qui lui est joint, lus sur sa page
//! publique, sans compte. Ses commentaires n'en font pas partie.

use std::fmt::Write as _;
use std::fs;

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::{Value, json};
use url::Url;

use super::error::{AgentErrorCode, coded_error};
use super::publication::StagedCapture;
use super::social_capture::{
    Images, acquire_images, acquisition_deadline, enrich_video_extractions, proof, success,
};
use super::youtube_capture::{PLATFORM, PROVIDER, text_extraction, watch_url};
use super::{
    AcquisitionResult, Job, Manifest, PreparedCapture, Provider, ProviderDependency,
    RemoteProvenance, SourceIdentity, has_missing_capability, now_secs, read_job,
};
use crate::web::BinaryAcquisition;

/// Le début d'un identifiant de post, qui le distingue de celui d'une vidéo.
const ID_PREFIX: &str = "Ug";
const ID_CHARS: std::ops::RangeInclusive<usize> = 20..=64;
const PAGE_DATA: &str = "ytInitialData = ";
/// Le plus grand côté demandé. Sans lui, `YouTube` donne une petite image, ou un carré
/// recadré.
const IMAGE_SIZE: &str = "=s1600";

/// Caractères invisibles que `YouTube` met autour d'une mention.
const MENTION_MARKS: [char; 2] = ['\u{202a}', '\u{202c}'];

/// Identifiant du post que désigne un chemin de `youtube.com`.
pub(super) fn id_in(segments: &[&str]) -> Option<String> {
    let (["post", id] | ["post", id, ""]) = segments else {
        return None;
    };
    let is_id = id.starts_with(ID_PREFIX)
        && ID_CHARS.contains(&id.len())
        && id
            .bytes()
            .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, b'-' | b'_'));
    is_id.then(|| (*id).to_string())
}

pub(super) fn url(id: &str) -> String {
    format!("https://www.youtube.com/post/{id}")
}

/// Ce que la Capture garde de la page. Les compteurs changent sans cesse : ils n'y sont pas.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Post {
    id: String,
    author: Option<String>,
    handle: Option<String>,
    /// Comme `AAAAMMJJ`.
    published_at: Option<String>,
    text: String,
    attachment: Option<Attachment>,
    images: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Attachment {
    Poll(Vec<String>),
    Quiz(Vec<Answer>),
    Link { title: String, url: String },
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Answer {
    text: String,
    is_correct: bool,
    explanation: Option<String>,
}

impl Post {
    fn read(html: &str, id: &str) -> Result<Self> {
        let data = page_data(html).ok_or_else(|| {
            coded_error(
                AgentErrorCode::YoutubeNotReady,
                "YouTube n'a pas donné la page de ce post. Si ça continue, mets Mnésie à jour.",
            )
        })?;
        let post = find(&data, &|name, value| {
            name == "backstagePostRenderer" && string(value, "/postId") == Some(id)
        })
        .ok_or_else(unreadable)?;
        let attached = post.get("backstageAttachment");
        let images = attached.into_iter().flat_map(images).collect::<Vec<_>>();
        let attachment = attached.and_then(Attachment::read);
        if let Some(attached) = attached.and_then(Value::as_object)
            && attachment.is_none()
            && images.is_empty()
        {
            let names = attached.keys().cloned().collect::<Vec<_>>().join(", ");
            eprintln!("pièce jointe du post YouTube {id} ignorée : {names}");
        }
        let post = Self {
            id: id.to_string(),
            author: words(post.get("authorText")),
            handle: string(post, "/authorEndpoint/browseEndpoint/canonicalBaseUrl")
                .and_then(|path| path.strip_prefix('/'))
                .filter(|path| path.starts_with('@'))
                .map(ToString::to_string),
            published_at: string(&data, "/microformat/microformatDataRenderer/publishDate")
                .and_then(compact_date),
            text: words(post.get("contentText")).unwrap_or_default(),
            attachment,
            images,
        };
        if post.caption().is_empty() && post.images.is_empty() {
            return Err(unreadable());
        }
        Ok(post)
    }

    /// Le texte du post, puis ce qui lui est joint, comme la légende d'une publication.
    fn caption(&self) -> String {
        let text = Some(self.text.clone()).filter(|text| !text.is_empty());
        let attached = self.attachment.as_ref().map(Attachment::caption);
        text.into_iter()
            .chain(attached)
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

impl Attachment {
    fn read(attached: &Value) -> Option<Self> {
        if let Some(poll) = attached.get("pollRenderer") {
            return Some(Self::Poll(
                items(poll, "choices")
                    .filter_map(|choice| words(choice.get("text")))
                    .collect(),
            ));
        }
        if let Some(quiz) = attached.get("quizRenderer") {
            return Some(Self::Quiz(
                items(quiz, "choices")
                    .filter_map(|choice| {
                        Some(Answer {
                            text: words(choice.get("text"))?,
                            is_correct: choice.get("isCorrect").and_then(Value::as_bool)
                                == Some(true),
                            explanation: words(choice.get("explanation")),
                        })
                    })
                    .collect(),
            ));
        }
        if let Some(video) = attached.get("videoRenderer") {
            return Some(Self::Link {
                title: words(video.get("title"))?,
                url: watch_url(string(video, "/videoId")?),
            });
        }
        let playlist = attached.get("playlistRenderer")?;
        Some(Self::Link {
            title: words(playlist.get("title"))?,
            url: format!(
                "https://www.youtube.com/playlist?list={}",
                string(playlist, "/playlistId")?
            ),
        })
    }

    fn caption(&self) -> String {
        match self {
            Self::Poll(choices) => choices
                .iter()
                .fold("Sondage :".to_string(), |caption, choice| {
                    format!("{caption}\n- {choice}")
                }),
            Self::Quiz(answers) => {
                let mut explanations = answers
                    .iter()
                    .filter_map(|answer| answer.explanation.as_deref())
                    .collect::<Vec<_>>();
                explanations.dedup();
                // YouTube répète souvent la même explication sous chaque réponse.
                let shared = match explanations.as_slice() {
                    [only] => Some(*only),
                    _ => None,
                };
                let mut caption = "Quiz :".to_string();
                for answer in answers {
                    let _ = write!(caption, "\n- {}", answer.text);
                    if answer.is_correct {
                        caption.push_str(" (bonne réponse)");
                    }
                    if let (None, Some(explanation)) = (shared, &answer.explanation) {
                        let _ = write!(caption, " : {explanation}");
                    }
                }
                if let Some(explanation) = shared {
                    let _ = write!(caption, "\nExplication : {explanation}");
                }
                caption
            }
            Self::Link { title, url } => format!("{title}\n{url}"),
        }
    }
}

fn page_data(html: &str) -> Option<Value> {
    let (_, data) = html.split_once(PAGE_DATA)?;
    serde_json::Deserializer::from_str(data)
        .into_iter()
        .next()?
        .ok()
}

fn find<'a>(value: &'a Value, is_wanted: &impl Fn(&str, &Value) -> bool) -> Option<&'a Value> {
    match value {
        Value::Object(object) => object.iter().find_map(|(name, value)| {
            if is_wanted(name, value) {
                Some(value)
            } else {
                find(value, is_wanted)
            }
        }),
        Value::Array(values) => values.iter().find_map(|value| find(value, is_wanted)),
        _ => None,
    }
}

fn string<'a>(value: &'a Value, pointer: &str) -> Option<&'a str> {
    value.pointer(pointer)?.as_str()
}

fn items<'a>(value: &'a Value, name: &str) -> impl Iterator<Item = &'a Value> {
    value
        .get(name)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

/// Un texte de `YouTube`, en un morceau ou en plusieurs. `None` s'il est vide.
fn words(text: Option<&Value>) -> Option<String> {
    let text = text?;
    let words = string(text, "/simpleText").map_or_else(
        || items(text, "runs").filter_map(run).collect::<String>(),
        ToString::to_string,
    );
    let words = words.trim();
    (!words.is_empty()).then(|| words.to_string())
}

/// Un morceau de texte. `YouTube` coupe l'affichage d'un long lien : son adresse est à côté.
fn run(run: &Value) -> Option<String> {
    let text = string(run, "/text")?;
    let is_cut = text.ends_with("...");
    let target = string(run, "/navigationEndpoint/urlEndpoint/url").or_else(|| {
        string(
            run,
            "/navigationEndpoint/commandMetadata/webCommandMetadata/url",
        )
    });
    let address = target
        .filter(|_| is_cut)
        .and_then(|target| {
            Url::parse("https://www.youtube.com/")
                .ok()?
                .join(target)
                .ok()
        })
        .map(|address| {
            address
                .query_pairs()
                .find(|(name, _)| address.path() == "/redirect" && name == "q")
                .map_or_else(|| address.to_string(), |(_, target)| target.into_owned())
        });
    Some(address.unwrap_or_else(|| text.replace(MENTION_MARKS, "")))
}

/// Les images du post, ou celles des choix d'un sondage, dans l'ordre de la page.
fn images(attached: &Value) -> Vec<String> {
    let choices = ["pollRenderer", "quizRenderer"]
        .into_iter()
        .filter_map(|name| attached.get(name))
        .flat_map(|attached| items(attached, "choices"));
    let several = attached
        .get("postMultiImageRenderer")
        .into_iter()
        .flat_map(|attached| items(attached, "images"))
        .filter_map(|image| image.get("backstageImageRenderer"));
    attached
        .get("backstageImageRenderer")
        .into_iter()
        .chain(several)
        .chain(choices)
        .filter_map(|image| string(image, "/image/thumbnails/0/url"))
        .filter_map(|address| address.split('=').next())
        .map(|address| format!("{address}{IMAGE_SIZE}"))
        .collect()
}

/// `2027-01-01T00:02:56-08:00` devient `20270101`, comme pour une vidéo.
fn compact_date(date: &str) -> Option<String> {
    let day = date.get(..10)?.replace('-', "");
    (day.len() == 8 && day.bytes().all(|digit| digit.is_ascii_digit())).then_some(day)
}

fn unreadable() -> anyhow::Error {
    coded_error(
        AgentErrorCode::YoutubeRefused,
        "Ce post YouTube n'a rien de lisible sans compte : il est réservé aux membres, ou d'une sorte que Mnésie ne connaît pas. Garde plutôt une capture d'écran.",
    )
}

fn page_refusal(error: &anyhow::Error) -> anyhow::Error {
    let detail = format!("{error:#}");
    if detail.contains("returned error: 404") {
        return coded_error(
            AgentErrorCode::YoutubeRefused,
            "Ce post YouTube n'existe pas ou plus.",
        );
    }
    coded_error(
        AgentErrorCode::YoutubeNotReady,
        format!(
            "Le post n'a pas pu être lu sur YouTube. Si ça continue, mets Mnésie à jour. (ERROR: {detail})"
        ),
    )
}

pub(super) fn acquire(
    job: &Job,
    id: &str,
    capture: &StagedCapture,
    source_hash: &str,
) -> Result<AcquisitionResult<PreparedCapture>> {
    let staging = capture.staging();
    for directory in ["proofs", "extractions"] {
        fs::create_dir_all(staging.join(directory))
            .with_context(|| format!("creating YouTube post {directory} directory"))?;
    }
    let url = url(id);
    let limits = &job.policy.snapshot.limits;
    let is_cancelled = || Ok(read_job(&job.id)?.state == "cancelled");
    let page = crate::web::acquire_page(
        &url,
        &staging.join("page-acquisition"),
        acquisition_deadline(job)?,
        limits.disk_byte_limit,
        limits.download_byte_limit,
        is_cancelled,
    );
    if is_cancelled()? {
        return Ok(AcquisitionResult::Cancelled);
    }
    let page = page.map_err(|error| page_refusal(&error))?;
    let html = fs::read(&page.path).context("reading the YouTube post page")?;
    let post = Post::read(&String::from_utf8_lossy(&html), id)?;

    publish(job, post, page, capture, source_hash)
}

/// Écrit les Preuves et la légende d'un post lu, puis télécharge ses images.
fn publish(
    job: &Job,
    post: Post,
    page: BinaryAcquisition,
    capture: &StagedCapture,
    source_hash: &str,
) -> Result<AcquisitionResult<PreparedCapture>> {
    let staging = capture.staging();
    let url = url(&post.id);
    let provider = Provider {
        name: PROVIDER.to_string(),
        version: "1".to_string(),
        parameters: json!({"anonymous_get": true, "page": "post"}),
        dependencies: vec![ProviderDependency {
            name: "mnesie-binary-acquirer".to_string(),
            version: "1".to_string(),
        }],
    };
    let metadata = "proofs/youtube-metadata.json";
    fs::write(
        staging.join(metadata),
        serde_json::to_vec_pretty(&post).context("serializing YouTube post proof")?,
    )
    .context("writing YouTube post proof")?;
    let metadata = proof(
        staging,
        "proof-youtube-metadata",
        metadata,
        "application/json",
        None,
    )?;
    let caption = text_extraction(
        staging,
        "extraction-caption",
        "extractions/caption.txt",
        &post.caption(),
        &metadata,
        &provider,
    )?;
    let addresses = post
        .images
        .iter()
        .enumerate()
        .map(|(rank, address)| (format!("media-{rank}"), address.as_str()));
    let byte_limit = job
        .policy
        .snapshot
        .limits
        .download_byte_limit
        .saturating_sub(page.size_bytes);
    let Some(images) = acquire_images(job, staging, &provider, addresses, byte_limit)? else {
        return Ok(AcquisitionResult::Cancelled);
    };
    let Images {
        artifacts,
        capabilities,
        media,
        is_partial,
    } = images;
    let mut manifest = Manifest {
        format_version: 1,
        capture_id: capture.capture_id().to_string(),
        capture_version: 1,
        source: SourceIdentity {
            locator: url.clone(),
            sha256: source_hash.to_string(),
        },
        policy: job.policy.clone(),
        published_at: now_secs(),
        extractions: vec![caption],
        capabilities: ["metadata", "caption"]
            .map(|name| success(name, provider.clone()))
            .into_iter()
            .chain(capabilities)
            .collect(),
        artifacts,
        discoveries: Vec::new(),
        remote_provenance: Some(RemoteProvenance {
            requested_url: url.clone(),
            final_url: url.clone(),
            mime: metadata.mime.clone(),
            sha256: metadata.sha256.clone(),
            size_bytes: metadata.size_bytes,
            redirect_chain: page.redirect_chain,
            canonical_url: Some(url),
            platform: Some(PLATFORM.to_string()),
            post_id: Some(post.id),
            author: post.author,
            account_handle: post.handle,
            published_at: post.published_at,
            media,
        }),
        proof: metadata,
    };
    // Sans vidéo, il reste à lire le texte écrit sur les images.
    if enrich_video_extractions(job, staging, &mut manifest, &[])? {
        return Ok(AcquisitionResult::Cancelled);
    }
    let is_partial = is_partial || has_missing_capability(&manifest);
    Ok(AcquisitionResult::Ready(PreparedCapture::new(
        manifest, is_partial,
    )))
}

#[cfg(test)]
#[expect(clippy::expect_used, reason = "un test doit échouer bruyamment")]
mod tests {
    use serde_json::{Value, json};

    use super::{Post, compact_date, page_refusal};
    use crate::agent::error::{AgentErrorCode, CodedError};
    use crate::agent::youtube_capture::Target;

    const ID: &str = "UgkxlhxIqTnUKILd1IqlP7G6aSiP4W-RwFia";

    fn page(post: &Value) -> String {
        let data = json!({
            "contents": [{"backstagePostThreadRenderer": {"post": {"backstagePostRenderer": post}}}],
            "microformat": {"microformatDataRenderer": {"publishDate": "2027-01-01T00:02:56.142984-08:00"}},
        });
        format!("<html><script>var ytInitialData = {data};</script></html>")
    }

    fn post(text: &Value, attachment: &Value) -> Post {
        let post = json!({
            "postId": ID,
            "authorText": {"runs": [{"text": "Doom Movies"}]},
            "authorEndpoint": {"browseEndpoint": {"canonicalBaseUrl": "/@doom-movies-01"}},
            "contentText": {"runs": text},
            "backstageAttachment": attachment,
        });
        Post::read(&page(&post), ID).expect("post")
    }

    fn code(error: &anyhow::Error) -> Option<AgentErrorCode> {
        error.downcast_ref::<CodedError>().map(|error| error.code)
    }

    #[test]
    fn every_form_of_a_post_link_gives_its_id() {
        for link in [
            "https://youtube.com/post/UgkxlhxIqTnUKILd1IqlP7G6aSiP4W-RwFia",
            "https://www.youtube.com/post/UgkxlhxIqTnUKILd1IqlP7G6aSiP4W-RwFia?si=abc",
            "http://m.youtube.com/post/UgkxlhxIqTnUKILd1IqlP7G6aSiP4W-RwFia/",
        ] {
            let target = Target::of(link).expect(link);
            assert_eq!(target, Target::Post(ID.to_string()), "{link}");
            assert_eq!(target.url(), format!("https://www.youtube.com/post/{ID}"));
        }
        let of_length = |length: usize| {
            Target::of(&format!(
                "https://www.youtube.com/post/Ug{}",
                "x".repeat(length.saturating_sub(2))
            ))
        };
        for (length, is_post) in [(19, false), (20, true), (64, true), (65, false)] {
            assert_eq!(of_length(length).is_some(), is_post, "{length}");
        }
        for link in [
            "https://www.youtube.com/@doom-movies-01/posts",
            "https://www.youtube.com/post/",
            "https://www.youtube.com/post/abcdefghijklmnopqrstuvwxyz",
            "https://www.youtube.com/post/Ugkxlhx%20qTnUKILd1IqlP7G6a",
            "https://youtu.be/post/UgkxlhxIqTnUKILd1IqlP7G6aSiP4W-RwFia",
            "https://notyoutube.com/post/UgkxlhxIqTnUKILd1IqlP7G6aSiP4W-RwFia",
        ] {
            assert_eq!(Target::of(link), None, "{link}");
        }
    }

    #[test]
    fn a_post_keeps_its_author_its_date_and_its_whole_images() {
        let image = |name: &str| {
            json!({"backstageImageRenderer": {"image": {"thumbnails": [
                {"url": format!("https://yt3.ggpht.com/{name}=s288-c-fcrop64=1,0000-rw-nd-v1")},
                {"url": format!("https://yt3.ggpht.com/{name}=s2160-c-fcrop64=1,0000-rw-nd-v1")},
            ]}}})
        };
        let text = json!([{"text": "Quelle fin ?\n\n"}, {"text": "#FightClub"}]);
        let several = post(
            &text,
            &json!({"postMultiImageRenderer": {"images": [image("a-_1"), image("b")]}}),
        );
        assert_eq!(several.author.as_deref(), Some("Doom Movies"));
        assert_eq!(several.handle.as_deref(), Some("@doom-movies-01"));
        assert_eq!(several.published_at.as_deref(), Some("20270101"));
        assert_eq!(several.caption(), "Quelle fin ?\n\n#FightClub");
        assert_eq!(
            several.images,
            [
                "https://yt3.ggpht.com/a-_1=s1600",
                "https://yt3.ggpht.com/b=s1600"
            ]
        );
        assert_eq!(
            post(&text, &image("seule")).images,
            ["https://yt3.ggpht.com/seule=s1600"]
        );
        assert_eq!(post(&text, &Value::Null).images, Vec::<String>::new());
    }

    #[test]
    fn what_is_attached_is_written_after_the_text() {
        let caption = |attachment: &Value| post(&json!([{"text": "Ton avis ?"}]), attachment);
        let poll = caption(&json!({"pollRenderer": {"choices": [
            {"text": {"runs": [{"text": "Sphinx"}]},
             "image": {"thumbnails": [{"url": "https://yt3.ggpht.com/s=s2000-c-rw"}]}},
            {"text": {"runs": [{"text": "Hydre"}]}},
        ]}}));
        assert_eq!(poll.caption(), "Ton avis ?\n\nSondage :\n- Sphinx\n- Hydre");
        assert_eq!(poll.images, ["https://yt3.ggpht.com/s=s1600"]);
        let quiz = |hydrogen: &str, helium: &str| {
            let answer = |text: &str, is_correct: bool, explanation: &str| {
                json!({"text": {"runs": [{"text": text}]}, "isCorrect": is_correct,
                       "explanation": {"runs": [{"text": explanation}]}})
            };
            let choices = [
                answer("Hydrogène", false, hydrogen),
                answer("Hélium", true, helium),
            ];
            caption(&json!({"quizRenderer": {"choices": choices}})).caption()
        };
        assert_eq!(
            quiz("Il gèle.", "Il ne gèle pas."),
            "Ton avis ?\n\nQuiz :\n- Hydrogène : Il gèle.\n- Hélium (bonne réponse) : Il ne gèle pas."
        );
        assert_eq!(
            quiz("Même texte.", "Même texte."),
            "Ton avis ?\n\nQuiz :\n- Hydrogène\n- Hélium (bonne réponse)\nExplication : Même texte."
        );
        let video = caption(&json!({"videoRenderer": {
            "videoId": "ALWp-RMMP5k", "title": {"runs": [{"text": "Pandora"}]},
        }}));
        assert_eq!(
            video.caption(),
            "Ton avis ?\n\nPandora\nhttps://www.youtube.com/watch?v=ALWp-RMMP5k"
        );
        let playlist = caption(&json!({"playlistRenderer": {
            "playlistId": "PLUFqSoVs7Hmg", "title": {"simpleText": "All things"},
        }}));
        assert_eq!(
            playlist.caption(),
            "Ton avis ?\n\nAll things\nhttps://www.youtube.com/playlist?list=PLUFqSoVs7Hmg"
        );
    }

    #[test]
    fn an_unknown_attachment_or_date_leaves_the_rest_of_the_post() {
        for attachment in [
            json!({"newRenderer": {}}),
            json!({"videoRenderer": {"title": {"simpleText": "Vidéo indisponible"}}}),
            json!({"backstageImageRenderer": {"image": {}}}),
        ] {
            let post = post(&json!([{"text": "Ton avis ?"}]), &attachment);
            assert_eq!(post.caption(), "Ton avis ?", "{attachment}");
        }
        for date in ["", "2027-01", "il y a 18 heures", "2027/01/01"] {
            assert_eq!(compact_date(date), None, "{date}");
        }
    }

    #[test]
    fn a_shortened_link_is_written_in_full() {
        let text = json!([
            {"text": "Attends... "},
            {"text": "https://www.kickstarter.com/projects/...", "navigationEndpoint": {"urlEndpoint": {
                "url": "https://www.youtube.com/redirect?event=backstage_event&q=https%3A%2F%2Fwww.kickstarter.com%2Fprojects%2Fted-ed%3Fref%3D2"}}},
            {"text": " "},
            {"text": "https://www.youtube.com/watch?v=KfODG...", "navigationEndpoint": {
                "commandMetadata": {"webCommandMetadata": {"url": "/watch?v=KfODG5REyss"}}}},
            {"text": " avec "},
            {"text": "\u{202a}@InGeniusOfficial\u{202c}", "navigationEndpoint": {
                "commandMetadata": {"webCommandMetadata": {"url": "/channel/UC1"}}}},
        ]);
        assert_eq!(
            post(&text, &Value::Null).caption(),
            "Attends... https://www.kickstarter.com/projects/ted-ed?ref=2 \
             https://www.youtube.com/watch?v=KfODG5REyss avec @InGeniusOfficial"
        );
    }

    #[test]
    fn an_unreadable_post_says_if_trying_again_can_help() {
        let other = page(&json!({"postId": "UgkxAutreAutreAutreAutre"}));
        let error = Post::read(&other, ID).expect_err("un autre post");
        assert_eq!(code(&error), Some(AgentErrorCode::YoutubeRefused));
        let attached = json!({"postId": ID, "backstageAttachment": {"newRenderer": {}}});
        let error = Post::read(&page(&attached), ID).expect_err("un post vide");
        assert_eq!(code(&error), Some(AgentErrorCode::YoutubeRefused));
        for html in ["<html></html>", "ytInitialData = {\"contents\":"] {
            let error = Post::read(html, ID).expect_err(html);
            assert_eq!(code(&error), Some(AgentErrorCode::YoutubeNotReady));
        }
        for (detail, expected) in [
            (
                "curl: (22) The requested URL returned error: 404",
                AgentErrorCode::YoutubeRefused,
            ),
            (
                "curl: (22) The requested URL returned error: 429",
                AgentErrorCode::YoutubeNotReady,
            ),
        ] {
            let refusal = page_refusal(&anyhow::anyhow!("{detail}"));
            assert_eq!(code(&refusal), Some(expected), "{detail}");
        }
    }
}
