//! Extraction des Frames illustrant une Source vidéo, via `ffmpeg`/`ffprobe` :
//! chaque écran juste avant qu'il change, et une passe à intervalle régulier depuis la
//! première image pour ce qui bouge sans cesse ou dure, fusionnées avec anti-doublon (une
//! Frame régulière qui répète un écran gardé est ignorée), puis filtrées pour retirer les
//! Frames de couleur quasi unie (écrans de fondu).
//! Une vidéo garde toujours au moins une Frame. Ne produit
//! aucune Frame si la Source ne contient pas de flux vidéo (Source audio).

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::binary::ensure_present_in;
use crate::resource::ResourceBudget;

mod screens;

use screens::Screens;

/// Frames visées à intervalle régulier : ce qu'un Provider distant lit au plus.
const TARGET_INTERVAL_FRAMES: f64 = 16.0;
const MIN_INTERVAL_SECS: f64 = 2.0;

/// Paramètres pilotant l'extraction de Frames, résolus depuis la configuration.
#[derive(Debug, Clone, Copy)]
pub struct FrameExtractionParams {
    /// Intervalle maximal (en secondes) entre deux Frames extraites à fréquence
    /// fixe : une vidéo courte est lue de plus près.
    pub interval_secs: u32,
    /// Seuil de détection ffmpeg (`0.0`-`1.0`) à partir duquel l'écran a changé.
    pub scene_threshold: f64,
    /// Fenêtre (en secondes) en-deçà de laquelle une Frame régulière qui montre le même
    /// écran qu'une Frame déjà gardée est ignorée.
    pub dedup_window_secs: u32,
    pub reading: ScreenReading,
}

/// Lecture du texte des Frames, qui aide à choisir celles d'une longue vidéo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenReading {
    Allowed,
    /// La Policy de la Capture l'interdit.
    Denied,
}

/// Une Frame extraite par une passe ffmpeg, avec son timestamp réel dans la
/// Source (lu depuis la sortie du filtre `showinfo`, pas déduit du nom de
/// fichier).
struct ExtractedFrame {
    path: PathBuf,
    timestamp_secs: f64,
}

pub fn extract_frames_limited(
    input: &Path,
    tmp_dir: &Path,
    frames_dir: &Path,
    params: FrameExtractionParams,
    budget: &ResourceBudget<'_>,
) -> Result<usize> {
    let path_env = env::var_os("PATH").unwrap_or_default();
    extract_frames_with_budget(input, tmp_dir, frames_dir, params, &path_env, Some(budget))
}

/// Images qu'un modèle regarde et où le texte est lu. Au-delà, une vidéo se répète.
pub const MAX_READ_IMAGES: usize = 16;

