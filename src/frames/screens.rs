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
const COMPARED: &str =
    "fps=5,scale=480:-2,select='gte(scene,0)',scdet=threshold=100,metadata=print:file=";
const LONG_THRESHOLD: f64 = 0.05;
/// Part de l'image qui a changé, en pour cent, au-dessus du bruit de compression d'une
/// image fixe. Le score `scene`, lui, ignore un défilement régulier.
const MOVING: f64 = 0.1;
/// Entre deux écrans sombres, un fondu change peu l'image : il compte dès cette somme s'il
/// est bref et entouré d'images fixes, ce qui n'arrive pas dans une vidéo filmée.
const FADE: f64 = 1.0;
const MAX_FADE_SECS: f64 = 1.0;
/// Recul avant un changement : la vidéo réduite ne le situe qu'à 0,2 seconde près.
const BEFORE_CHANGE_SECS: f64 = 0.35;
/// Un écran qui change plus tôt est en pleine animation.
const SETTLED_SECS: f64 = 1.0;
/// Une vidéo courte enchaîne ses écrans plus vite. Assez long pour que le recul avant un
/// changement ne retombe pas sur l'écran précédent.
const SHORT_SETTLED_SECS: f64 = 0.5;
/// Mots nouveaux qu'un écran doit apporter pour être gardé pour son texte.
const MIN_NEW_WORDS: usize = 3;

/// Une image de la vidéo réduite, comparée à la précédente.
struct Step {
    time: f64,
    /// Score `scene` de ffmpeg : un changement soudain.
    score: f64,
    /// Part de l'image qui a changé, en pour cent.
    difference: f64,
}

/// Les écrans d'une vidéo courte, et les instants où l'image bouge, même peu.
#[derive(Default)]
pub(super) struct Screens {
    pub(super) frames: Vec<ExtractedFrame>,
    pub(super) moving: Vec<f64>,
}

impl Screens {
    pub(super) fn moved_between(&self, left: f64, right: f64) -> bool {
        let (start, end) = (left.min(right), left.max(right));
        self.moving.iter().any(|time| *time > start && *time <= end)
    }
}

