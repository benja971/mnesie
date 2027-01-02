//! Choix des Frames d'une longue vidéo.
//!
//! À intervalle régulier, une longue vidéo montre surtout des diapositives à moitié
//! dessinées et rate celles qui comptent. Ici, chaque écran est pris juste avant de
//! disparaître, donc complet. Restent ceux qui apportent le plus de texte nouveau,
//! puis des instants réguliers pour les vidéos sans texte.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::thread;

use anyhow::{Context, Result, anyhow, bail};

use super::{
    ExtractedFrame, MAX_READ_IMAGES, ScreenReading, check_budget, is_near_uniform_color,
    parse_showinfo_timestamps, run_output, spread, write_frames,
};
use crate::resource::ResourceBudget;

/// Durée à partir de laquelle une vidéo est longue.
pub(super) const LONG_SECS: f64 = 180.0;
/// Frames gardées : dix lectures de quatre images par le modèle distant.
pub const MAX_KEPT: usize = 40;
/// Écrans comparés : borne le temps passé sur une très longue vidéo.
const MAX_CANDIDATES: usize = 240;
/// Un texte qui s'ajoute à une diapositive change trop peu l'image pour être détecté :
/// l'écran est donc aussi regardé à intervalle régulier, d'au moins cette durée.
const MIN_STEP_SECS: f64 = 5.0;
const MAX_REGULAR: u32 = 120;
/// Écrans lus en même temps.
const READERS: usize = 4;
/// Une vidéo réduite suffit à voir un écran changer, et se lit bien plus vite.
const CHANGES: &str = "fps=5,scale=480:-2,select='gt(scene,0.05)',metadata=print:file=";
/// Recul avant un changement : la vidéo réduite ne le situe qu'à 0,2 seconde près.
const BEFORE_CHANGE_SECS: f64 = 0.35;
/// Un écran qui change plus tôt est en pleine animation.
const SETTLED_SECS: f64 = 1.0;
/// Mots nouveaux qu'un écran doit apporter pour être gardé pour son texte.
const MIN_NEW_WORDS: usize = 3;

pub(super) struct Screen {
    pub(super) frame: ExtractedFrame,
    words: HashSet<String>,
}

