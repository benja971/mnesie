//! Capture d'un lien `YouTube`. Un post est dans [`youtube_post`]. Une vidéo
//! donne ses métadonnées, son image et ses paroles.
//!
//! Les paroles viennent des sous-titres dans la langue d'origine. Sans eux, la
//! transcription locale prend le relais, comme pour toute autre vidéo.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use super::error::{AgentErrorCode, coded_error};
use super::publication::StagedCapture;
use super::social_capture::{enrich_video_extractions, proof, success};
use super::{
    AcquisitionResult, Extraction, Job, Locator, Manifest, PreparedCapture, Proof, Provider,
    ProviderDependency, RemoteMediaProvenance, RemoteProvenance, SourceIdentity, now_secs,
    read_job, sha256_file, youtube_post,
};
use crate::confine::Network;
use crate::resource::ResourceBudget;

pub(super) const PROVIDER: &str = "youtube-provider";
pub(super) const PLATFORM: &str = "youtube";
const ID_CHARS: usize = 11;
/// Au-delà, les paroles dépassent ce que le modèle lit en une fois.
const MAX_SECS: f64 = 3.0 * 3_600.0;
/// Transcrire plus long sur le PC épuiserait la durée accordée à une Capture.
const MAX_SILENT_SECS: f64 = 40.0 * 60.0;
/// Un repère de temps dans les paroles toutes les 20 secondes.
const PARAGRAPH_MS: u64 = 20_000;
const VIDEO: &str = "proofs/media-0.mp4";
const TRANSCRIPTION: &str = "extractions/media-0/transcription.txt";

/// Ce que désigne un lien `YouTube`.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Target {
    Video(String),
    Post(String),
}

impl Target {
    /// `None` pour une chaîne, une playlist ou un autre site.
    pub(super) fn of(link: &str) -> Option<Self> {
        let url = web_url(link)?;
        video_id(&url).map(Self::Video).or_else(|| {
            let segments = url.path_segments()?.collect::<Vec<_>>();
            is_youtube(url.host_str()?)
                .then(|| youtube_post::id_in(&segments))?
                .map(Self::Post)
        })
    }

    /// Adresse unique, quelle que soit la forme du lien partagé.
    pub(super) fn url(&self) -> String {
        match self {
            Self::Video(id) => watch_url(id),
            Self::Post(id) => youtube_post::url(id),
        }
    }

    pub(super) fn into_id(self) -> String {
        match self {
            Self::Video(id) | Self::Post(id) => id,
        }
    }
}

fn web_url(link: &str) -> Option<Url> {
    Url::parse(link)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
}

fn is_youtube(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    host == "youtube.com" || host.ends_with(".youtube.com")
}

fn video_id(url: &Url) -> Option<String> {
    let host = url.host_str()?.trim_end_matches('.');
    let mut segments = url.path_segments()?;
    let id = if matches!(host, "youtu.be" | "www.youtu.be") {
        segments.next()?.to_string()
    } else if is_youtube(host) {
        match segments.next()? {
            "watch" => url.query_pairs().find(|(name, _)| name == "v")?.1.into(),
            "shorts" | "live" | "embed" => segments.next()?.to_string(),
            _ => return None,
        }
    } else {
        return None;
    };
    let is_id = id.len() == ID_CHARS
        && id
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'));
    is_id.then_some(id)
}

pub(super) fn watch_url(id: &str) -> String {
    format!("https://www.youtube.com/watch?v={id}")
}

/// Ce que `yt-dlp` dit d'une vidéo. Le reste de sa réponse porte l'adresse IP du PC.
#[derive(Debug, Default, Deserialize, Serialize)]
struct Video {
    id: String,
    title: Option<String>,
    description: Option<String>,
    channel: Option<String>,
    uploader_id: Option<String>,
    upload_date: Option<String>,
    duration: Option<f64>,
    language: Option<String>,
    chapters: Option<Vec<Chapter>>,
    live_status: Option<String>,
    #[serde(default, skip_serializing)]
    subtitles: Option<BTreeMap<String, Value>>,
    #[serde(default, skip_serializing)]
    automatic_captions: Option<BTreeMap<String, Value>>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Chapter {
    title: Option<String>,
    start_time: Option<f64>,
}

#[derive(Debug, PartialEq, Eq)]
enum Subtitles {
    /// Écrits par une personne.
    Written(String),
    /// Reconnus par `YouTube`.
    Recognized(String),
}

impl Video {
    /// Titre, chapitres et description, comme la légende d'un post.
    fn caption(&self) -> String {
        let description = self.description.as_deref().unwrap_or_default().trim();
        let chapters = self.chapters.as_deref().unwrap_or_default();
        let is_listed = chapters
            .iter()
            .filter_map(|chapter| chapter.title.as_deref())
            .all(|title| description.contains(title));
        let mut caption = self.title.as_deref().unwrap_or_default().trim().to_string();
        if !is_listed {
            caption.push_str("\n\nChapitres :");
            for chapter in chapters {
                if let (Some(title), Some(start)) = (&chapter.title, chapter.start_time) {
                    let _ = write!(caption, "\n{} {title}", clock(start));
                }
            }
        }
        if !description.is_empty() {
            caption.push_str("\n\n");
            caption.push_str(description);
        }
        caption
    }