/// Chaque écran d'une vidéo courte, complet et même bref. Le dernier manque si la durée
/// est inconnue : la passe à intervalle régulier s'en charge.
pub(super) fn every_screen(
    input: &Path,
    tmp_dir: &Path,
    duration: Option<f64>,
    threshold: f64,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<Screens> {
    let directory = tmp_dir.join("frames-screens");
    fs::create_dir_all(&directory)
        .with_context(|| format!("creating temporary directory {}", directory.display()))?;
    let mut steps = steps(input, &directory, path_env, budget)?;
    steps.retain(|step| step.difference > MOVING);
    let changes = screen_changes(&steps, threshold);
    let mut times = settled(&changes, SHORT_SETTLED_SECS);
    // Sans changement, l'intervalle régulier suffit.
    if let (Some(duration), Some(last)) = (duration, changes.last())
        && duration - last >= SHORT_SETTLED_SECS
    {
        times.push(duration - BEFORE_CHANGE_SECS);
    }
    // Une vidéo très hachée en a des centaines : inutile d'en extraire plus que de gardées.
    if times.len() > MAX_KEPT {
        let mut chosen = spread(&times, MAX_KEPT);
        chosen.sort_unstable();
        times = chosen
            .into_iter()
            .filter_map(|position| times.get(position).copied())
            .collect();
    }
    let frames = look_at(
        input,
        shots(&directory, times),
        ScreenReading::Denied,
        path_env,
        budget,
    )?
    .into_iter()
    .map(|screen| screen.frame)
    .collect();
    Ok(Screens {
        frames,
        moving: steps.iter().map(|step| step.time).collect(),
    })
}

/// Parmi les instants où l'image bouge, ceux où l'écran change : tout changement franc, et
/// les fondus discrets.
fn screen_changes(steps: &[Step], threshold: f64) -> Vec<f64> {
    steps
        .chunk_by(|left, right| right.time - left.time < SHORT_SETTLED_SECS)
        .flat_map(|burst| {
            let lasted = match (burst.first(), burst.last()) {
                (Some(first), Some(last)) => last.time - first.time,
                _ => 0.0,
            };
            let is_fade = lasted <= MAX_FADE_SECS
                && burst.iter().map(|step| step.difference).sum::<f64>() >= FADE;
            burst
                .iter()
                .filter(move |step| is_fade || step.score > threshold)
                .map(|step| step.time)
        })
        .collect()
}

fn shots(directory: &Path, times: Vec<f64>) -> Vec<ExtractedFrame> {
    times
        .into_iter()
        .enumerate()
        .map(|(rank, time)| ExtractedFrame {
            path: directory.join(format!("screen-{rank:04}.jpg")),
            timestamp_secs: time,
        })
        .collect()
}

struct Screen {
    frame: ExtractedFrame,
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
    let changes = steps(input, &directory, path_env, budget)?
        .iter()
        .filter(|step| step.score > LONG_THRESHOLD)
        .map(|step| step.time)
        .collect::<Vec<_>>();
    let shots = shots(&directory, moments(&changes, duration));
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
fn look_at(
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

/// Compare chaque image à la précédente, dans une version réduite de la vidéo.
fn steps(
    input: &Path,
    directory: &Path,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<Vec<Step>> {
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
        .arg(format!("{COMPARED}{LOG}"))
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
    Ok(parse_steps(
        &fs::read_to_string(&log).context("reading screen changes")?,
    ))
}

/// Le journal donne l'instant de chaque image, puis ses écarts à la précédente.
fn parse_steps(log: &str) -> Vec<Step> {
    let values = |key: &str| {
        log.lines()
            .filter_map(|line| line.strip_prefix(key)?.trim().parse::<f64>().ok())
            .collect::<Vec<_>>()
    };
    parse_showinfo_timestamps(log)
        .into_iter()
        .zip(values("lavfi.scene_score="))
        .zip(values("lavfi.scd.mafd="))
        .map(|((time, score), difference)| Step {
            time,
            score,
            difference,
        })
        .collect()
}

/// L'instant juste avant chaque changement, pour les écrans restés au moins `settled_secs`.
fn settled(changes: &[f64], settled_secs: f64) -> Vec<f64> {
    std::iter::once(&0.0)
        .chain(changes)
        .zip(changes)
        .filter(|(previous, change)| *change - *previous >= settled_secs)
        .map(|(_, change)| change - BEFORE_CHANGE_SECS)
        .collect()
}

/// Instants à regarder : chaque écran stable juste avant qu'il change, puis des instants
/// réguliers là où rien ne bouge.
fn moments(changes: &[f64], duration: f64) -> Vec<f64> {
    let last = (duration - 0.5).max(0.0);
    let changes = changes
        .iter()
        .copied()
        .filter(|change| *change < duration)
        .collect::<Vec<_>>();
    let mut moments = settled(&changes, SETTLED_SECS);
    let previous = changes.last().copied().unwrap_or(0.0);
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
    use super::{
        MAX_CANDIDATES, Step, farthest, moments, most_telling, parse_steps, screen_changes,
        settled, words,
    };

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

    fn steps(steps: &[(f64, f64, f64)]) -> Vec<Step> {
        steps
            .iter()
            .map(|(time, score, difference)| Step {
                time: *time,
                score: *score,
                difference: *difference,
            })
            .collect()
    }

    #[test]
    fn a_screen_is_settled_from_half_a_second() {
        let times = settled(&[0.5, 0.9, 2.0], 0.5);
        assert_eq!(times.len(), 2, "{times:?}");
        assert!(is_near(&times, 0.15), "{times:?}");
        assert!(is_near(&times, 1.65), "{times:?}");
    }

    #[test]
    fn a_faint_fade_changes_the_screen_but_filmed_motion_does_not() {
        let fade = [(1.6, 0.01, 0.5), (1.8, 0.01, 0.5)];
        assert_eq!(screen_changes(&steps(&fade), 0.05), [1.6, 1.8]);
        let fainter = [(1.6, 0.01, 0.5), (1.8, 0.01, 0.49)];
        assert!(screen_changes(&steps(&fainter), 0.05).is_empty());
        // Ça bouge sans arrêt : seule la coupe franche compte.
        let filmed = (1_u32..20)
            .map(|rank| {
                let score = if rank == 10 { 0.4 } else { 0.02 };
                (f64::from(rank) * 0.2, score, 3.0)
            })
            .collect::<Vec<_>>();
        assert_eq!(screen_changes(&steps(&filmed), 0.05), [2.0]);
    }

    #[test]
    fn the_comparison_log_gives_a_time_and_two_differences() {
        let log = "frame:0    pts:0       pts_time:0.2\nlavfi.scene_score=0.012\n\
                   lavfi.scd.mafd=1.405\nlavfi.scd.score=1.1\n";
        let read = parse_steps(log)
            .iter()
            .map(|step| (step.time, step.score, step.difference))
            .collect::<Vec<_>>();
        assert_eq!(read, [(0.2, 0.012, 1.405)]);
        assert!(parse_steps("frame:0 pts:0 pts_time:0.2\n").is_empty());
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
