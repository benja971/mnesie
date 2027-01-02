//! Choix des Frames d'une vidéo courte : une par écran, même montré une demi-seconde.
//!
//! Entre deux mouvements, l'image se pose : c'est là que chaque écran est pris, net et
//! complet. Une image qui en répète une autre est écartée, ce qui arrive surtout dans une
//! vidéo filmée, où tout bouge sans que rien ne change. Des instants réguliers complètent,
//! pour ce qui défile sans jamais se poser.
//!
//! Les seuils ont été réglés sur trois vrais reels, deux d'interface et un filmé, dont les
//! écrans ont été relevés à la main.

use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

use super::screens::{LONG_SECS, MAX_KEPT, look_at};
use super::{
    ExtractedFrame, FrameExtractionParams, ScreenReading, interval_secs, run_output, spread,
};
use crate::resource::ResourceBudget;

/// Images comparées par seconde.
const RATE: u32 = 10;
/// Vignette comparée, et côté de ses carreaux.
const WIDTH: usize = 90;
const HEIGHT: usize = 160;
const TILE: usize = 10;
/// Écart moyen de gris d'un carreau, sur 255, au-dessus duquel il a changé.
const CHANGED_TILE: u32 = 12;
/// Une image se pose quand elle bouge moins que ses voisines, jusqu'à cette distance.
const NEIGHBOURS: usize = 2;
/// Part de carreaux changés, en pour cent, jusqu'à laquelle deux images montrent le même
/// écran : une personne qui parle en change jusqu'à 38, un autre écran au moins 44.
const SAME_SCREEN: usize = 40;
/// La même part, pour deux images proches que rien de soudain ne sépare : un zoom en change
/// beaucoup, une page qui défile encore plus.
const SAME_SHOT: usize = 70;
/// Un changement net dépasse de loin le mouvement autour de lui. Il sépare deux écrans
/// presque pareils, comme une liste repliée ou deux footers sombres.
const SHARP: f64 = 4.0;
/// Mouvement, en pour cent, sous lequel un changement est du bruit ou un curseur.
const MIN_SHARP: f64 = 0.5;
/// Un fondu étale le changement sur une demi-seconde : c'est alors la somme qui compte.
const FADE: usize = 5;
const MIN_FADE: f64 = 1.0;
/// [`SHARP`], pour la somme de ces images.
const SHARP_FADE: f64 = 20.0;
/// Mouvement à partir duquel un écran peut être pris en pleine animation. Il laisse alors sa
/// place à une image du même écran bien plus calme.
const ANIMATED: f64 = 0.5;
const CALMER: f64 = 0.3;
/// Bruit de compression d'une image fixe.
const NOISE: f64 = 0.1;
/// Au-delà, une image qui se répète est gardée : elle situe la suite de la vidéo.
const MIN_MEMORY_SECS: f64 = 4.0;

/// Une image de la vidéo réduite, comparée à la précédente.
struct Picture {
    /// Score `scene` de ffmpeg : un changement soudain.
    suddenness: f64,
    /// Part de l'image qui a changé, en pour cent.
    motion: f64,
    thumbnail: Vec<u8>,
}