    /// Les sous-titres de la langue parlée. Une vidéo doublée en a plusieurs, et
    /// `YouTube` propose aussi des traductions automatiques, moins fidèles. Les
    /// sous-titres écrits d'abord, puis ceux à essayer si `YouTube` ne les donne pas.
    fn spoken_subtitles(&self) -> Vec<Subtitles> {
        let base = |language: &str| language.split('-').next().map(str::to_lowercase);
        let recognized = self.automatic_captions.as_ref();
        let originals = recognized
            .into_iter()
            .flat_map(BTreeMap::keys)
            .filter(|key| key.ends_with("-orig"))
            .collect::<Vec<_>>();
        let Some(language) = self
            .language
            .as_deref()
            .or_else(|| match originals.as_slice() {
                [only] => only.strip_suffix("-orig"),
                _ => None,
            })
        else {
            return Vec::new();
        };
        let same = |key: &&String| base(key) == base(language);
        let written = self.subtitles.as_ref().and_then(|tracks| {
            tracks
                .get_key_value(language)
                .map(|(key, _)| key)
                .or_else(|| tracks.keys().find(same))
        });
        let recognized = originals
            .into_iter()
            .find(same)
            .or_else(|| recognized?.get_key_value(language).map(|(key, _)| key));
        written
            .map(|key| Subtitles::Written(key.clone()))
            .into_iter()
            .chain(recognized.map(|key| Subtitles::Recognized(key.clone())))
            .collect()
    }

    fn check(&self) -> Result<()> {
        if matches!(
            self.live_status.as_deref(),
            Some("is_live" | "is_upcoming" | "post_live")
        ) {
            return Err(coded_error(
                AgentErrorCode::YoutubeNotReady,
                "Ce direct n'est pas encore disponible en entier. Repartage-le une fois terminé.",
            ));
        }
        let secs = self.duration.unwrap_or_default();
        if secs > MAX_SECS {
            return Err(coded_error(
                AgentErrorCode::YoutubeRefused,
                "Cette vidéo dure plus de 3 heures : elle est trop longue pour Mnésie.",
            ));
        }
        Ok(())
    }
}

fn clock(secs: f64) -> String {
    let minutes = (secs / 60.0).floor();
    format!("{minutes:.0}:{:02.0}", minutes.mul_add(-60.0, secs).floor())
}

#[derive(Deserialize)]
struct Track {
    #[serde(default)]
    events: Vec<Event>,
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "tStartMs", default)]
    start_ms: u64,
    #[serde(default)]
    segs: Vec<Segment>,
}

#[derive(Deserialize)]
struct Segment {
    #[serde(default)]
    utf8: String,
}

/// Les paroles d'un fichier `json3`, un paragraphe par repère de temps. `None` si
/// personne ne parle.
fn speech(track: &[u8]) -> Result<Option<String>> {
    let track: Track = serde_json::from_slice(track).context("parsing YouTube subtitles")?;
    let mut paragraphs: Vec<(u64, Vec<String>)> = Vec::new();
    for event in track.events {
        let text = event
            .segs
            .iter()
            .map(|segment| segment.utf8.as_str())
            .collect::<String>();
        let text = text.trim();
        // « [Musique] » décrit un son.
        if text.is_empty() || text.starts_with('[') && text.ends_with(']') {
            continue;
        }
        let words = text.split_whitespace().map(str::to_string);
        match paragraphs.last_mut() {
            Some((start, paragraph)) if event.start_ms.saturating_sub(*start) < PARAGRAPH_MS => {
                paragraph.extend(words);
            }
            _ => paragraphs.push((event.start_ms, words.collect())),
        }
    }
    let lines = paragraphs
        .into_iter()
        .map(|(start, words)| {
            let secs = start.checked_div(1_000).unwrap_or_default();
            let (minutes, seconds) = (secs.div_euclid(60), secs.rem_euclid(60));
            format!("[{minutes}:{seconds:02}] {}", words.join(" "))
        })
        .collect::<Vec<_>>();
    Ok((!lines.is_empty()).then(|| lines.join("\n")))
}

