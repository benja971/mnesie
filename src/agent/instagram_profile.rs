//! Profil Instagram : sa bio et ses derniers posts, lus sur sa page publique, sans
//! compte. Un post n'y a que sa légende et sa couverture. Le garder est un Envoi.

use std::fs;

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::{Value, json};
use url::Url;

use super::error::{AgentErrorCode, coded_error};
use super::social_capture::{acquisition_deadline, extension, proof, success};
use super::{
    AcquisitionResult, Extraction, Job, Locator, Manifest, PreparedCapture, Provider,
    ProviderDependency, RemoteMediaProvenance, RemoteProvenance, SourceIdentity, now_secs,
    read_job, sha256_file,
};

/// Identifiant de l'image du compte, qui sert de miniature.
const PICTURE: &str = "profile-picture";
pub(super) const MAX_POSTS: usize = 12;
const MAX_USERNAME_CHARS: usize = 30;
/// La légende entière reste dans la Preuve. Ici, le début suffit à dire le sujet.
const MAX_EXCERPT_CHARS: usize = 500;
/// Chemins d'Instagram qui ne sont pas des comptes.
const RESERVED: &[&str] = &[
    "about",
    "accounts",
    "api",
    "challenge",
    "developer",
    "direct",
    "directory",
    "explore",
    "legal",
    "login",
    "p",
    "popular",
    "press",
    "privacy",
    "reel",
    "reels",
    "share",
    "stories",
    "terms",
    "tv",
    "web",
];
const ERROR_PAGE: &str = "PolarisErrorRoute";
/// Un `pk` commence par une date en millisecondes, comptée depuis cette époque.
const PK_EPOCH_MILLIS: u64 = 1_314_220_021_721;
const PK_DATE_SHIFT: u32 = 23;

/// Le compte que désigne le chemin d'une adresse d'Instagram, en minuscules.
pub(super) fn username(segments: &[&str]) -> Option<String> {
    let ([name] | [name, "" | "reels" | "tagged"] | [name, "reels" | "tagged", ""]) = segments
    else {
        return None;
    };
    let name = name.to_ascii_lowercase();
    let is_valid = (1..=MAX_USERNAME_CHARS).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_'));
    (is_valid && !RESERVED.contains(&name.as_str())).then_some(name)
}

pub(super) fn url(username: &str) -> String {
    format!("https://www.instagram.com/{username}/")
}

/// Le compte d'une adresse déjà mise en forme par [`url`].
pub(super) fn username_of(address: &str) -> Option<String> {
    let address = Url::parse(address).ok()?;
    username(&address.path_segments()?.collect::<Vec<_>>())
}

/// Identifiant de publication d'un profil. `@` n'existe pas dans celui d'un post.
pub(super) fn post_id(username: &str) -> String {
    format!("@{username}")
}