/// Les Frames à garder, dans l'ordre.
pub(super) fn extract(
    input: &Path,
    tmp_dir: &Path,
    duration: Option<f64>,
    params: FrameExtractionParams,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<Vec<ExtractedFrame>> {
    let directory = tmp_dir.join("frames-screens");
    fs::create_dir_all(&directory)
        .with_context(|| format!("creating temporary directory {}", directory.display()))?;
    let pictures = pictures(input, &directory, path_env, budget)?;
    let mut times = chosen(&pictures, interval_secs(duration, params), params)
        .into_iter()
        .map(time_of)
        .collect::<Vec<_>>();
    if times.len() > MAX_KEPT {
        let mut kept = spread(&times, MAX_KEPT);
        kept.sort_unstable();
        times = kept
            .into_iter()
            .filter_map(|position| times.get(position).copied())
            .collect();
    }
    // Une vidéo d'une image ou deux est trop courte pour être comparée.
    if times.is_empty() {
        times.push(0.0);
    }
    let shots = times
        .into_iter()
        .enumerate()
        .map(|(rank, time)| ExtractedFrame {
            path: directory.join(format!("screen-{rank:04}.jpg")),
            timestamp_secs: time,
        })
        .collect();
    Ok(
        look_at(input, shots, ScreenReading::Denied, path_env, budget)?
            .into_iter()
            .map(|screen| screen.frame)
            .collect(),
    )
}

/// Réduit la vidéo et compare chaque image à la précédente.
fn pictures(
    input: &Path,
    directory: &Path,
    path_env: &OsStr,
    budget: Option<&ResourceBudget<'_>>,
) -> Result<Vec<Picture>> {
    // Des noms relatifs : `:` et `'` ont un sens dans un filtre.
    const LOG: &str = "motion.txt";
    const THUMBNAILS: &str = "thumbnails.gray";
    let input = input
        .canonicalize()
        .with_context(|| format!("resolving {}", input.display()))?;
    let mut command = Command::new("ffmpeg");
    command
        .env("PATH", path_env)
        .current_dir(directory)
        .args(["-v", "error", "-y", "-i"])
        .arg(input)
        .args(["-map", "0:v:0", "-vf"])
        .arg(format!(
            "fps={RATE},scale=480:-2,select='gte(scene,0)',scdet=threshold=100,\
             metadata=print:file={LOG},scale={WIDTH}:{HEIGHT},format=gray"
        ))
        // Une durée inconnue peut cacher une vidéo sans fin.
        .args(["-t", &LONG_SECS.to_string(), "-f", "rawvideo", THUMBNAILS]);
    let output = run_output(&mut command, budget).context("failed to launch `ffmpeg`")?;
    if !output.status.success() {
        bail!(
            "`ffmpeg` failed to compare the images: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let log = directory.join(LOG);
    if !log.exists() {
        return Ok(Vec::new());
    }
    let log = fs::read_to_string(&log).context("reading image motion")?;
    let thumbnails = fs::read(directory.join(THUMBNAILS)).context("reading thumbnails")?;
    Ok(parsed(&log, &thumbnails))
}

fn parsed(log: &str, thumbnails: &[u8]) -> Vec<Picture> {
    let values = |key: &str| {
        log.lines()
            .filter_map(|line| line.strip_prefix(key)?.trim().parse::<f64>().ok())
            .collect::<Vec<_>>()
    };
    values("lavfi.scene_score=")
        .into_iter()
        .zip(values("lavfi.scd.mafd="))
        .zip(thumbnails.chunks_exact(WIDTH.saturating_mul(HEIGHT)))
        .map(|((suddenness, motion), thumbnail)| Picture {
            suddenness,
            motion,
            thumbnail: thumbnail.to_vec(),
        })
        .collect()
}

fn time_of(position: usize) -> f64 {
    u32::try_from(position).map_or(0.0, |position| f64::from(position) / f64::from(RATE))
}

/// Positions des images à garder, dans l'ordre.
fn chosen(pictures: &[Picture], interval: f64, params: FrameExtractionParams) -> Vec<usize> {
    let memory = MIN_MEMORY_SECS.max(interval * 2.0);
    let window = f64::from(params.dedup_window_secs);
    let mut kept: Vec<usize> = Vec::new();
    for position in settled(pictures) {
        let same = kept
            .iter_mut()
            .rfind(|other| is_repeated(pictures, **other, position, memory));
        match same {
            None => kept.push(position),
            Some(other) => {
                let moving = unrest(pictures, *other);
                if moving >= ANIMATED && unrest(pictures, position) <= CALMER * moving {
                    *other = position;
                }
            }
        }
    }
    let regular = (0_u32..)
        .map(|rank| f64::from(rank) * interval)
        .map_while(|time| (0..pictures.len()).find(|position| time_of(*position) >= time));
    for position in regular {
        if !kept.iter().any(|other| {
            is_repeated(pictures, *other, position, memory)
                || is_same_shot(pictures, *other, position, window, params.scene_threshold)
        }) {
            kept.push(position);
        }
    }
    kept.sort_unstable();
    kept
}

/// Mouvement autour d'une image : en y arrivant, et en la quittant.
fn unrest(pictures: &[Picture], position: usize) -> f64 {
    pictures
        .iter()
        .skip(position)
        .take(2)
        .map(|picture| picture.motion)
        .fold(0.0, f64::max)
}

/// Les images plus calmes que leurs voisines. D'un écran fixe, la dernière : il est complet.
fn settled(pictures: &[Picture]) -> Vec<usize> {
    let unrest = (0..pictures.len())
        .map(|position| unrest(pictures, position))
        .collect::<Vec<_>>();
    unrest
        .iter()
        .enumerate()
        .filter(|(position, own)| {
            let first = position.saturating_sub(NEIGHBOURS);
            let count = position
                .saturating_sub(first)
                .saturating_add(NEIGHBOURS)
                .saturating_add(1);
            let goes_on = unrest
                .get(position.saturating_add(1))
                .is_some_and(|next| next <= *own);
            !goes_on
                && unrest
                    .iter()
                    .skip(first)
                    .take(count)
                    .all(|other| other >= *own)
        })
        // ffmpeg ne sait pas toujours revenir sur la toute dernière image.
        .map(|(position, _)| position.min(pictures.len().saturating_sub(2)))
        .collect()
}

/// Ce qui change entre deux images, la première exclue.
fn between(pictures: &[Picture], left: usize, right: usize) -> &[Picture] {
    let (first, last) = (left.min(right), left.max(right));
    pictures
        .get(first.saturating_add(1)..=last)
        .unwrap_or_default()
}

fn secs_between(left: usize, right: usize) -> f64 {
    time_of(left.abs_diff(right))
}

/// Deux images du même écran, même si une personne bouge devant.
fn is_repeated(pictures: &[Picture], left: usize, right: usize, memory: f64) -> bool {
    secs_between(left, right) <= memory
        && !is_separated(pictures, left, right)
        && changed_tiles(pictures, left, right) <= SAME_SCREEN
}

/// Un changement net, soudain ou en fondu, sépare-t-il deux images ?
fn is_separated(pictures: &[Picture], left: usize, right: usize) -> bool {
    let motions = between(pictures, left, right)
        .iter()
        .map(|picture| picture.motion)
        .collect::<Vec<_>>();
    let sudden = motions.iter().copied().fold(0.0, f64::max);
    let faded = motions
        .windows(FADE)
        .map(|motions| motions.iter().sum())
        .fold(0.0, f64::max);
    let around = unrest(pictures, left).max(unrest(pictures, right));
    (sudden >= MIN_SHARP && sudden >= SHARP * around.max(NOISE))
        || (faded >= MIN_FADE && faded >= SHARP_FADE * around)
}

/// Deux images d'un même plan, comme le début et la fin d'un zoom lent.
fn is_same_shot(
    pictures: &[Picture],
    left: usize,
    right: usize,
    window: f64,
    threshold: f64,
) -> bool {
    secs_between(left, right) < window
        && between(pictures, left, right)
            .iter()
            .all(|picture| picture.suddenness <= threshold)
        && changed_tiles(pictures, left, right) <= SAME_SHOT
}

/// Part des carreaux qui diffèrent entre deux vignettes, en pour cent.
fn changed_tiles(pictures: &[Picture], left: usize, right: usize) -> usize {
    let (Some(left), Some(right)) = (pictures.get(left), pictures.get(right)) else {
        return 100;
    };
    let columns = WIDTH.div_ceil(TILE);
    let mut tiles = vec![(0_u32, 0_u32); columns.saturating_mul(HEIGHT.div_ceil(TILE))];
    for (row, (left, right)) in left
        .thumbnail
        .chunks(WIDTH)
        .zip(right.thumbnail.chunks(WIDTH))
        .enumerate()
    {
        let line = tiles
            .iter_mut()
            .skip((row / TILE).saturating_mul(columns))
            .take(columns);
        for ((sum, count), (left, right)) in line.zip(left.chunks(TILE).zip(right.chunks(TILE))) {
            for (left, right) in left.iter().zip(right) {
                *sum = sum.saturating_add(u32::from(left.abs_diff(*right)));
                *count = count.saturating_add(1);
            }
        }
    }
    let changed = tiles
        .iter()
        .filter(|(sum, count)| *sum > count.saturating_mul(CHANGED_TILE))
        .count();
    changed
        .saturating_mul(100)
        .checked_div(tiles.len())
        .unwrap_or(100)
}

#[cfg(test)]
mod tests {
    use super::{HEIGHT, Picture, TILE, WIDTH, changed_tiles, chosen, parsed, settled};
    use crate::frames::{FrameExtractionParams, ScreenReading};

    /// Une vignette dont les premières lignes de carreaux sont claires.
    fn thumbnail(bright_rows: usize) -> Vec<u8> {
        let bright = bright_rows.saturating_mul(TILE).saturating_mul(WIDTH);
        (0..WIDTH.saturating_mul(HEIGHT))
            .map(|pixel| if pixel < bright { 200 } else { 20 })
            .collect()
    }

    /// Une image par élément : ce qui a bougé, et les lignes claires de sa vignette.
    fn pictures(images: &[(f64, usize)]) -> Vec<Picture> {
        images
            .iter()
            .map(|(motion, rows)| Picture {
                suddenness: motion / 100.0,
                motion: *motion,
                thumbnail: thumbnail(*rows),
            })
            .collect()
    }

    fn kept(images: &[(f64, usize)]) -> Vec<usize> {
        let params = FrameExtractionParams {
            interval_secs: 10,
            scene_threshold: 0.05,
            dedup_window_secs: 3,
            reading: ScreenReading::Denied,
        };
        chosen(&pictures(images), 2.0, params)
    }

    fn repeated(image: (f64, usize), count: usize) -> Vec<(f64, usize)> {
        vec![image; count]
    }

    #[test]
    fn a_still_screen_is_taken_last_before_it_changes() {
        let mut images = repeated((0.0, 0), 6);
        images.push((60.0, 16));
        images.extend(repeated((0.0, 16), 5));
        assert_eq!(settled(&pictures(&images)), [4, 10]);
        assert_eq!(kept(&images), [4, 10]);
    }

    #[test]
    fn a_sharp_change_separates_two_screens_that_look_alike() {
        // Une seule ligne de carreaux sur seize change.
        let screens = |motion| {
            let mut images = repeated((0.0, 1), 6);
            images.push((motion, 2));
            images.extend(repeated((0.0, 2), 5));
            kept(&images).len()
        };
        assert_eq!(screens(0.5), 2);
        assert_eq!(screens(0.49), 1);
    }

    #[test]
    fn a_fade_between_dark_screens_separates_them() {
        let screens = |motion| {
            let mut images = repeated((0.0, 1), 6);
            images.extend(repeated((motion, 2), 4));
            images.extend(repeated((0.0, 2), 6));
            kept(&images).len()
        };
        assert_eq!(screens(0.25), 2);
        assert_eq!(screens(0.24), 1);
    }

    #[test]
    fn gestures_in_a_filmed_shot_do_not_make_new_screens() {
        let gestures = |moved| {
            (0..40)
                .map(|image| {
                    let motion = if image % 5 == 0 { 2.0 } else { 4.0 };
                    (motion, if image < 20 { 0 } else { moved })
                })
                .collect::<Vec<_>>()
        };
        // 6 lignes de carreaux sur 16 font 37 %, 7 en font 43.
        assert_eq!(kept(&gestures(6)).len(), 1);
        assert!(kept(&gestures(7)).len() > 1);
    }

    #[test]
    fn a_screen_caught_while_it_appears_is_taken_once_complete() {
        let screen = |pause| {
            let mut images = repeated((9.0, 0), 4);
            images.extend(repeated((pause, 0), 2));
            images.extend(repeated((1.5, 1), 4));
            images.extend(repeated((0.1, 1), 5));
            kept(&images)
        };
        assert_eq!(screen(0.5), [13]);
        assert_eq!(screen(0.4), [4]);
    }

    #[test]
    fn a_page_that_never_settles_keeps_regular_images() {
        // Le mouvement ne fait que croître : aucune image n'est plus calme que la suivante.
        let images = (0_u32..=20)
            .map(|image| {
                let rows = if image < 20 { 0 } else { 16 };
                (f64::from(image) * 0.1, rows)
            })
            .collect::<Vec<_>>();
        assert_eq!(kept(&images), [0, 20]);
    }

    #[test]
    fn a_repeated_screen_is_kept_again_after_a_while() {
        let apart = |images| {
            let mut video = repeated((1.0, 0), images);
            video.extend(repeated((1.0, 0), 1));
            kept(&video).len()
        };
        assert_eq!(apart(40), 1);
        assert!(apart(90) > 1);
    }

    #[test]
    fn tiles_are_counted_in_percent() {
        let images = pictures(&[(0.0, 0), (0.0, 16), (0.0, 8)]);
        assert_eq!(changed_tiles(&images, 0, 0), 0);
        assert_eq!(changed_tiles(&images, 0, 1), 100);
        assert_eq!(changed_tiles(&images, 0, 2), 50);
        assert_eq!(changed_tiles(&images, 0, 3), 100);
    }

    #[test]
    fn a_log_cut_short_keeps_the_complete_images() {
        let log = "frame:0 pts:0 pts_time:0\nlavfi.scene_score=0.012\nlavfi.scd.mafd=1.405\n\
                   frame:1 pts:1 pts_time:0.1\nlavfi.scene_score=0.5\n";
        let read = parsed(log, &[thumbnail(0), thumbnail(1)].concat());
        assert_eq!(read.len(), 1);
        assert!(
            read.iter().all(|image| (image.motion - 1.405).abs() < 1e-9
                && (image.suddenness - 0.012).abs() < 1e-9)
        );
        assert!(parsed(log, &[]).is_empty());
        assert!(kept(&[]).is_empty());
    }
}