fn yt_dlp() -> Command {
    let mut command = Command::new("yt-dlp");
    // Il faut un moteur JavaScript pour YouTube : Deno dans le paquet Nix, Node dans
    // l'AppImage, qui l'embarque déjà.
    command.args([
        "--ignore-config",
        "--no-playlist",
        "--no-progress",
        "--js-runtimes",
        "deno",
        "--js-runtimes",
        "node",
    ]);
    command
}

/// La raison d'un refus, en clair. `detail` est ce que `yt-dlp` a écrit.
fn refusal(detail: &str) -> anyhow::Error {
    let says = |hints: &[&str]| hints.iter().any(|hint| detail.contains(hint));
    let last = detail
        .lines()
        .rfind(|line| line.starts_with("ERROR:"))
        .or_else(|| detail.lines().next_back())
        .unwrap_or("yt-dlp n'a rien dit")
        .trim();
    if says(&["not a bot", "HTTP Error 429"]) {
        coded_error(
            AgentErrorCode::YoutubeNotReady,
            "YouTube refuse de répondre pour l'instant, sans doute après trop de demandes.",
        )
    } else if says(&["confirm your age", "members-only", "Join this channel"]) {
        coded_error(
            AgentErrorCode::YoutubeRefused,
            "YouTube réserve cette vidéo aux personnes connectées.",
        )
    } else if says(&["live event will begin", "Premieres in"]) {
        coded_error(
            AgentErrorCode::YoutubeNotReady,
            "Cette vidéo n'a pas encore commencé. Repartage-la une fois terminée.",
        )
    } else if says(&[
        "Private video",
        "Video unavailable",
        "video is unavailable",
        "available in your country",
        "has been removed",
    ]) {
        coded_error(
            AgentErrorCode::YoutubeRefused,
            "Cette vidéo est privée, supprimée ou bloquée dans ton pays.",
        )
    } else if says(&["ffmpeg is not installed", "ffmpeg not found"]) {
        coded_error(
            AgentErrorCode::YoutubeNotReady,
            "`ffmpeg` est introuvable, et il réunit l'image et le son de cette vidéo. Mets Mnésie \
             à jour, ou installe `ffmpeg`, puis réessaie.",
        )
    } else {
        coded_error(
            AgentErrorCode::YoutubeNotReady,
            format!(
                "La vidéo n'a pas pu être lue sur YouTube. Si ça continue, mets Mnésie à jour. ({last})"
            ),
        )
    }
}

fn succeeded(output: &Output) -> Result<()> {
    if output.status.success() {
        return Ok(());
    }
    Err(refusal(&String::from_utf8_lossy(&output.stderr)))
}

/// `yt-dlp` finit aussi sans erreur quand il renonce à une vidéo, ou ne peut pas réunir
/// l'image et le son.
fn missing_video(output: &Output) -> anyhow::Error {
    if String::from_utf8_lossy(&output.stdout).contains("File is larger than max-filesize") {
        return coded_error(
            AgentErrorCode::YoutubeRefused,
            "Cette vidéo est trop lourde pour Mnésie.",
        );
    }
    refusal(&String::from_utf8_lossy(&output.stderr))
}

/// Formats à essayer, dans l'ordre. `YouTube` en donne deux séries, et refuse souvent en
/// plein téléchargement (403) ceux de la série `VISIONOS`, que `--check-formats` croit
/// bons. L'autre série passe donc d'abord, puis celle-ci si la première est refusée.
const FORMATS: [&str; 2] = [
    "bv*[url!*='c=VISIONOS']+ba[url!*='c=VISIONOS']/b[url!*='c=VISIONOS']",
    "bv*[url*='c=VISIONOS']+ba[url*='c=VISIONOS']/bv*+ba/b",
];

/// Appels à `yt-dlp` pour une vidéo, dans un dossier retiré avant la publication.
struct Download<'a> {
    work: PathBuf,
    budget: &'a ResourceBudget<'a>,
}