pub(super) fn is_profile(manifest: &Manifest) -> bool {
    manifest.remote_provenance.as_ref().is_some_and(|remote| {
        remote.platform.as_deref() == Some("instagram")
            && remote
                .post_id
                .as_deref()
                .is_some_and(|id| id.starts_with('@'))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum PostKind {
    Reel,
    Carousel,
    Image,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Post {
    pub(super) code: String,
    pub(super) kind: PostKind,
    pub(super) caption: String,
    /// En secondes Unix. Date de l'envoi du média, à quelques minutes de la publication.
    pub(super) published_at: Option<u64>,
    cover_url: Option<String>,
}

impl Post {
    pub(super) fn url(&self) -> String {
        let kind = match self.kind {
            PostKind::Reel => "reel",
            PostKind::Carousel | PostKind::Image => "p",
        };
        format!("https://www.instagram.com/{kind}/{}/", self.code)
    }

    fn read(node: &Value) -> Option<Self> {
        let code = text(node, "/code")?;
        let is_valid = code
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        is_valid.then(|| Self {
            code: code.to_string(),
            kind: match node.get("media_type").and_then(Value::as_u64) {
                Some(2) => PostKind::Reel,
                Some(8) => PostKind::Carousel,
                _ => PostKind::Image,
            },
            caption: text(node, "/caption/text").unwrap_or_default().to_string(),
            published_at: text(node, "/pk")
                .and_then(|pk| pk.parse::<u64>().ok())
                .and_then(|pk| (pk >> PK_DATE_SHIFT).checked_add(PK_EPOCH_MILLIS))
                .map(|millis| millis / 1_000),
            cover_url: text(node, "/display_uri").map(ToString::to_string),
        })
    }
}

/// Nom de l'image de couverture d'un post, d'après son rang.
pub(super) fn cover_id(rank: usize) -> String {
    format!("media-{rank}")
}

/// Les derniers posts d'une Preuve de profil, dans l'ordre de la page.
pub(super) fn posts(proof: &Value) -> Vec<Post> {
    proof
        .pointer("/timeline/edges")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|edge| Post::read(edge.get("node")?))
        .take(MAX_POSTS)
        .collect()
}

fn text<'a>(value: &'a Value, pointer: &str) -> Option<&'a str> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
}

/// Extrait la Preuve de la page : `{"profile": …, "timeline": …}`. Instagram répond 200 même
/// quand il refuse : seul le contenu dit si le profil est là.
fn read_page(html: &str, username: &str) -> Result<Value> {
    let mut found = Vec::new();
    for script in html.split("<script").skip(1) {
        let Some((attributes, rest)) = script.split_once('>') else {
            continue;
        };
        let Some((content, _)) = rest.split_once("</script>") else {
            continue;
        };
        if attributes.contains("application/json")
            && content.contains("xig_user_by_username")
            && let Ok(content) = serde_json::from_str::<Value>(content)
        {
            collect_users(&content, &mut found);
        }
    }
    let profile = found.iter().find(|user| {
        user.get("biography").is_some()
            && text(user, "/username").is_some_and(|name| name.eq_ignore_ascii_case(username))
    });
    let Some(profile) = profile else {
        let message = if html.contains(ERROR_PAGE) {
            "Le profil est introuvable, ou Instagram a refusé sa lecture."
        } else {
            "Le profil n'a pas pu être lu sur la page d'Instagram."
        };
        return Err(coded_error(AgentErrorCode::ProfileUnavailable, message));
    };
    if profile.get("is_private").and_then(Value::as_bool) == Some(true) {
        return Err(coded_error(
            AgentErrorCode::ProfilePrivate,
            "Ce compte est privé : Scriptor ne lit que les profils publics.",
        ));
    }
    let timeline = found
        .iter()
        .find_map(|user| user.get("polaris_ordered_timeline_connection"))
        .filter(|timeline| timeline.get("edges").is_some_and(Value::is_array))
        .ok_or_else(|| {
            coded_error(
                AgentErrorCode::ProfileUnavailable,
                "Les derniers posts de ce profil manquent sur la page d'Instagram.",
            )
        })?;
    Ok(json!({"profile": profile, "timeline": timeline}))
}

fn collect_users(value: &Value, found: &mut Vec<Value>) {
    match value {
        Value::Object(object) => {
            if let Some(user) = object
                .get("xig_user_by_username")
                .filter(|user| user.is_object())
            {
                found.push(user.clone());
            }
            object
                .values()
                .for_each(|value| collect_users(value, found));
        }
        Value::Array(values) => values.iter().for_each(|value| collect_users(value, found)),
        _ => {}
    }
}

/// Nom, bio et liens du compte : la première ligne sert de titre à la Fiche locale.
fn presentation(profile: &Value, username: &str) -> String {
    let links = profile
        .get("bio_links")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|link| text(link, "/url"))
        .collect::<Vec<_>>()
        .join("\n");
    [
        text(profile, "/full_name").unwrap_or(username),
        text(profile, "/biography").unwrap_or_default(),
        &links,
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("\n\n")
}

/// Le début de chaque légende, un paragraphe par post.
fn excerpts(posts: &[Post]) -> String {
    posts
        .iter()
        .map(|post| {
            post.caption
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|caption| !caption.is_empty())
        .map(|caption| caption.chars().take(MAX_EXCERPT_CHARS).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[allow(clippy::too_many_lines)]
pub(super) fn acquire(
    job: &Job,
    address: &str,
    username: &str,
    capture: &super::publication::StagedCapture,
    source_hash: &str,
) -> Result<AcquisitionResult<PreparedCapture>> {
    let staging = capture.staging();
    for directory in ["proofs", "extractions"] {
        fs::create_dir_all(staging.join(directory))
            .with_context(|| format!("creating Instagram profile {directory} directory"))?;
    }
    let limits = &job.policy.snapshot.limits;
    let deadline = acquisition_deadline(job)?;
    let is_cancelled = || Ok(read_job(&job.id)?.state == "cancelled");
    let page = crate::web::acquire_page(
        address,
        &staging.join("page-acquisition"),
        deadline,
        limits.disk_byte_limit,
        limits.download_byte_limit,
        is_cancelled,
    )
    .context("reading the Instagram profile page")?;
    let html = fs::read(&page.path).context("reading the Instagram profile page")?;
    let metadata = read_page(&String::from_utf8_lossy(&html), username)?;
    let posts = posts(&metadata);
    let provider = Provider {
        name: "instagram-provider".to_string(),
        version: "1".to_string(),
        parameters: json!({"anonymous_get": true, "page": "profile", "max_posts": MAX_POSTS}),
        dependencies: vec![ProviderDependency {
            name: "scriptor-binary-acquirer".to_string(),
            version: "1".to_string(),
        }],
    };
    let metadata_relative = "proofs/instagram-metadata.json";
    fs::write(
        staging.join(metadata_relative),
        serde_json::to_vec_pretty(&metadata).context("serializing Instagram profile proof")?,
    )
    .context("writing Instagram profile proof")?;
    let metadata_proof = proof(
        staging,
        "proof-instagram-metadata",
        metadata_relative,
        "application/json",
        None,
    )?;
    let profile = metadata.get("profile").unwrap_or(&Value::Null);
    let extraction = |id: &str, name: &str, content: &str| -> Result<Extraction> {
        let relative = format!("extractions/{name}.txt");
        let path = staging.join(&relative);
        fs::write(&path, content).with_context(|| format!("writing Instagram profile {name}"))?;
        Ok(Extraction {
            artifact_id: id.to_string(),
            path: relative,
            mime: "text/plain".to_string(),
            sha256: sha256_file(&path)?,
            size_bytes: fs::metadata(&path)
                .with_context(|| format!("reading Instagram profile {name} metadata"))?
                .len(),
            locator: Some(Locator::Url {
                value: address.to_string(),
            }),
            locator_provider: None,
            provider: provider.clone(),
            proof_artifact_id: metadata_proof.artifact_id.clone(),
            created_at: now_secs(),
        })
    };
    let mut extractions = vec![extraction(
        "extraction-caption",
        "caption",
        &presentation(profile, username),
    )?];
    let subjects = excerpts(&posts);
    if !subjects.is_empty() {
        extractions.push(extraction(
            crate::profile_derive::POSTS,
            "posts",
            &subjects,
        )?);
    }

    let picture = text(profile, "/profile_pic_url").map(|url| (PICTURE.to_string(), url));
    let covers = posts
        .iter()
        .enumerate()
        .filter_map(|(rank, post)| Some((cover_id(rank), post.cover_url.as_deref()?)));
    let mut capabilities = vec![
        success("metadata", provider.clone()),
        success("caption", provider.clone()),
    ];
    let mut artifacts = Vec::new();
    let mut media = Vec::new();
    let mut partial = false;
    let mut remaining = limits.download_byte_limit.saturating_sub(page.size_bytes);
    for (order, (id, image)) in (0..).zip(picture.into_iter().chain(covers)) {
        let acquired = crate::web::acquire_binary(
            image,
            &staging.join(format!("{id}-acquisition")),
            deadline,
            limits.disk_byte_limit,
            remaining,
            is_cancelled,
        );
        if is_cancelled()? {
            return Ok(AcquisitionResult::Cancelled);
        }
        let acquired = match acquired {
            Ok(acquired) if acquired.mime.starts_with("image/") => acquired,
            other => {
                partial = true;
                let error = other.map_or_else(
                    |error| error,
                    |found| anyhow::anyhow!("expected an image, received {}", found.mime),
                );
                capabilities.push(super::failed_capability(&id, provider.clone(), &error));
                continue;
            }
        };
        remaining = remaining.saturating_sub(acquired.size_bytes);
        let relative = format!("proofs/{id}.{}", extension(&acquired.mime));
        fs::copy(&acquired.path, staging.join(&relative))
            .context("materializing Instagram profile image")?;
        artifacts.push(proof(staging, &id, &relative, &acquired.mime, Some(order))?);
        capabilities.push(success(&id, provider.clone()));
        media.push(RemoteMediaProvenance {
            order,
            requested_url: acquired.requested_url,
            final_url: acquired.final_url,
            mime: acquired.mime,
            sha256: acquired.sha256,
            size_bytes: acquired.size_bytes,
            redirect_chain: acquired.redirect_chain,
        });
    }
    let manifest = Manifest {
        format_version: 1,
        capture_id: capture.capture_id().to_string(),
        capture_version: 1,
        source: SourceIdentity {
            locator: address.to_string(),
            sha256: source_hash.to_string(),
        },
        policy: job.policy.clone(),
        published_at: now_secs(),
        proof: metadata_proof.clone(),
        extractions,
        capabilities,
        artifacts,
        discoveries: Vec::new(),
        remote_provenance: Some(RemoteProvenance {
            requested_url: address.to_string(),
            final_url: page.final_url,
            mime: "application/json".to_string(),
            sha256: metadata_proof.sha256,
            size_bytes: metadata_proof.size_bytes,
            redirect_chain: page.redirect_chain,
            canonical_url: Some(address.to_string()),
            platform: Some("instagram".to_string()),
            post_id: Some(post_id(username)),
            author: Some(text(profile, "/full_name").unwrap_or(username).to_string()),
            account_handle: Some(username.to_string()),
            published_at: None,
            media,
        }),
    };
    Ok(AcquisitionResult::Ready(PreparedCapture::new(
        manifest, partial,
    )))
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "un test doit échouer bruyamment")]
mod tests {
    use serde_json::{Value, json};

    use super::{MAX_POSTS, PostKind, posts, presentation, read_page, username_of};
    use crate::agent::error::CodedError;

    fn page(blocks: &[Value]) -> String {
        let scripts = blocks
            .iter()
            .map(|data| {
                let block = json!({"require": [["a", "b", null, [{"__bbox": {"result": {"data": data}}}]]]});
                format!("<script type=\"application/json\" data-sjs>{block}</script>")
            })
            .collect::<Vec<_>>()
            .concat();
        format!("<html><script>var a = 1 > 0;</script>{scripts}</html>")
    }

    fn user(is_private: bool) -> Value {
        json!({"xig_user_by_username": {
            "username": "Kopp", "full_name": "Kopp | Webdesigner", "biography": "Designer\n& développeur",
            "bio_links": [{"url": "https://example.com/"}], "is_private": is_private,
        }})
    }

    fn timeline(nodes: &[Value]) -> Value {
        let edges = nodes
            .iter()
            .map(|node| json!({"node": node}))
            .collect::<Vec<_>>();
        json!({"xig_user_by_username": {"polaris_ordered_timeline_connection": {"edges": edges}}})
    }

    #[test]
    fn a_profile_link_is_told_apart_from_other_instagram_pages() {
        for link in [
            "https://www.instagram.com/kopp?cnvx=abc",
            "https://www.instagram.com/Kopp/",
            "https://www.instagram.com/kopp/reels/",
        ] {
            assert_eq!(username_of(link).as_deref(), Some("kopp"), "{link}");
        }
        let longest = "a".repeat(30);
        assert!(username_of(&super::url(&longest)).is_some());
        for link in [
            "https://www.instagram.com/",
            "https://www.instagram.com/explore/",
            "https://www.instagram.com/reels/",
            "https://www.instagram.com/kopp/p/abc/",
            "https://www.instagram.com/a%20b/",
            &super::url(&format!("{longest}a")),
        ] {
            assert_eq!(username_of(link), None, "{link}");
        }
    }

    #[test]
    fn a_page_gives_the_presentation_and_the_latest_posts() {
        let video = json!({
            "pk": "4061696615431583871", "code": "DheC41MNLh_", "media_type": 2,
            "caption": {"text": "Un menu animé"}, "display_uri": "https://cdn.example/a.jpg",
        });
        let carousel = json!({"pk": "x", "code": "Dhd7EY2CtKg", "media_type": 8, "caption": null});
        let unsafe_code = json!({"code": "../../kopp", "media_type": 1});
        let proof = read_page(
            &page(&[user(false), timeline(&[video, carousel, unsafe_code])]),
            "kopp",
        )
        .unwrap();
        assert_eq!(
            presentation(proof.get("profile").unwrap(), "kopp"),
            "Kopp | Webdesigner\n\nDesigner\n& développeur\n\nhttps://example.com/"
        );
        let [reel, album] = posts(&proof).try_into().unwrap();
        assert_eq!(reel.kind, PostKind::Reel);
        assert_eq!(reel.url(), "https://www.instagram.com/reel/DheC41MNLh_/");
        assert_eq!(reel.caption, "Un menu animé");
        assert_eq!(reel.published_at, Some(1_798_411_989));
        assert_eq!(album.url(), "https://www.instagram.com/p/Dhd7EY2CtKg/");
        assert_eq!((album.caption.as_str(), album.published_at), ("", None));
    }

    #[test]
    fn only_the_latest_posts_are_kept() {
        let count = |length: usize| {
            let edges = (0..length)
                .map(|rank| json!({"node": {"code": format!("post{rank}")}}))
                .collect::<Vec<_>>();
            posts(&json!({"timeline": {"edges": edges}})).len()
        };
        for (length, expected) in [(0, 0), (MAX_POSTS, MAX_POSTS), (MAX_POSTS + 1, MAX_POSTS)] {
            assert_eq!(count(length), expected);
        }
    }

    #[test]
    fn an_unreadable_page_says_why() {
        let error_page = "<html>comet.igweb.PolarisErrorRoute</html>".to_string();
        for (html, code) in [
            (error_page, "instagram_profile_unavailable"),
            (page(&[]), "instagram_profile_unavailable"),
            (page(&[user(false)]), "instagram_profile_unavailable"),
            (page(&[user(true)]), "instagram_profile_private"),
        ] {
            let error = read_page(&html, "kopp").unwrap_err();
            assert_eq!(
                error.downcast_ref::<CodedError>().unwrap().code.as_str(),
                code
            );
        }
        // La page d'un autre compte n'est pas celle demandée.
        assert!(read_page(&page(&[user(false), timeline(&[])]), "autre").is_err());
        assert!(read_page(&page(&[user(false), timeline(&[])]), "kopp").is_ok());
    }
}