pub(super) fn extract(
    input: &Path,
    tmp_dir: &Path,
    frames_dir: &Path,
    duration: f64,
    reading: ScreenReading,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<usize> {
    let directory = tmp_dir.join("frames-screens");
    fs::create_dir_all(&directory)
        .with_context(|| format!("creating temporary directory {}", directory.display()))?;
    let changes = changes(input, &directory, path_env, budget)?;
    let shots = moments(&changes, duration)
        .into_iter()
        .enumerate()
        .map(|(rank, time)| ExtractedFrame {
            path: directory.join(format!("screen-{rank:04}.jpg")),
            timestamp_secs: time,
        })
        .collect::<Vec<_>>();
    let screens = look_at(input, shots, reading, path_env, budget)?;
    let texts = screens
        .iter()
        .map(|screen| &screen.words)
        .collect::<Vec<_>>();
    let mut kept = most_telling(&texts, MAX_KEPT);
    let times = screens
        .iter()
        .map(|screen| screen.frame.timestamp_secs)
        .collect::<Vec<_>>();
    let mut blank = Vec::new();
    while kept.len() < MAX_READ_IMAGES {
        let Some(position) = farthest(&times, &kept, &blank) else {
            break;
        };
        let Some(screen) = screens.get(position) else {
            break;
        };
        if is_near_uniform_color(&screen.frame.path, path_env, budget)? {
            blank.push(position);
        } else {
            kept.push(position);
        }
    }
    if kept.is_empty() {
        kept.extend(screens.len().checked_sub(1).map(|last| last / 2));
    }
    kept.sort_unstable();
    let frames = kept
        .into_iter()
        .filter_map(|position| screens.get(position))
        .map(|screen| &screen.frame)
        .collect::<Vec<_>>();
    write_frames(&frames, frames_dir, budget)
}

/// Extrait et lit les écrans, plusieurs en même temps : ce serait sinon le plus long de
/// la Capture. Rend ceux que la vidéo contient, dans l'ordre.
#[expect(
    clippy::needless_collect,
    reason = "tous les fils partent avant d'attendre le premier"
)]
pub(super) fn look_at(
    input: &Path,
    shots: Vec<ExtractedFrame>,
    reading: ScreenReading,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<Vec<Screen>> {
    let look = |frame: ExtractedFrame| -> Result<Option<Screen>> {
        if !extract_at(input, frame.timestamp_secs, &frame.path, path_env, budget)? {
            return Ok(None);
        }
        let words = match reading {
            ScreenReading::Allowed => words_on(&frame.path, path_env, budget)?,
            ScreenReading::Denied => HashSet::new(),
        };
        Ok(Some(Screen { frame, words }))
    };
    let queue = Mutex::new(shots.into_iter());
    let next = || {
        queue
            .lock()
            .map_err(|_| anyhow!("reading screens stopped"))
            .map(|mut shots| shots.next())
    };
    let read_all = || -> Result<Vec<Screen>> {
        let mut screens = Vec::new();
        while let Some(shot) = next()? {
            screens.extend(look(shot)?);
        }
        Ok(screens)
    };
    let mut screens = thread::scope(|scope| {
        let readers = (0..READERS)
            .map(|_| scope.spawn(read_all))
            .collect::<Vec<_>>();
        readers
            .into_iter()
            .map(|reader| {
                reader
                    .join()
                    .map_err(|_| anyhow!("reading screens stopped"))?
            })
            .collect::<Result<Vec<_>>>()
    })?
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    screens.sort_by(|left, right| {
        left.frame
            .timestamp_secs
            .total_cmp(&right.frame.timestamp_secs)
    });
    Ok(screens)
}

/// Instants où l'écran change, d'après une version réduite de la vidéo.
fn changes(
    input: &Path,
    directory: &Path,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<Vec<f64>> {
    // Un nom relatif : `:` et `'` ont un sens dans un filtre. Le journal de ffmpeg, lui,
    // dépasserait la taille permise sur une vidéo très animée.
    const LOG: &str = "changes.txt";
    let input = input
        .canonicalize()
        .with_context(|| format!("resolving {}", input.display()))?;
    let mut command = Command::new("ffmpeg");
    command
        .env("PATH", path_env)
        .current_dir(directory)
        .args(["-v", "error", "-i"])
        .arg(input)
        .args(["-map", "0:v:0", "-vf"])
        .arg(format!("{CHANGES}{LOG}"))
        .args(["-f", "null", "-"]);
    let output = run_output(&mut command, budget).context("failed to launch `ffmpeg`")?;
    if !output.status.success() {
        bail!(
            "`ffmpeg` failed to find screen changes: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let log = directory.join(LOG);
    if !log.exists() {
        return Ok(Vec::new());
    }
    Ok(parse_showinfo_timestamps(
        &fs::read_to_string(&log).context("reading screen changes")?,
    ))
}

/// Instants à regarder : chaque écran stable juste avant qu'il change, puis des instants
/// réguliers là où rien ne bouge.
fn moments(changes: &[f64], duration: f64) -> Vec<f64> {
    let last = (duration - 0.5).max(0.0);
    let mut moments = Vec::new();
    let mut previous = 0.0;
    for change in changes.iter().copied().filter(|change| *change < duration) {
        if change - previous >= SETTLED_SECS {
            moments.push(change - BEFORE_CHANGE_SECS);
        }
        previous = change;
    }
    if last - previous >= SETTLED_SECS || moments.is_empty() {
        moments.push(last);
    }
    let step = (duration / f64::from(MAX_REGULAR)).max(MIN_STEP_SECS);
    let regular = (0..MAX_REGULAR)
        .map(|rank| step * (f64::from(rank) + 0.5))
        .take_while(|time| *time < last)
        .filter(|time| {
            moments
                .iter()
                .all(|moment: &f64| (moment - time).abs() > step / 2.0)
        })
        .collect::<Vec<_>>();
    moments.extend(regular);
    moments.sort_by(f64::total_cmp);
    if moments.len() <= MAX_CANDIDATES {
        return moments;
    }
    let mut chosen = spread(&moments, MAX_CANDIDATES);
    chosen.sort_unstable();
    chosen
        .into_iter()
        .filter_map(|position| moments.get(position).copied())
        .collect()
}

/// Écrit l'image d'un instant. `false` si la vidéo n'en a pas là, comme après sa
/// dernière image.
fn extract_at(
    input: &Path,
    time: f64,
    path: &PathBuf,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<bool> {
    let mut command = Command::new("ffmpeg");
    command
        .env("PATH", path_env)
        .args(["-v", "error", "-y", "-ss", &format!("{time:.3}"), "-i"])
        .arg(input)
        .args(["-map", "0:v:0", "-frames:v", "1"])
        .args(["-pix_fmt", "yuvj420p", "-q:v", "2"])
        .arg(path);
    let output = run_output(&mut command, budget).context("failed to launch `ffmpeg`")?;
    if !output.status.success() {
        bail!(
            "`ffmpeg` failed to extract a Frame: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(path.is_file())
}

/// Mots lus sur une image. Aucun si `tesseract` manque ou échoue : les Frames sont alors
/// prises à instants réguliers, et l'OCR de la Capture dira pourquoi.
fn words_on(
    path: &Path,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<HashSet<String>> {
    let mut command = Command::new("tesseract");
    command
        .env("PATH", path_env)
        // Un seul cœur : `tesseract` va moins vite à plusieurs sur une petite image.
        .env("OMP_THREAD_LIMIT", "1")
        .arg(path)
        .args(["stdout", "--psm", "11"]);
    let output = run_output(&mut command, budget);
    check_budget(budget)?;
    Ok(output
        .ok()
        .filter(|output| output.status.success())
        .map(|output| words(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_default())
}

/// L'instant le plus loin de ceux déjà gardés : il tombe dans le plus grand trou.
fn farthest(times: &[f64], kept: &[usize], blank: &[usize]) -> Option<usize> {
    let distance = |time: f64| {
        kept.iter()
            .filter_map(|position| times.get(*position))
            .map(|other| (other - time).abs())
            .fold(f64::INFINITY, f64::min)
    };
    times
        .iter()
        .enumerate()
        .filter(|(position, _)| !kept.contains(position) && !blank.contains(position))
        .max_by(|(_, left), (_, right)| distance(**left).total_cmp(&distance(**right)))
        .map(|(position, _)| position)
}

/// Mots d'au moins trois lettres, et tout ce qui porte un chiffre.
fn words(text: &str) -> HashSet<String> {
    text.split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| word.chars().count() >= 3 || word.contains(|one: char| one.is_ascii_digit()))
        .map(str::to_lowercase)
        .collect()
}

/// Positions des écrans qui, ensemble, montrent le plus de texte : à chaque tour, celui
/// qui ajoute le plus de mots. Un logo répété ou un schéma encore incomplet n'ajoutent rien.
fn most_telling(texts: &[&HashSet<String>], limit: usize) -> Vec<usize> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut kept = Vec::new();
    while kept.len() < limit {
        let best = texts
            .iter()
            .enumerate()
            .map(|(position, words)| {
                let new = words
                    .iter()
                    .filter(|word| !seen.contains(word.as_str()))
                    .count();
                (new, position)
            })
            // `max_by_key` rend le dernier à égalité : l'écran le plus avancé.
            .max_by_key(|(new, _)| *new)
            .filter(|(new, _)| *new >= MIN_NEW_WORDS);
        let Some((_, position)) = best else {
            break;
        };
        if let Some(words) = texts.get(position) {
            seen.extend(words.iter().map(String::as_str));
        }
        kept.push(position);
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::{MAX_CANDIDATES, farthest, moments, most_telling, words};

    fn is_near(times: &[f64], expected: f64) -> bool {
        times.iter().any(|time| (time - expected).abs() < 0.001)
    }

    #[test]
    fn a_screen_is_taken_complete_just_before_it_changes() {
        // Un écran bouge de 100 à 100,8 s, puis reste jusqu'à 130 s.
        let times = moments(&[100.0, 100.4, 100.8, 130.0], 600.0);
        assert!(is_near(&times, 99.65), "{times:?}");
        assert!(is_near(&times, 129.65), "{times:?}");
        assert!(is_near(&times, 599.5), "{times:?}");
        assert!(!is_near(&times, 100.05), "{times:?}");
        assert!(!is_near(&times, 100.45), "{times:?}");
    }

    #[test]
    fn a_still_or_restless_video_keeps_a_bounded_number_of_moments() {
        let still = moments(&[], 600.0);
        assert_eq!(still.len(), 120);
        assert!(moments(&[], 10_800.0).len() <= MAX_CANDIDATES);
        let restless = (1_u32..2_000)
            .map(|rank| f64::from(rank) * 1.5)
            .collect::<Vec<_>>();
        let times = moments(&restless, 3_000.0);
        assert_eq!(times.len(), MAX_CANDIDATES);
        assert!(times.is_sorted());
    }

    #[test]
    fn regular_screens_fill_the_largest_gaps() {
        let times = (0_u32..=100).map(f64::from).collect::<Vec<_>>();
        // Le texte a déjà fait garder les écrans du début.
        let mut kept = vec![0, 5, 10, 15, 20];
        while kept.len() < 9 {
            kept.extend(farthest(&times, &kept, &[60]));
        }
        assert_eq!(kept.get(5), Some(&100));
        kept.sort_unstable();
        let widest = kept
            .iter()
            .zip(kept.iter().skip(1))
            .map(|(left, right)| right - left)
            .max();
        assert!(widest <= Some(21), "{kept:?}");
        assert!(!kept.contains(&60), "{kept:?}");
        assert_eq!(farthest(&[1.0], &[0], &[]), None);
    }

    #[test]
    fn screens_that_add_no_text_are_dropped() {
        let texts = [
            "Le RAG expliqué en détail",
            "Stock",
            "Stock P-017 quantité 3 Quai A",
            "Le RAG expliqué en détail",
            "La révision 03 fait foi",
        ]
        .map(words);
        let texts = texts.iter().collect::<Vec<_>>();
        let mut kept = most_telling(&texts, 40);
        kept.sort_unstable();
        assert_eq!(kept, [2, 3, 4]);
        assert_eq!(most_telling(&texts, 1).len(), 1);
        assert!(most_telling(&[], 40).is_empty());
    }
}