impl Download<'_> {
    fn version(&self) -> Result<String> {
        let output = self
            .budget
            .confined_output(
                Command::new("yt-dlp").args(["--ignore-config", "--version"]),
                Network::None,
            )
            .context("launching yt-dlp --version")?;
        if !output.status.success() {
            bail!("yt-dlp --version failed");
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    fn info_path(&self) -> PathBuf {
        self.work.join("video.info.json")
    }

    fn info(&self, url: &str) -> Result<Video> {
        // Un fichier et non la sortie : la réponse de YouTube dépasse 1 Mio.
        let output = self
            .budget
            .confined_output(
                yt_dlp()
                    .args(["--skip-download", "--write-info-json", "-o"])
                    .arg(self.work.join("video"))
                    .arg(url),
                Network::Web,
            )
            .context("launching yt-dlp YouTube metadata extraction")?;
        succeeded(&output)?;
        serde_json::from_slice(&fs::read(self.info_path()).context("reading YouTube metadata")?)
            .context("parsing YouTube metadata")
    }

    fn video(&self, download_limit: u64) -> Result<PathBuf> {
        let path = self.work.join("video.mp4");
        let mut output = None;
        for formats in FORMATS {
            let attempt = self
                .budget
                .confined_output(
                    yt_dlp()
                        .arg("--load-info-json")
                        .arg(self.info_path())
                        // 720p suffit pour lire un écran. `lang` garde le son d'origine.
                        .args(["-S", "lang,res:720,vcodec:h264,acodec:aac"])
                        .args(["-f", formats, "--merge-output-format", "mp4"])
                        .args(["--remux-video", "mp4"])
                        .args(["--max-filesize", &download_limit.to_string()])
                        .arg("-o")
                        .arg(self.work.join("video.%(ext)s")),
                    Network::Web,
                )
                .context("launching yt-dlp YouTube download")?;
            let is_done = attempt.status.success();
            output = Some(attempt);
            if is_done {
                break;
            }
        }
        let output = output.context("no YouTube format to try")?;
        succeeded(&output)?;
        if !path.is_file() {
            return Err(missing_video(&output));
        }
        Ok(path)
    }

    fn speech(&self, subtitles: &Subtitles) -> Result<Option<String>> {
        let (flag, language) = match subtitles {
            Subtitles::Written(language) => ("--write-subs", language),
            Subtitles::Recognized(language) => ("--write-auto-subs", language),
        };
        let output = self
            .budget
            .confined_output(
                yt_dlp()
                    .arg("--load-info-json")
                    .arg(self.info_path())
                    .args(["--skip-download", flag, "--sub-format", "json3"])
                    .args(["--sub-langs", language, "-o"])
                    .arg(self.work.join("speech")),
                Network::Web,
            )
            .context("launching yt-dlp YouTube subtitles download")?;
        succeeded(&output)?;
        let path = self.work.join(format!("speech.{language}.json3"));
        speech(&fs::read(&path).context("reading YouTube subtitles")?)
    }
}

pub(super) fn acquire(
    job: &Job,
    target: &Target,
    capture: &StagedCapture,
    source_hash: &str,
) -> Result<AcquisitionResult<PreparedCapture>> {
    if !super::policy_allows(&job.policy, PROVIDER) {
        bail!("Provider `{PROVIDER}` is not allowed by Policy");
    }
    match target {
        Target::Video(id) => acquire_video(job, id, capture, source_hash),
        Target::Post(id) => youtube_post::acquire(job, id, capture, source_hash),
    }
}

fn acquire_video(
    job: &Job,
    id: &str,
    capture: &StagedCapture,
    source_hash: &str,
) -> Result<AcquisitionResult<PreparedCapture>> {
    let staging = capture.staging();
    let is_cancelled = || Ok(read_job(&job.id)?.state == "cancelled");
    let limits = &job.policy.snapshot.limits;
    let budget = ResourceBudget::new(
        staging,
        job.started_at(),
        limits.duration_limit_secs,
        limits.disk_byte_limit,
    )
    .with_cancellation(&is_cancelled);
    let download = Download {
        work: staging.join("youtube-work"),
        budget: &budget,
    };
    for directory in [
        download.work.as_path(),
        &staging.join("proofs"),
        &staging.join("extractions/media-0"),
    ] {
        fs::create_dir_all(directory)
            .with_context(|| format!("creating {}", directory.display()))?;
    }
    let version = download.version()?;
    let provider = Provider {
        name: PROVIDER.to_string(),
        version: "1".to_string(),
        parameters: json!({"yt_dlp_version": version, "ignore_config": true, "max_resolution": 720}),
        dependencies: vec![ProviderDependency {
            name: "yt-dlp".to_string(),
            version,
        }],
    };
    let url = watch_url(id);
    let video = download.info(&url)?;
    video.check()?;
    let speech = video.spoken_subtitles().iter().find_map(|subtitles| {
        download.speech(subtitles).unwrap_or_else(|error| {
            eprintln!("sous-titres YouTube illisibles : {error:#}");
            None
        })
    });
    if speech.is_none() && video.duration.unwrap_or_default() > MAX_SILENT_SECS {
        return Err(coded_error(
            AgentErrorCode::YoutubeRefused,
            "Cette vidéo n'a pas de sous-titres et dure plus de 40 minutes : elle est trop longue à transcrire.",
        ));
    }
    fs::rename(
        download.video(limits.download_byte_limit)?,
        staging.join(VIDEO),
    )
    .context("materializing YouTube video")?;
    fs::remove_dir_all(&download.work).context("removing YouTube work directory")?;

    let mut manifest = manifest(job, &url, &video, &provider, capture, source_hash)?;
    if let Some(speech) = speech {
        add_speech(&mut manifest, staging, &speech)?;
    }
    let videos = [(0, staging.join(VIDEO))];
    if enrich_video_extractions(job, staging, &mut manifest, &videos)? {
        return Ok(AcquisitionResult::Cancelled);
    }
    let partial = super::has_missing_capability(&manifest);
    Ok(AcquisitionResult::Ready(PreparedCapture::new(
        manifest, partial,
    )))
}

fn manifest(
    job: &Job,
    url: &str,
    video: &Video,
    provider: &Provider,
    capture: &StagedCapture,
    source_hash: &str,
) -> Result<Manifest> {
    let staging = capture.staging();
    let metadata = "proofs/youtube-metadata.json";
    fs::write(
        staging.join(metadata),
        serde_json::to_vec_pretty(video).context("serializing YouTube metadata proof")?,
    )
    .context("writing YouTube metadata proof")?;
    let metadata = proof(
        staging,
        "proof-youtube-metadata",
        metadata,
        "application/json",
        None,
    )?;
    let media = proof(staging, "media-0", VIDEO, "video/mp4", Some(0))?;
    let caption = text_extraction(
        staging,
        "extraction-caption",
        "extractions/caption.txt",
        &video.caption(),
        &metadata,
        provider,
    )?;
    Ok(Manifest {
        format_version: 1,
        capture_id: capture.capture_id().to_string(),
        capture_version: 1,
        source: SourceIdentity {
            locator: url.to_string(),
            sha256: source_hash.to_string(),
        },
        policy: job.policy.clone(),
        published_at: now_secs(),
        extractions: vec![caption],
        capabilities: Vec::from(
            ["metadata", "caption", "media-0"].map(|name| success(name, provider.clone())),
        ),
        discoveries: Vec::new(),
        remote_provenance: Some(RemoteProvenance {
            requested_url: url.to_string(),
            final_url: url.to_string(),
            mime: metadata.mime.clone(),
            sha256: metadata.sha256.clone(),
            size_bytes: metadata.size_bytes,
            redirect_chain: vec![url.to_string()],
            canonical_url: Some(url.to_string()),
            platform: Some(PLATFORM.to_string()),
            post_id: Some(video.id.clone()),
            author: video.channel.clone(),
            account_handle: video.uploader_id.clone(),
            published_at: video.upload_date.clone(),
            media: vec![RemoteMediaProvenance {
                order: 0,
                requested_url: url.to_string(),
                final_url: url.to_string(),
                mime: media.mime.clone(),
                sha256: media.sha256.clone(),
                size_bytes: media.size_bytes,
                redirect_chain: Vec::new(),
            }],
        }),
        proof: metadata,
        artifacts: vec![media],
    })
}

fn add_speech(manifest: &mut Manifest, staging: &Path, speech: &str) -> Result<()> {
    let media = manifest
        .artifacts
        .first()
        .context("finding YouTube video")?;
    let provider = manifest
        .capabilities
        .first()
        .context("finding YouTube Provider")?
        .provider
        .clone();
    let extraction = text_extraction(
        staging,
        &super::media_artifact_id(Some(0), "transcription"),
        TRANSCRIPTION,
        speech,
        media,
        &provider,
    )?;
    manifest.extractions.push(extraction);
    manifest.capabilities.push(success(
        &super::media_capability_name(Some(0), "transcription"),
        provider,
    ));
    Ok(())
}

pub(super) fn text_extraction(
    staging: &Path,
    artifact_id: &str,
    path: &str,
    text: &str,
    proof: &Proof,
    provider: &Provider,
) -> Result<Extraction> {
    let file = staging.join(path);
    fs::write(&file, text).with_context(|| format!("writing {path}"))?;
    Ok(Extraction {
        artifact_id: artifact_id.to_string(),
        path: path.to_string(),
        mime: "text/plain".to_string(),
        sha256: sha256_file(&file)?,
        size_bytes: super::file_size(&file)?,
        locator: Some(Locator::Url {
            value: path.to_string(),
        }),
        locator_provider: None,
        provider: provider.clone(),
        proof_artifact_id: proof.artifact_id.clone(),
        created_at: now_secs(),
    })
}

#[cfg(test)]
#[expect(clippy::expect_used, reason = "un test doit échouer bruyamment")]
mod tests {
    use std::process::{ExitStatus, Output};

    use serde_json::json;

    use super::{Subtitles, Target, Video, clock, missing_video, refusal, speech};
    use crate::agent::error::{AgentErrorCode, CodedError};

    const ID: &str = "7gT8VyDOW-I";

    fn video(value: serde_json::Value) -> Video {
        serde_json::from_value(value).expect("métadonnées")
    }

    #[test]
    fn a_missing_video_says_why() {
        let why = |stdout: &str, stderr: &str| {
            missing_video(&Output {
                status: ExitStatus::default(),
                stdout: stdout.into(),
                stderr: stderr.into(),
            })
            .to_string()
        };
        let heavy = "[download] File is larger than max-filesize (9 bytes > 5 bytes). Aborting.";
        assert!(why(heavy, "").contains("trop lourde"));
        let split = "WARNING: You have requested merging of multiple formats but ffmpeg is not \
                     installed. The formats won't be merged";
        assert!(why("", split).contains("`ffmpeg` est introuvable"));
        let remux = "ERROR: Postprocessing: ffmpeg not found. Please install or provide the path";
        assert!(why("", remux).contains("`ffmpeg` est introuvable"));
        let other = why("", "WARNING: premier\nWARNING: dernier\n");
        assert!(other.contains("WARNING: dernier"), "{other}");
        assert!(!other.contains("premier"), "{other}");
        assert!(why("", "").contains("n'a rien dit"));
    }

    #[test]
    fn every_form_of_a_video_link_gives_its_id() {
        for link in [
            "https://youtu.be/7gT8VyDOW-I?si=abc",
            "https://www.youtube.com/watch?v=7gT8VyDOW-I&t=12s",
            "https://m.youtube.com/watch?app=desktop&v=7gT8VyDOW-I",
            "https://music.youtube.com/watch?v=7gT8VyDOW-I&list=PL1",
            "https://www.youtube.com/shorts/7gT8VyDOW-I",
            "https://www.youtube.com/live/7gT8VyDOW-I?feature=share",
        ] {
            assert_eq!(
                Target::of(link),
                Some(Target::Video(ID.to_string())),
                "{link}"
            );
        }
        for link in [
            "https://www.youtube.com/@jonas",
            "https://www.youtube.com/playlist?list=PL1",
            "https://www.youtube.com/watch?v=court",
            "https://www.youtube.com/watch?v=7gT8VyDOW-IX",
            "https://www.youtube.com/watch",
            "https://notyoutube.com/watch?v=7gT8VyDOW-I",
            "ftp://youtu.be/7gT8VyDOW-I",
        ] {
            assert_eq!(Target::of(link), None, "{link}");
        }
    }

    #[test]
    fn subtitles_follow_the_spoken_language() {
        let dubbed = video(json!({
            "id": ID, "language": "fr-FR",
            "automatic_captions": {"en": [], "en-orig": [], "fr": [], "fr-orig": []},
        }));
        assert_eq!(
            dubbed.spoken_subtitles(),
            [Subtitles::Recognized("fr-orig".to_string())]
        );
        let written = video(json!({
            "id": ID, "language": "fr",
            "subtitles": {"en": [], "fr-CA": [], "live_chat": []},
            "automatic_captions": {"fr-orig": []},
        }));
        assert_eq!(
            written.spoken_subtitles(),
            [
                Subtitles::Written("fr-CA".to_string()),
                Subtitles::Recognized("fr-orig".to_string()),
            ]
        );
        let undeclared = video(json!({
            "id": ID, "language": null, "subtitles": {"en": []},
            "automatic_captions": {"en": [], "fr-orig": []},
        }));
        assert_eq!(
            undeclared.spoken_subtitles(),
            [Subtitles::Recognized("fr-orig".to_string())]
        );
        let translated_only = video(json!({
            "id": ID, "language": "fr", "subtitles": {"en": []}, "automatic_captions": {},
        }));
        assert_eq!(translated_only.spoken_subtitles(), []);
        let unknown = video(json!({"id": ID, "subtitles": {"en": []}}));
        assert_eq!(unknown.spoken_subtitles(), []);
    }

    #[test]
    fn speech_keeps_its_times_and_skips_sounds() {
        let track = json!({"events": [
            {"tStartMs": 0, "dDurationMs": 5000},
            {"tStartMs": 160, "segs": [{"utf8": "Imagine"}, {"utf8": " un"}]},
            {"tStartMs": 2000, "segs": [{"utf8": "\n"}]},
            {"tStartMs": 19_000, "segs": [{"utf8": "moteur."}]},
            {"tStartMs": 30_000, "segs": [{"utf8": "[Musique]"}]},
            {"tStartMs": 61_500, "segs": [{"utf8": "Suite."}]},
        ]});
        let read = |track: &serde_json::Value| speech(track.to_string().as_bytes());
        assert_eq!(
            read(&track).expect("paroles").as_deref(),
            Some("[0:00] Imagine un moteur.\n[1:01] Suite.")
        );
        assert_eq!(read(&json!({"events": []})).expect("silence"), None);
        assert!(speech(b"<html>").is_err());
    }

    #[test]
    fn the_caption_lists_chapters_only_once() {
        let chapters = json!([{"title": "Début", "start_time": 0.0},
                              {"title": "Démo", "start_time": 485.0}]);
        let silent = video(json!({"id": ID, "title": "Le RAG", "chapters": chapters,
                                  "description": "Mes liens."}));
        assert_eq!(
            silent.caption(),
            "Le RAG\n\nChapitres :\n0:00 Début\n8:05 Démo\n\nMes liens."
        );
        let listed = video(json!({"id": ID, "title": "Le RAG", "chapters": chapters,
                                  "description": "00:00 Début\n08:05 Démo"}));
        assert_eq!(listed.caption(), "Le RAG\n\n00:00 Début\n08:05 Démo");
        assert_eq!(
            video(json!({"id": ID, "title": "Le RAG"})).caption(),
            "Le RAG"
        );
        assert_eq!(clock(3_725.9), "62:05");
    }

    #[test]
    fn a_live_or_endless_video_is_refused() {
        let check = |value| video(value).check();
        assert!(check(json!({"id": ID, "duration": 10_800})).is_ok());
        assert!(check(json!({"id": ID, "duration": 10_801})).is_err());
        assert!(check(json!({"id": ID, "live_status": "was_live"})).is_ok());
        assert!(check(json!({"id": ID, "live_status": "is_live"})).is_err());
    }

    #[test]
    fn a_refusal_says_if_trying_again_can_help() {
        let code = |detail: &str| {
            refusal(detail)
                .downcast_ref::<CodedError>()
                .map(|error| error.code)
        };
        for (detail, expected) in [
            ("ERROR: Private video", AgentErrorCode::YoutubeRefused),
            (
                "ERROR: [youtube] aaaaaaaaaaa: This video is unavailable",
                AgentErrorCode::YoutubeRefused,
            ),
            (
                "ERROR: Sign in to confirm your age",
                AgentErrorCode::YoutubeRefused,
            ),
            (
                "ERROR: Sign in to confirm you're not a bot",
                AgentErrorCode::YoutubeNotReady,
            ),
            ("ERROR: timed out", AgentErrorCode::YoutubeNotReady),
        ] {
            assert_eq!(code(detail), Some(expected), "{detail}");
        }
        let message = refusal("WARNING: a\nERROR: timed out").to_string();
        assert!(message.contains("(ERROR: timed out)"), "{message}");
    }
}