/// Rend les positions d'au plus `limit` images, d'après leur identifiant d'Artefact et
/// leur instant : au moins une par média tant que la limite le
/// permet, puis des instants réguliers de chaque vidéo, début et fin compris.
pub fn sampled(images: &[(&str, Option<f64>)], limit: usize) -> Vec<usize> {
    if images.len() <= limit {
        return (0..images.len()).collect();
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (index, (image, _)) in images.iter().enumerate() {
        match groups.last_mut() {
            Some(group)
                if group
                    .first()
                    .and_then(|first| images.get(*first))
                    .is_some_and(|(first, _)| media_id(first) == media_id(image)) =>
            {
                group.push(index);
            }
            _ => groups.push(vec![index]),
        }
    }
    let mut kept = if groups.len() > limit {
        spread(
            &(0_u32..)
                .map(f64::from)
                .take(groups.len())
                .collect::<Vec<_>>(),
            limit,
        )
        .into_iter()
        .filter_map(|group| groups.get(group)?.first().copied())
        .collect::<Vec<_>>()
    } else {
        let mut quotas = vec![0_usize; groups.len()];
        for _ in 0..limit {
            // `min_by_key` rend le premier à égalité : les médias se servent à tour de rôle.
            if let Some((quota, _)) = quotas
                .iter_mut()
                .zip(&groups)
                .filter(|(quota, group)| **quota < group.len())
                .min_by_key(|(quota, _)| **quota)
            {
                *quota = quota.saturating_add(1);
            }
        }
        groups
            .iter()
            .zip(quotas)
            .flat_map(|(group, quota)| {
                let times = group
                    .iter()
                    .zip(0_u32..)
                    .map(|(index, rank)| {
                        images
                            .get(*index)
                            .and_then(|(_, time)| *time)
                            .unwrap_or_else(|| f64::from(rank))
                    })
                    .collect::<Vec<_>>();
                spread(&times, quota)
                    .into_iter()
                    .filter_map(|position| group.get(position).copied())
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    kept.sort_unstable();
    kept
}

/// Positions des `count` instants les plus proches de cibles régulières entre
/// le premier et le dernier. Un seul instant : celui du milieu.
fn spread(times: &[f64], count: usize) -> Vec<usize> {
    let (Some(first), Some(last)) = (times.first(), times.last()) else {
        return Vec::new();
    };
    let steps = u32::try_from(count.saturating_sub(1)).unwrap_or(u32::MAX);
    let mut chosen: Vec<usize> = Vec::new();
    for rank in (0..=steps).take(count) {
        let share = if steps == 0 {
            0.5
        } else {
            f64::from(rank) / f64::from(steps)
        };
        let target = (last - first).mul_add(share, *first);
        let nearest = times
            .iter()
            .enumerate()
            .filter(|(position, _)| !chosen.contains(position))
            .min_by(|(_, left), (_, right)| {
                (*left - target).abs().total_cmp(&(*right - target).abs())
            });
        chosen.extend(nearest.map(|(position, _)| position));
    }
    chosen
}

/// Média d'origine : `media-2`, ou `extraction-media-2` pour ses Frames.
pub fn media_id(artifact_id: &str) -> &str {
    artifact_id
        .split_once("-frame-")
        .map_or(artifact_id, |(media, _)| media)
}

#[cfg(test)]
fn extract_frames_with_path(
    input: &Path,
    tmp_dir: &Path,
    frames_dir: &Path,
    params: FrameExtractionParams,
    path_env: &OsStr,
) -> Result<usize> {
    extract_frames_with_budget(input, tmp_dir, frames_dir, params, path_env, None)
}

fn extract_frames_with_budget(
    input: &Path,
    tmp_dir: &Path,
    frames_dir: &Path,
    params: FrameExtractionParams,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<usize> {
    ensure_present_in("ffmpeg", path_env)?;
    ensure_present_in("ffprobe", path_env)?;

    if !has_stream(input, "v", path_env, budget)? {
        return Ok(0);
    }

    let duration = media_duration(input, path_env, budget)?;
    if let Some(duration) = duration.filter(|duration| *duration >= screens::LONG_SECS) {
        return screens::extract(
            input,
            tmp_dir,
            frames_dir,
            duration,
            params.reading,
            path_env,
            budget,
        );
    }

    // `select` et non `fps` : `fps` livre l'image du milieu de chaque intervalle
    // avec l'heure du début, et aucune image pour une vidéo très courte.
    let interval_filter = format!(
        "select='isnan(prev_selected_t)+gte(t-prev_selected_t,{:.3})',showinfo",
        interval_secs(duration, params)
    );
    let interval_frames = run_extraction_pass(
        input,
        &tmp_dir.join("frames-interval"),
        &interval_filter,
        path_env,
        budget,
    )
    .context("failed to extract fixed-interval Frames")?;

    let screens = screens::every_screen(
        input,
        tmp_dir,
        duration,
        params.scene_threshold,
        path_env,
        budget,
    )
    .context("failed to extract the Frame of each screen")?;

    merge_and_write(
        &interval_frames,
        &screens,
        frames_dir,
        params.dedup_window_secs,
        path_env,
        budget,
    )
}

/// Indique si `input` est une vidéo sans aucun flux audio.
pub fn is_silent_video(input: &Path, budget: &ResourceBudget<'_>) -> Result<bool> {
    let path_env = env::var_os("PATH").unwrap_or_default();
    ensure_present_in("ffprobe", &path_env)?;
    Ok(!has_stream(input, "a", &path_env, Some(budget))?
        && has_stream(input, "v", &path_env, Some(budget))?)
}

/// Indique si `input` contient au moins un flux `kind` (`v` ou `a`), via `ffprobe`.
fn has_stream(
    input: &Path,
    kind: &str,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<bool> {
    let mut command = Command::new("ffprobe");
    command
        .env("PATH", path_env)
        .args(["-v", "error", "-select_streams", kind])
        .args(["-show_entries", "stream=index", "-of", "csv=p=0"])
        .arg(input);
    let output = run_output(&mut command, budget).context("failed to launch `ffprobe`")?;

    if !output.status.success() {
        bail!(
            "`ffprobe` failed (exit code {:?})\nstdout:\n{}\nstderr:\n{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }

    Ok(!String::from_utf8_lossy(&output.stdout).trim().is_empty())
}

/// Durée de `input` en secondes, si `ffprobe` la connaît.
fn media_duration(
    input: &Path,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<Option<f64>> {
    let mut command = Command::new("ffprobe");
    command
        .env("PATH", path_env)
        .args(["-v", "error", "-show_entries", "format=duration"])
        .args(["-of", "csv=p=0"])
        .arg(input);
    let output = run_output(&mut command, budget).context("failed to launch `ffprobe`")?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|duration| *duration > 0.0))
}

fn interval_secs(duration: Option<f64>, params: FrameExtractionParams) -> f64 {
    let longest = f64::from(params.interval_secs);
    duration.map_or(longest, |duration| {
        (duration / TARGET_INTERVAL_FRAMES)
            .max(MIN_INTERVAL_SECS)
            .min(longest)
    })
}

/// Lance une passe d'extraction ffmpeg avec le filtre `filter` (qui doit
/// inclure `showinfo`, utilisé pour retrouver le timestamp réel de chaque
/// Frame écrite), vers un dossier dédié créé à la volée dans `dest_dir`.
fn run_extraction_pass(
    input: &Path,
    dest_dir: &Path,
    filter: &str,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<Vec<ExtractedFrame>> {
    fs::create_dir_all(dest_dir)
        .with_context(|| format!("creating temporary directory {}", dest_dir.display()))?;

    let pattern = dest_dir.join("frame-%06d.jpg");
    let mut command = Command::new("ffmpeg");
    command
        .env("PATH", path_env)
        .arg("-y")
        .arg("-i")
        .arg(input)
        .args(["-map", "0:v:0"])
        .args(["-vf", filter])
        .args(["-fps_mode", "vfr"])
        // Sans format de pixel explicite, l'encodeur mjpeg déduit ses
        // paramètres de la première frame qui traverse le filtre : sur une
        // Source en colorimétrie limited/`tv` range (courant en VP9/H.264
        // web) et un filtre `select` qui peut ne produire aucune frame avant
        // la négociation, l'encodeur refuse ce format et l'extraction entière
        // échoue (`Error while opening encoder`). Fixer `yuvj420p` (JPEG
        // full-range) rend la négociation indépendante du contenu de la
        // Source.
        .args(["-pix_fmt", "yuvj420p"])
        .arg(&pattern);
    let output = run_output(&mut command, budget).context("failed to launch `ffmpeg`")?;

    if !output.status.success() {
        bail!(
            "`ffmpeg` failed (exit code {:?})\nstdout:\n{}\nstderr:\n{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }

    let timestamps = parse_showinfo_timestamps(&String::from_utf8_lossy(&output.stderr));

    let mut paths = fs::read_dir(dest_dir)
        .with_context(|| format!("reading temporary directory {}", dest_dir.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<PathBuf>>>()
        .with_context(|| format!("reading temporary directory {}", dest_dir.display()))?;
    paths.sort();

    if paths.len() != timestamps.len() {
        bail!(
            "ffmpeg produced {} Frame(s) but {} timestamp(s) were read from its output",
            paths.len(),
            timestamps.len(),
        );
    }

    Ok(paths
        .into_iter()
        .zip(timestamps)
        .map(|(path, timestamp_secs)| ExtractedFrame {
            path,
            timestamp_secs,
        })
        .collect())
}

/// Extrait, dans l'ordre, le `pts_time` de chaque ligne de log émise par le
/// filtre ffmpeg `showinfo` (une ligne par Frame traversant le filtre).
fn parse_showinfo_timestamps(stderr: &str) -> Vec<f64> {
    stderr
        .lines()
        .filter_map(|line| line.split("pts_time:").nth(1))
        .filter_map(|rest| rest.split_whitespace().next())
        .filter_map(|token| token.parse::<f64>().ok())
        .collect()
}

/// Fusionne les deux passes : chaque écran est gardé, même bref. Une Frame à intervalle
/// fixe ne l'est que si elle montre autre chose : elle répète un écran gardé à moins de
/// `dedup_window_secs` secondes quand rien n'a bougé entre les deux. Les survivantes sont
/// ensuite filtrées pour retirer celles de couleur quasi unie (cf.
/// [`is_near_uniform_color`]) ; si toutes le sont, celle du milieu reste. Au-delà de
/// [`screens::MAX_KEPT`], des instants réguliers restent. Elles sont écrites dans
/// `frames_dir` (créé au passage, seulement s'il en reste au moins une), triées par
/// timestamp croissant, nommées `frame-<N>-<timestamp>s.jpg`.
///
/// Ne filtre PAS les Frames adjacentes quasi identiques (deux Frames
/// consécutives montrant un contenu très proche visuellement) : trois
/// métriques de similarité entre Frames adjacentes (SSIM `ffmpeg -lavfi
/// ssim`, différence de pixels brute `blend=all_mode=difference`, score
/// `scene` déjà utilisé pour la détection de changement de scène) ont été
/// testées empiriquement sur un vrai jeu de 12 Frames contenant deux paires
/// connues comme quasi identiques. Dans les trois cas, le score de la paire
/// non-redondante la plus proche chevauche celui des paires redondantes (ex.
/// score `scene` : 0.0385 et 0.0309 pour les deux paires redondantes, contre
/// 0.0343 pour une paire non-redondante intercalée entre les deux) : aucun
/// seuil ne peut séparer les deux catégories sans faux positif ni faux
/// négatif. La redondance perçue ici tient à un contenu sémantique (une
/// étiquette ou une valeur qui change dans une petite zone de l'image), pas à
/// une différence de pixels globale : hors de portée d'une comparaison
/// pixel/structurelle via `ffmpeg` en sous-process, sans decoder d'image dédié.
fn merge_and_write(
    interval: &[ExtractedFrame],
    screens: &Screens,
    frames_dir: &Path,
    dedup_window_secs: u32,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<usize> {
    let dedup_window = f64::from(dedup_window_secs);

    let mut kept: Vec<&ExtractedFrame> = screens.frames.iter().collect();
    kept.extend(interval.iter().filter(|regular| {
        !screens.frames.iter().any(|screen| {
            (screen.timestamp_secs - regular.timestamp_secs).abs() < dedup_window
                && !screens.moved_between(screen.timestamp_secs, regular.timestamp_secs)
        })
    }));
    kept.sort_by(|left, right| left.timestamp_secs.total_cmp(&right.timestamp_secs));

    let mut retained = Vec::with_capacity(kept.len());
    for frame in &kept {
        check_budget(budget)?;
        if !is_near_uniform_color(&frame.path, path_env, budget)? {
            retained.push(*frame);
        }
    }
    if retained.is_empty() {
        retained.extend(kept.get(kept.len() / 2));
    }
    if retained.len() > screens::MAX_KEPT {
        let times = retained
            .iter()
            .map(|frame| frame.timestamp_secs)
            .collect::<Vec<_>>();
        let mut chosen = spread(&times, screens::MAX_KEPT);
        chosen.sort_unstable();
        retained = chosen
            .into_iter()
            .filter_map(|position| retained.get(position).copied())
            .collect();
    }

    write_frames(&retained, frames_dir, budget)
}

/// Écrit les Frames retenues, dans l'ordre. Ne crée aucun dossier s'il n'y en a pas.
fn write_frames(
    retained: &[&ExtractedFrame],
    frames_dir: &Path,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<usize> {
    if retained.is_empty() {
        return Ok(0);
    }

    check_budget(budget)?;
    fs::create_dir_all(frames_dir)
        .with_context(|| format!("creating Frames directory {}", frames_dir.display()))?;

    for (index, frame) in retained.iter().enumerate() {
        check_budget(budget)?;
        let sequence = index.checked_add(1).context("too many Frames to number")?;
        let filename = format!("frame-{sequence:04}-{:.3}s.jpg", frame.timestamp_secs);
        copy_frame_limited(&frame.path, &frames_dir.join(filename), budget)
            .with_context(|| format!("writing Frame to {}", frames_dir.display()))?;
        check_budget(budget)?;
    }

    Ok(retained.len())
}

fn copy_frame_limited(
    source: &Path,
    destination: &Path,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<()> {
    let mut input =
        fs::File::open(source).with_context(|| format!("opening {}", source.display()))?;
    if input
        .metadata()
        .with_context(|| format!("reading {} metadata", source.display()))?
        .len()
        == 0
    {
        if let Some(budget) = budget {
            budget.check_disk_capacity(0)?;
        }
        fs::File::create(destination)
            .with_context(|| format!("creating {}", destination.display()))?;
        return check_budget(budget);
    }
    let mut output = None;
    let mut buffer = [0_u8; 8192];

    loop {
        check_budget(budget)?;
        let read = input
            .read(&mut buffer)
            .with_context(|| format!("reading {}", source.display()))?;
        if read == 0 {
            break;
        }
        if let Some(budget) = budget {
            budget
                .check_disk_capacity(u64::try_from(read).context("converting Frame copy size")?)?;
        }
        let output = if let Some(output) = output.as_mut() {
            output
        } else {
            output = Some(
                fs::File::create(destination)
                    .with_context(|| format!("creating {}", destination.display()))?,
            );
            output.as_mut().context("opening Frame destination")?
        };
        output
            .write_all(buffer.get(..read).context("reading Frame copy buffer")?)
            .with_context(|| format!("writing {}", destination.display()))?;
    }

    if let Some(output) = output {
        output
            .sync_all()
            .with_context(|| format!("syncing {}", destination.display()))?;
    }
    check_budget(budget)
}

/// Écart de luminance (`YMAX - YMIN`, sur une échelle 0-255) en-deçà duquel
/// une Frame est considérée de couleur quasi unie (écran de fondu, transition)
/// et rejetée. Calibré empiriquement sur une vraie Frame de fondu noir/vert
/// en fin de vidéo (écart observé : 46) face aux onze autres Frames de la
/// même vidéo, toutes à l'écart maximal (255) : grande marge de part et
/// d'autre, un seuil précis n'est pas critique ici.
const UNIFORM_LUMA_RANGE_MAX: i32 = 120;

/// Indique si la Frame à `path` est de couleur quasi unie, via le filtre
/// `signalstats` de `ffmpeg` (écart de luminance de l'image entière contre
/// [`UNIFORM_LUMA_RANGE_MAX`]).
fn is_near_uniform_color(
    path: &Path,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<bool> {
    let mut command = Command::new("ffmpeg");
    command
        .env("PATH", path_env)
        .arg("-i")
        .arg(path)
        .args(["-vf", "signalstats,metadata=print"])
        .args(["-f", "null"])
        .arg("-");
    let output = run_output(&mut command, budget).context("failed to launch `ffmpeg`")?;

    if !output.status.success() {
        bail!(
            "`ffmpeg` failed (exit code {:?})\nstdout:\n{}\nstderr:\n{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    let (Some(ymin), Some(ymax)) = (
        parse_signalstat(&stderr, "YMIN"),
        parse_signalstat(&stderr, "YMAX"),
    ) else {
        bail!(
            "could not read the luma range from ffmpeg's signalstats output for {}",
            path.display()
        );
    };

    Ok(ymax.saturating_sub(ymin) < UNIFORM_LUMA_RANGE_MAX)
}

fn run_output(
    command: &mut Command,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<std::process::Output> {
    match budget {
        Some(budget) => budget.output(command),
        None => command.output().context("launching Provider"),
    }
}

fn check_budget(budget: Option<&ResourceBudget<'_>>) -> Result<()> {
    if let Some(budget) = budget {
        budget.check()?;
    }
    Ok(())
}

/// Extrait la valeur entière d'une clé `lavfi.signalstats.<key>=<valeur>`
/// depuis la sortie du filtre ffmpeg `metadata=print` (une occurrence
/// attendue, une seule Frame étant analysée par appel).
fn parse_signalstat(stderr: &str, key: &str) -> Option<i32> {
    let needle = format!("lavfi.signalstats.{key}=");
    stderr
        .lines()
        .find_map(|line| line.split(&needle).nth(1))
        .and_then(|value| value.trim().parse::<i32>().ok())
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::panic_in_result_fn
    )]

    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{
        ExtractedFrame, FrameExtractionParams, MAX_READ_IMAGES, ScreenReading, Screens,
        extract_frames_with_path, interval_secs, is_near_uniform_color, media_id, merge_and_write,
        parse_showinfo_timestamps, parse_signalstat, sampled,
    };
    use crate::fake_binary::write_executable;
    use crate::resource::ResourceBudget;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn unique_temp_dir(label: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "mnesie-test-frames-{label}-{}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("creating test temporary directory");
        dir
    }

    fn params() -> FrameExtractionParams {
        FrameExtractionParams {
            interval_secs: 10,
            scene_threshold: 0.4,
            dedup_window_secs: 3,
            reading: ScreenReading::Allowed,
        }
    }

    // Fausse `ffprobe` annonçant la présence (ou l'absence) d'un flux vidéo
    // selon `$STUB_HAS_VIDEO` (positionné par le test, transmis par le fake
    // `ffmpeg`/`ffprobe` étant impossible à distinguer autrement de deux
    // process indépendants sans état partagé sur disque).
    fn fake_ffprobe(has_video: bool) -> String {
        if has_video {
            "#!/bin/sh\necho 0\n".to_string()
        } else {
            "#!/bin/sh\n\n".to_string()
        }
    }

    // Fausse `ffmpeg` : la passe régulière produit des Frames à 0.0s et 10.0s, l'image
    // change à 4.0s et à 9.0s (filtre `scdet`, journal écrit dans le dossier courant), et
    // chaque écran demandé avec `-ss` est écrit. Toute Frame a un contenu normal.
    const FAKE_FFMPEG_MIXED_PASSES: &str = r#"#!/bin/sh
set -eu
last=""
for arg in "$@"; do
  last="$arg"
done
case "$*" in
  *signalstats*)
    echo "[Parsed_metadata_1 @ 0x0] lavfi.signalstats.YMIN=0" >&2
    echo "[Parsed_metadata_1 @ 0x0] lavfi.signalstats.YMAX=255" >&2
    ;;
  *scdet*)
    for time in 4.0 9.0; do
      echo "frame:0 pts:0 pts_time:$time"
      echo "lavfi.scene_score=0.5"
      echo "lavfi.scd.mafd=50.0"
    done > changes.txt
    ;;
  *-ss*) printf '' > "$last" ;;
  *)
    dir="${last%/*}"
    printf '' > "$dir/frame-000001.jpg"
    echo "[Parsed_showinfo @ 0x0] n:0 pts_time:0.000" >&2
    printf '' > "$dir/frame-000002.jpg"
    echo "[Parsed_showinfo @ 0x0] n:1 pts_time:10.000" >&2
    ;;
esac
"#;

    // Fausse `ffmpeg` pour les tests dédiés au filtre couleur unie : répond à
    // l'appel `signalstats` selon que le chemin analysé (dernier argument,
    // passé après `-i`) contient `frame-000002` ou non, pour distinguer une
    // Frame uniforme d'une Frame normale sans dépendre d'un vrai fichier
    // image. N'implémente pas les passes d'extraction (non utilisé pour ça).
    const FAKE_FFMPEG_UNIFORM_CHECK: &str = r#"#!/bin/sh
set -eu
case "$*" in
  *frame-000002*)
    echo "[Parsed_metadata_1 @ 0x0] lavfi.signalstats.YMIN=4" >&2
    echo "[Parsed_metadata_1 @ 0x0] lavfi.signalstats.YMAX=50" >&2
    ;;
  *)
    echo "[Parsed_metadata_1 @ 0x0] lavfi.signalstats.YMIN=0" >&2
    echo "[Parsed_metadata_1 @ 0x0] lavfi.signalstats.YMAX=255" >&2
    ;;
esac
"#;

    // Fausse `ffmpeg` pour le test de bout en bout du filtre couleur unie :
    // la passe intervalle produit deux Frames (0.0s normale, 10.0s uniforme,
    // distinguées par leur nom de fichier comme pour `FAKE_FFMPEG_UNIFORM_CHECK`),
    // l'image ne change jamais (garde le scénario simple).
    const FAKE_FFMPEG_ONE_UNIFORM_ONE_NORMAL: &str = r#"#!/bin/sh
set -eu
is_comparison=0
is_uniform_check=0
for arg in "$@"; do
  case "$arg" in
    *scdet*) is_comparison=1 ;;
    *signalstats*) is_uniform_check=1 ;;
  esac
done
if [ "$is_uniform_check" = "1" ]; then
  case "$*" in
    *frame-000002*)
      echo "[Parsed_metadata_1 @ 0x0] lavfi.signalstats.YMIN=4" >&2
      echo "[Parsed_metadata_1 @ 0x0] lavfi.signalstats.YMAX=50" >&2
      ;;
    *)
      echo "[Parsed_metadata_1 @ 0x0] lavfi.signalstats.YMIN=0" >&2
      echo "[Parsed_metadata_1 @ 0x0] lavfi.signalstats.YMAX=255" >&2
      ;;
  esac
  exit 0
fi
if [ "$is_comparison" = "1" ]; then
  exit 0
fi
last=""
for arg in "$@"; do
  last="$arg"
done
dir="${last%/*}"
printf '' > "$dir/frame-000001.jpg"
echo "[Parsed_showinfo @ 0x0] n:0 pts_time:0.000" >&2
printf '' > "$dir/frame-000002.jpg"
echo "[Parsed_showinfo @ 0x0] n:1 pts_time:10.000" >&2
"#;

    const FAKE_FFMPEG_FAILURE: &str = r#"#!/bin/sh
echo "boom: fake ffmpeg failure" >&2
exit 1
"#;

    #[test]
    fn parses_pts_time_from_showinfo_lines() {
        let stderr = "[Parsed_showinfo @ 0x1] n:0 pts_time:0.000 pos:0\n\
                       some unrelated line\n\
                       [Parsed_showinfo @ 0x2] n:1 pts_time:12.5 pos:1\n";

        assert_eq!(parse_showinfo_timestamps(stderr), vec![0.0, 12.5]);
    }

    #[test]
    fn no_video_stream_returns_zero_frames_without_running_ffmpeg() {
        let bin_dir = unique_temp_dir("bin-no-video");
        write_executable(&bin_dir, "ffprobe", &fake_ffprobe(false));
        // Si `extract_frames` invoquait quand même `ffmpeg` malgré l'absence
        // de flux vidéo, cette fausse commande échouerait bruyamment.
        write_executable(&bin_dir, "ffmpeg", FAKE_FFMPEG_FAILURE);

        let work_dir = unique_temp_dir("work-no-video");
        let input = work_dir.join("audio.mp3");
        fs::write(&input, "fake audio bytes").expect("writing fake input file");
        let tmp_dir = work_dir.join("tmp");
        let frames_dir = work_dir.join("frames");
        fs::create_dir_all(&tmp_dir).expect("creating tmp dir");

        let count =
            extract_frames_with_path(&input, &tmp_dir, &frames_dir, params(), bin_dir.as_os_str())
                .expect("extraction should succeed with zero Frames");

        assert_eq!(count, 0);
        assert!(
            !frames_dir.exists(),
            "no Frames directory should be created when there is no video stream"
        );

        let _ = fs::remove_dir_all(&bin_dir);
        let _ = fs::remove_dir_all(&work_dir);
    }

    #[test]
    fn video_stream_extracts_every_screen_and_regular_frames() {
        let bin_dir = unique_temp_dir("bin-video");
        write_executable(&bin_dir, "ffprobe", &fake_ffprobe(true));
        write_executable(&bin_dir, "ffmpeg", FAKE_FFMPEG_MIXED_PASSES);

        let work_dir = unique_temp_dir("work-video");
        let input = work_dir.join("video.mp4");
        fs::write(&input, "fake video bytes").expect("writing fake input file");
        let tmp_dir = work_dir.join("tmp");
        let frames_dir = work_dir.join("frames");
        fs::create_dir_all(&tmp_dir).expect("creating tmp dir");

        let count =
            extract_frames_with_path(&input, &tmp_dir, &frames_dir, params(), bin_dir.as_os_str())
                .expect("extraction should succeed");

        assert_eq!(count, 4);
        let mut names = fs::read_dir(&frames_dir)
            .expect("reading frames dir")
            .map(|entry| {
                let name = entry.expect("dir entry").file_name();
                name.to_string_lossy().into_owned()
            })
            .collect::<Vec<_>>();
        names.sort();
        // Chaque écran juste avant son changement. Celle de 10.0s reste : l'image a changé
        // depuis 8.65s.
        assert_eq!(
            names,
            [
                "frame-0001-0.000s.jpg",
                "frame-0002-3.650s.jpg",
                "frame-0003-8.650s.jpg",
                "frame-0004-10.000s.jpg"
            ]
        );

        let _ = fs::remove_dir_all(&bin_dir);
        let _ = fs::remove_dir_all(&work_dir);
    }

    #[test]
    fn ffmpeg_failure_surfaces_stderr() {
        let bin_dir = unique_temp_dir("bin-fail");
        write_executable(&bin_dir, "ffprobe", &fake_ffprobe(true));
        write_executable(&bin_dir, "ffmpeg", FAKE_FFMPEG_FAILURE);

        let work_dir = unique_temp_dir("work-fail");
        let input = work_dir.join("video.mp4");
        fs::write(&input, "fake video bytes").expect("writing fake input file");
        let tmp_dir = work_dir.join("tmp");
        let frames_dir = work_dir.join("frames");
        fs::create_dir_all(&tmp_dir).expect("creating tmp dir");

        let err =
            extract_frames_with_path(&input, &tmp_dir, &frames_dir, params(), bin_dir.as_os_str())
                .expect_err("extraction should fail");

        assert!(format!("{err:#}").contains("boom: fake ffmpeg failure"));

        let _ = fs::remove_dir_all(&bin_dir);
        let _ = fs::remove_dir_all(&work_dir);
    }

    #[test]
    fn missing_ffmpeg_fails_fast() {
        let empty_bin_dir = unique_temp_dir("bin-missing");
        let work_dir = unique_temp_dir("work-missing");
        let input = work_dir.join("video.mp4");
        fs::write(&input, "fake video bytes").expect("writing fake input file");
        let tmp_dir = work_dir.join("tmp");
        let frames_dir = work_dir.join("frames");
        fs::create_dir_all(&tmp_dir).expect("creating tmp dir");

        let err = extract_frames_with_path(
            &input,
            &tmp_dir,
            &frames_dir,
            params(),
            empty_bin_dir.as_os_str(),
        )
        .expect_err("should fail if ffmpeg/ffprobe are absent from PATH");

        assert!(format!("{err:#}").contains("ffmpeg") || format!("{err:#}").contains("ffprobe"));

        let _ = fs::remove_dir_all(&empty_bin_dir);
        let _ = fs::remove_dir_all(&work_dir);
    }

    #[test]
    fn parses_signalstat_values_from_metadata_print_lines() {
        let stderr = "[Parsed_metadata_1 @ 0x1] lavfi.signalstats.YMIN=4\n\
                       some unrelated line\n\
                       [Parsed_metadata_1 @ 0x1] lavfi.signalstats.YMAX=50\n";

        assert_eq!(parse_signalstat(stderr, "YMIN"), Some(4));
        assert_eq!(parse_signalstat(stderr, "YMAX"), Some(50));
        assert_eq!(parse_signalstat(stderr, "UMIN"), None);
    }

    #[test]
    fn uniform_frame_is_detected_via_narrow_luma_range() {
        let bin_dir = unique_temp_dir("bin-uniform-check");
        write_executable(&bin_dir, "ffmpeg", FAKE_FFMPEG_UNIFORM_CHECK);

        // `frame-000002` déclenche la branche "uniforme" (YMIN=4, YMAX=50,
        // écart 46) du fake ; tout autre chemin déclenche la branche
        // "normale" (écart 255). Calibré sur une vraie Frame de fondu.
        let uniform =
            is_near_uniform_color(Path::new("frame-000002.jpg"), bin_dir.as_os_str(), None)
                .expect("checking uniformity should succeed");
        let normal =
            is_near_uniform_color(Path::new("frame-000001.jpg"), bin_dir.as_os_str(), None)
                .expect("checking uniformity should succeed");

        assert!(uniform, "narrow luma range should be flagged as uniform");
        assert!(!normal, "wide luma range should not be flagged as uniform");

        let _ = fs::remove_dir_all(&bin_dir);
    }

    #[test]
    fn uniform_color_frame_is_filtered_out_of_the_final_frames() {
        let bin_dir = unique_temp_dir("bin-uniform-e2e");
        write_executable(&bin_dir, "ffprobe", &fake_ffprobe(true));
        write_executable(&bin_dir, "ffmpeg", FAKE_FFMPEG_ONE_UNIFORM_ONE_NORMAL);

        let work_dir = unique_temp_dir("work-uniform-e2e");
        let input = work_dir.join("video.mp4");
        fs::write(&input, "fake video bytes").expect("writing fake input file");
        let tmp_dir = work_dir.join("tmp");
        let frames_dir = work_dir.join("frames");
        fs::create_dir_all(&tmp_dir).expect("creating tmp dir");

        let count =
            extract_frames_with_path(&input, &tmp_dir, &frames_dir, params(), bin_dir.as_os_str())
                .expect("extraction should succeed");

        // Intervalle fixe : 0.0s (normale, gardée) et 10.0s (uniforme,
        // rejetée par le filtre couleur unie).
        assert_eq!(count, 1);
        let written: Vec<_> = fs::read_dir(&frames_dir)
            .expect("reading frames dir")
            .map(|entry| entry.expect("dir entry").file_name())
            .collect();
        assert_eq!(written.len(), 1);
        assert!(
            written
                .first()
                .expect("one Frame should have been written")
                .to_string_lossy()
                .contains("0.000s"),
            "only the non-uniform Frame at 0.0s should survive"
        );

        let _ = fs::remove_dir_all(&bin_dir);
        let _ = fs::remove_dir_all(&work_dir);
    }

    #[test]
    fn frame_copy_does_not_exceed_disk_budget() {
        let bin_dir = unique_temp_dir("bin-frame-copy-budget");
        write_executable(&bin_dir, "ffmpeg", FAKE_FFMPEG_UNIFORM_CHECK);

        let work_dir = unique_temp_dir("work-frame-copy-budget");
        let source = work_dir.join("retained-frame.jpg");
        fs::write(&source, vec![0_u8; 8193]).expect("writing retained Frame");
        let disk_limit = fs::metadata(&source)
            .expect("reading retained Frame metadata")
            .len();
        let created_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("reading current time")
            .as_secs();
        let budget = ResourceBudget::new(&work_dir, created_at, 60, disk_limit);
        let frames_dir = work_dir.join("frames");
        let interval = [ExtractedFrame {
            path: source,
            timestamp_secs: 0.0,
        }];

        let err = merge_and_write(
            &interval,
            &Screens::default(),
            &frames_dir,
            3,
            bin_dir.as_os_str(),
            Some(&budget),
        )
        .expect_err("copying a retained Frame must respect the disk budget");

        assert!(format!("{err:#}").contains("disk budget"));
        assert!(
            !frames_dir.join("frame-0001-0.000s.jpg").exists(),
            "the over-budget Frame must not be created"
        );
        budget
            .check()
            .expect("the failed copy must leave Capture within its disk budget");

        let _ = fs::remove_dir_all(&bin_dir);
        let _ = fs::remove_dir_all(&work_dir);
    }

    fn written_after_merge(
        label: &str,
        interval: &[(&str, f64)],
        screens: &[(&str, f64)],
        moving: &[f64],
    ) -> Vec<String> {
        let bin_dir = unique_temp_dir(&format!("bin-{label}"));
        write_executable(&bin_dir, "ffmpeg", FAKE_FFMPEG_UNIFORM_CHECK);
        let work_dir = unique_temp_dir(&format!("work-{label}"));
        let extracted = |frames: &[(&str, f64)]| {
            frames
                .iter()
                .map(|(name, timestamp_secs)| {
                    let path = work_dir.join(name);
                    fs::write(&path, b"x").expect("writing fake Frame");
                    ExtractedFrame {
                        path,
                        timestamp_secs: *timestamp_secs,
                    }
                })
                .collect::<Vec<_>>()
        };
        let frames_dir = work_dir.join("frames");
        merge_and_write(
            &extracted(interval),
            &Screens {
                frames: extracted(screens),
                moving: moving.to_vec(),
            },
            &frames_dir,
            3,
            bin_dir.as_os_str(),
            None,
        )
        .expect("merging should succeed");
        let mut names = fs::read_dir(&frames_dir)
            .expect("reading frames dir")
            .map(|entry| {
                let name = entry.expect("dir entry").file_name();
                name.to_string_lossy().into_owned()
            })
            .collect::<Vec<_>>();
        names.sort();
        let _ = fs::remove_dir_all(&bin_dir);
        let _ = fs::remove_dir_all(&work_dir);
        names
    }

    #[test]
    fn a_regular_frame_that_repeats_a_screen_is_dropped() {
        let regular = [("r-1", 0.0), ("r-2", 2.0), ("r-3", 4.0), ("r-4", 6.0)];
        let names = written_after_merge("repeat", &regular, &[("screen", 3.65)], &[4.0]);

        // 0 s est trop loin, 4 s et 6 s montrent déjà autre chose.
        assert_eq!(
            names,
            [
                "frame-0001-0.000s.jpg",
                "frame-0002-3.650s.jpg",
                "frame-0003-4.000s.jpg",
                "frame-0004-6.000s.jpg"
            ]
        );
    }

    #[test]
    fn a_regular_frame_at_the_dedup_window_is_kept() {
        let names = written_after_merge(
            "window",
            &[("at", 1.0), ("inside", 1.01)],
            &[("screen", 4.0)],
            &[],
        );

        assert_eq!(names, ["frame-0001-1.000s.jpg", "frame-0002-4.000s.jpg"]);
    }

    #[test]
    fn a_restless_video_keeps_a_bounded_number_of_frames() {
        let count = |frames: u32| {
            let names = (0..frames)
                .map(|rank| format!("r-{rank}"))
                .collect::<Vec<_>>();
            let regular = names
                .iter()
                .zip(0_u32..)
                .map(|(name, rank)| (name.as_str(), f64::from(rank)))
                .collect::<Vec<_>>();
            written_after_merge("restless", &regular, &[], &[]).len()
        };

        assert_eq!(count(40), 40);
        assert_eq!(count(41), 40);
    }

    /// Sept écrans sombres d'1,5 s, chacun avec son bloc clair, lus par le vrai `ffmpeg`.
    fn times_of_seven_screens(label: &str, fade_secs: f64) -> Vec<f64> {
        let work_dir = unique_temp_dir(label);
        let input = work_dir.join("reel.mp4");
        let screens = [20, 90, 160, 230, 300, 370, 440]
            .iter()
            .enumerate()
            .map(|(rank, top)| {
                format!(
                    "color=c=0x101010:s=320x568:r=30:d={},drawbox=x=40:y={top}:w=60:h=40:c=0xa0a0a0:t=fill[s{rank}]",
                    1.5 + fade_secs,
                )
            })
            .collect::<Vec<_>>()
            .join(";");
        let joined = if fade_secs > 0.0 {
            let fades = (1_u32..7)
                .zip(["s0", "f1", "f2", "f3", "f4", "f5"])
                .map(|(rank, previous)| {
                    let offset = 1.5 * f64::from(rank);
                    format!(
                        "[{previous}][s{rank}]xfade=duration={fade_secs}:offset={offset}[f{rank}]"
                    )
                })
                .collect::<Vec<_>>()
                .join(";");
            format!("{fades};[f6]null[out]")
        } else {
            "[s0][s1][s2][s3][s4][s5][s6]concat=n=7:v=1[out]".to_string()
        };
        let made = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-filter_complex"])
            .arg(format!("{screens};{joined}"))
            .args(["-map", "[out]", "-c:v", "mpeg4", "-q:v", "2"])
            .arg(&input)
            .output()
            .expect("launching ffmpeg");
        assert!(
            made.status.success(),
            "{}",
            String::from_utf8_lossy(&made.stderr)
        );
        let frames_dir = work_dir.join("frames");
        let params = FrameExtractionParams {
            scene_threshold: 0.05,
            ..params()
        };
        extract_frames_with_path(
            &input,
            &work_dir.join("tmp"),
            &frames_dir,
            params,
            &std::env::var_os("PATH").expect("PATH"),
        )
        .expect("extraction should succeed");
        let times = fs::read_dir(&frames_dir)
            .expect("reading frames dir")
            .map(|entry| {
                let name = entry.expect("dir entry").file_name();
                let name = name.to_string_lossy();
                let (_, time) = name.rsplit_once('-').expect("frame time");
                time.trim_end_matches("s.jpg")
                    .parse::<f64>()
                    .expect("frame time")
            })
            .collect();
        let _ = fs::remove_dir_all(&work_dir);
        times
    }

    #[test]
    fn a_fast_reel_keeps_every_screen() {
        for (label, fade_secs) in [("cuts", 0.0), ("fades", 0.3)] {
            let times = times_of_seven_screens(label, fade_secs);
            for rank in 0_u32..7 {
                let start = f64::from(rank) * 1.5;
                let shown = start + fade_secs..start + 1.5;
                assert!(
                    times.iter().any(|time| shown.contains(time)),
                    "{label}: screen {rank} is missing from {times:?}"
                );
            }
            assert!(times.len() <= 10, "{label}: {times:?}");
        }
    }

    #[test]
    fn a_clip_of_uniform_frames_keeps_one_frame() {
        // Le faux `ffmpeg` déclare unie toute image nommée `frame-000002`.
        let names = written_after_merge("uniform", &[("frame-000002.jpg", 0.0)], &[], &[]);

        assert_eq!(names, ["frame-0001-0.000s.jpg"]);
    }

    #[test]
    fn a_short_video_is_read_more_closely() {
        let near =
            |duration, expected: f64| (interval_secs(duration, params()) - expected).abs() < 1e-9;

        assert!(near(Some(4.0), 2.0));
        assert!(near(Some(48.0), 3.0));
        assert!(near(Some(600.0), 10.0));
        assert!(near(None, 10.0));
    }

    type Frame = (String, Option<f64>);

    fn frame(media: u32, index: usize, secs: f64) -> Frame {
        (
            format!("extraction-media-{media}-frame-{index:04}"),
            Some(secs),
        )
    }

    fn read(images: &[Frame]) -> Vec<Frame> {
        let shots = images
            .iter()
            .map(|(id, time)| (id.as_str(), *time))
            .collect::<Vec<_>>();
        sampled(&shots, MAX_READ_IMAGES)
            .into_iter()
            .filter_map(|position| images.get(position).cloned())
            .collect()
    }

    fn times(images: &[Frame]) -> Vec<f64> {
        images.iter().filter_map(|(_, time)| *time).collect()
    }

    #[test]
    fn a_burst_does_not_hide_the_rest_of_the_video() {
        let burst = (0_u32..40).map(|rank| f64::from(rank).mul_add(0.05, 10.0));
        let regular = (0_u32..10).map(|rank| f64::from(rank) * 10.0);
        let mut instants = burst.chain(regular).collect::<Vec<_>>();
        instants.sort_by(f64::total_cmp);
        let inputs = instants
            .iter()
            .enumerate()
            .map(|(index, secs)| frame(0, index, *secs))
            .collect::<Vec<_>>();
        let kept = times(&read(&inputs));

        assert_eq!(kept.len(), MAX_READ_IMAGES);
        assert!(kept.is_sorted());
        for tens in 0_u32..10 {
            let secs = f64::from(tens) * 10.0;
            assert!(
                kept.iter().any(|kept| (kept - secs).abs() < 1.0),
                "{secs} s is missing from {kept:?}"
            );
        }
    }

    #[test]
    fn every_clip_keeps_an_image_next_to_a_long_one() {
        let mut inputs = (0_u32..60)
            .zip(0..)
            .map(|(secs, index)| frame(0, index, f64::from(secs)))
            .collect::<Vec<_>>();
        inputs.extend((1..9).map(|media| frame(media, 0, 0.0)));
        let kept = read(&inputs);

        assert_eq!(kept.len(), MAX_READ_IMAGES);
        for media in 0..9 {
            let id = format!("extraction-media-{media}");
            assert!(kept.iter().any(|(image, _)| media_id(image) == id), "{id}");
        }
        assert_eq!(times(&kept).first(), Some(&0.0));
        assert!(times(&kept).contains(&59.0));
    }

    #[test]
    fn more_media_than_the_limit_are_spread_over_the_post() {
        let inputs = (0..20)
            .map(|media| frame(media, 0, 0.0))
            .collect::<Vec<_>>();
        let kept = read(&inputs);

        assert_eq!(kept.len(), MAX_READ_IMAGES);
        assert_eq!(
            kept.last().map(|(image, _)| media_id(image)),
            Some("extraction-media-19")
        );
    }
}
