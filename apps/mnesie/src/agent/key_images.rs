//! Images clés d'une Source : quelques images différentes, à joindre à sa Fiche.
//!
//! La vidéo est déjà découpée en Frames, dont beaucoup se ressemblent. Chaque image est
//! réduite à une petite vignette grise, puis celle qui apporte le plus à celles déjà prises
//! est ajoutée, tant qu'elle montre autre chose. Les mots lus à l'écran comptent autant que
//! l'aspect : une liste qui se remplit est prise une fois complète, et une personne qui parle
//! passe après l'écran qu'elle montre.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde::Serialize;

use super::{
    ArtifactMetadata, Locator, Manifest, artifact_from_extraction, artifact_from_proof, derive,
    entries, read_json, sha256_bytes, structured_error, write_json,
};
use crate::confine::{self, Network};

/// Vignette comparée, et côté de ses carreaux : une étiquette qui change en remplit un.
const WIDTH: usize = 90;
const HEIGHT: usize = 160;
const TILE: usize = 10;
/// Écart moyen de gris d'un carreau, sur 255, sous lequel deux images montrent la même chose.
/// Au-dessus du bruit de la compression, en dessous d'un mot qui change.
const SAME_TILE: u32 = 12;
/// Ce que vaut l'aspect d'une image sans mot nouveau, en mots.
const LOOK: usize = 2;
/// Les lettres isolées et les paires sont surtout du bruit de lecture.
const WORD: usize = 3;
/// Change quand le choix change, pour ne pas garder les anciens.
const VERSION: u32 = 2;
/// Formats que Claude accepte.
const READABLE: [&str; 4] = ["image/jpeg", "image/png", "image/gif", "image/webp"];

/// Images proposées pour accompagner une Fiche. L'app en joint d'office les premières.
const PICKED: usize = 12;

/// Une image tirée de la Source : une Frame de la vidéo, ou une photo du post.
#[derive(Debug, Serialize)]
pub(super) struct KeyImage {
    pub artifact_id: String,
    /// Média dont elle vient : lui-même pour une photo.
    media_id: String,
    /// Instant dans la vidéo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_secs: Option<f64>,
    /// Chemin sur ce PC, pour la joindre.
    pub path: PathBuf,
    /// Rang parmi les images proposées, la plus utile en premier.
    pub rank: usize,
}

/// Une image réduite, pour la comparer aux autres.
struct Shot {
    size_bytes: u64,
    pixels: Vec<u8>,
    /// Mots lus dedans, s'ils l'ont été.
    words: HashSet<String>,
}

/// Les images de la Source qui montrent des choses différentes, dans son ordre.
pub(super) fn list(capture_id: &str) -> Result<Vec<KeyImage>> {
    let (directory, manifest) = entries::capture(capture_id)?;
    let images = images(&manifest);
    let paths = images
        .iter()
        .map(|image| derive::artifact_path(&directory, image))
        .collect::<Result<Vec<_>>>()?;
    let texts = images
        .iter()
        .map(|image| text_in(&directory, &manifest, image))
        .collect::<Result<Vec<_>>>()?;
    let picked = picked(&images, &paths, &texts)?;
    Ok(images
        .into_iter()
        .zip(paths)
        .enumerate()
        .filter_map(|(position, (image, path))| {
            let rank = picked.iter().position(|kept| *kept == position)?;
            Some(key_image(image, path, rank))
        })
        .collect())
}

/// Les images demandées, dans l'ordre de la demande, même si elles ressemblent à d'autres.
pub(super) fn named(capture_id: &str, artifact_ids: &[String]) -> Result<Vec<KeyImage>> {
    let (directory, manifest) = entries::capture(capture_id)?;
    let images = images(&manifest);
    artifact_ids
        .iter()
        .enumerate()
        .map(|(rank, artifact_id)| {
            let image = images
                .iter()
                .find(|image| image.artifact_id == *artifact_id)
                .ok_or_else(|| {
                    structured_error(
                        "unknown_image",
                        format!("this post has no image named {artifact_id}"),
                    )
                })?;
            let path = derive::artifact_path(&directory, image)?;
            Ok(key_image(image.clone(), path, rank))
        })
        .collect()
}

fn key_image(image: ArtifactMetadata, path: PathBuf, rank: usize) -> KeyImage {
    KeyImage {
        time_secs: match &image.locator {
            Some(Locator::MediaTimestamp { timestamps_secs }) => timestamps_secs.first().copied(),
            _ => None,
        },
        media_id: image
            .proof_artifact_id
            .unwrap_or_else(|| image.artifact_id.clone()),
        artifact_id: image.artifact_id,
        path,
        rank,
    }
}

fn images(manifest: &Manifest) -> Vec<ArtifactMetadata> {
    std::iter::once(&manifest.proof)
        .chain(&manifest.artifacts)
        .map(artifact_from_proof)
        .chain(manifest.extractions.iter().map(artifact_from_extraction))
        .filter(|image| READABLE.contains(&image.mime.as_str()))
        .collect()
}

/// Le texte lu dans une image. Toutes ne sont pas lues.
fn text_in(directory: &Path, manifest: &Manifest, image: &ArtifactMetadata) -> Result<String> {
    let name = format!("{}-ocr", image.artifact_id);
    let Some(text) = manifest
        .extractions
        .iter()
        .find(|extraction| extraction.artifact_id == name)
    else {
        return Ok(String::new());
    };
    let path = derive::artifact_path(directory, &artifact_from_extraction(text))?;
    fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))
}

fn words(text: &str) -> HashSet<String> {
    text.split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| word.chars().count() >= WORD)
        .map(str::to_lowercase)
        .collect()
}

/// Positions des images à joindre. Le choix dure le temps de tout décoder : il est gardé
/// tant que les images de la Capture ne changent pas.
fn picked(images: &[ArtifactMetadata], paths: &[PathBuf], texts: &[String]) -> Result<Vec<usize>> {
    let mut contents = String::new();
    for (image, text) in images.iter().zip(texts) {
        writeln!(
            contents,
            "{} {}",
            image.sha256,
            sha256_bytes(text.as_bytes())
        )?;
    }
    let key = sha256_bytes(format!("{VERSION}\n{contents}").as_bytes());
    let cache = entries::cache_dir("key-images")?.join(format!("{key}.json"));
    if let Ok(known) = read_json(&cache) {
        return Ok(known);
    }
    let picked = distinct(&shots(images, paths, texts)?, PICKED);
    write_json(&cache, &picked)?;
    Ok(picked)
}

/// Réduit toutes les images en un seul appel à `ffmpeg`.
fn shots(images: &[ArtifactMetadata], paths: &[PathBuf], texts: &[String]) -> Result<Vec<Shot>> {
    if images.is_empty() {
        return Ok(Vec::new());
    }
    let mut command = Command::new("ffmpeg");
    command.args(["-nostdin", "-v", "error"]);
    let mut filter = String::new();
    let mut joined = String::new();
    for (index, path) in paths.iter().enumerate() {
        command.arg("-i").arg(path);
        write!(
            filter,
            "[{index}:v]trim=end_frame=1,scale={WIDTH}:{HEIGHT},setsar=1,format=gray[s{index}];"
        )?;
        write!(joined, "[s{index}]")?;
    }
    let count = images.len();
    command
        .arg("-filter_complex")
        .arg(format!("{filter}{joined}concat=n={count}:v=1[out]"))
        .args(["-map", "[out]", "-fps_mode", "passthrough"])
        .args(["-f", "rawvideo", "-pix_fmt", "gray", "-"])
        .stdin(Stdio::null());
    let output = confine::output(&mut command, None, Network::None)?;
    let pixels = output.stdout.chunks_exact(WIDTH.saturating_mul(HEIGHT));
    if !output.status.success() || pixels.len() != count {
        bail!(
            "the key images could not be compared: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(images
        .iter()
        .zip(pixels)
        .zip(texts)
        .map(|((image, pixels), text)| Shot {
            size_bytes: image.size_bytes,
            pixels: pixels.to_vec(),
            words: words(text),
        })
        .collect())
}

/// Écart entre deux vignettes : celui du carreau le plus différent, et la moyenne.
fn gap(left: &[u8], right: &[u8]) -> (u32, u32) {
    let columns = WIDTH.div_ceil(TILE);
    let mut tiles = vec![0_u32; columns.saturating_mul(HEIGHT.div_ceil(TILE))];
    let mut total = 0_u32;
    for (index, (left, right)) in left.iter().zip(right).enumerate() {
        let difference = u32::from(left.abs_diff(*right));
        total = total.saturating_add(difference);
        let column = index.checked_rem(WIDTH).unwrap_or(0) / TILE;
        let row = index.checked_div(WIDTH).unwrap_or(0) / TILE;
        if let Some(tile) = tiles.get_mut(row.saturating_mul(columns).saturating_add(column)) {
            *tile = tile.saturating_add(difference);
        }
    }
    let area = u32::try_from(TILE.saturating_mul(TILE)).unwrap_or(u32::MAX);
    let most = tiles.into_iter().max().unwrap_or(0);
    (most.checked_div(area).unwrap_or(0), total)
}

/// Vrai si `shot` est une étape de `complete` : même écran, avec une partie de son texte.
fn is_step_of(shot: &Shot, complete: &Shot, total: u32) -> bool {
    let area = u32::try_from(shot.pixels.len()).unwrap_or(u32::MAX);
    total < SAME_TILE.saturating_mul(area)
        && !shot.words.is_empty()
        && shot.words.len() < complete.words.len()
        && shot.words.is_subset(&complete.words)
}

/// Positions des images à garder, de la plus utile à la moins utile : à chaque tour, celle qui
/// montre le plus de mots nouveaux et diffère le plus de celles déjà prises. L'écart est
/// adouci : sans cela, un visage clair passe avant tous les écrans sombres. Une image plus
/// légère que la moyenne est floue ou presque vide, prise dans une transition : elle perd des
/// points. Une image lourde n'en gagne pas, car une personne filmée pèse plus qu'un écran.
fn distinct(shots: &[Shot], limit: usize) -> Vec<usize> {
    let mut sizes = shots.iter().map(|shot| shot.size_bytes).collect::<Vec<_>>();
    sizes.sort_unstable();
    let usual = sizes.get(sizes.len() / 2).copied().unwrap_or(0);
    let mut kept = Vec::new();
    let mut read = HashSet::new();
    let mut waiting = shots
        .iter()
        .enumerate()
        .map(|(position, shot)| (position, shot, (u32::MAX, u32::MAX)))
        .collect::<Vec<_>>();
    while kept.len() < limit {
        waiting.retain(|(_, _, (tile, _))| *tile >= SAME_TILE);
        let next = waiting
            .iter()
            .enumerate()
            .max_by_key(|(_, (position, shot, (_, total)))| {
                let fresh = shot.words.difference(&read).count();
                let words = u64::try_from(LOOK.saturating_add(fresh)).unwrap_or(u64::MAX);
                (
                    u64::from(total.isqrt().isqrt())
                        .saturating_mul(words)
                        .saturating_mul(shot.size_bytes.min(usual).isqrt()),
                    std::cmp::Reverse(*position),
                )
            })
            .map(|(index, _)| index);
        let Some(index) = next else { break };
        let (position, chosen, _) = waiting.swap_remove(index);
        kept.push(position);
        read.extend(chosen.words.iter().cloned());
        waiting.retain_mut(|(_, shot, nearest)| {
            let (tile, total) = gap(&chosen.pixels, &shot.pixels);
            *nearest = (nearest.0.min(tile), nearest.1.min(total));
            !is_step_of(shot, chosen, total)
        });
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot(size_bytes: u64, paint: impl Fn(usize, usize) -> u8) -> Shot {
        Shot {
            size_bytes,
            pixels: (0..HEIGHT)
                .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
                .map(|(x, y)| paint(x, y))
                .collect(),
            words: HashSet::new(),
        }
    }

    fn reading(text: &str, shot: Shot) -> Shot {
        Shot {
            words: words(text),
            ..shot
        }
    }

    #[test]
    fn a_list_that_fills_up_is_taken_once_complete() {
        let lines = [
            "design tokens",
            "design tokens colors spacing",
            "design tokens colors spacing motion icons",
        ];
        let shots = (1..)
            .zip(lines)
            .map(|(count, text)| {
                reading(
                    text,
                    shot(900, move |_, y| if y < count * 20 { 30 } else { 0 }),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(distinct(&shots, 3), [2]);
    }

    #[test]
    fn a_person_speaking_comes_after_the_screens_they_show() {
        let shots = [
            reading("three simple things", shot(90_000, |_, _| 200)),
            reading(
                "import express from server listen port handler request response router middleware",
                shot(30_000, |_, _| 20),
            ),
            reading(
                "pricing starter growth monthly yearly support billing teams invoices export seats",
                shot(30_000, |_, _| 70),
            ),
        ];
        assert_eq!(distinct(&shots, 3), [1, 2, 0]);
    }

    #[test]
    fn repeated_images_are_kept_once() {
        let noisy = |x: usize, y: usize| if (x + y).is_multiple_of(2) { 103 } else { 100 };
        let shots = [
            shot(900, |_, _| 100),
            shot(900, noisy),
            shot(900, |x, _| if x < 45 { 0 } else { 255 }),
            shot(900, |_, _| 100),
        ];
        assert_eq!(distinct(&shots, 6), [0, 2]);
    }

    #[test]
    fn a_small_label_that_changes_is_a_different_image() {
        let label = |x: usize, y: usize| {
            if (20..40).contains(&x) && (50..56).contains(&y) {
                160
            } else {
                100
            }
        };
        let shots = [shot(900, |_, _| 100), shot(900, label)];
        assert_eq!(distinct(&shots, 6), [0, 1]);
    }

    #[test]
    fn the_most_different_images_win() {
        let shots = [
            shot(900, |_, _| 0),
            shot(900, |_, _| 30),
            shot(900, |_, _| 255),
            shot(900, |_, _| 225),
        ];
        assert_eq!(distinct(&shots, 2), [0, 2]);
        assert!(distinct(&shots, 0).is_empty());
    }

    #[test]
    fn a_blurred_transition_gives_way_to_a_sharp_image() {
        let shots = [
            shot(90_000, |_, _| 0),
            shot(400, |_, _| 200),
            shot(40_000, |_, _| 170),
        ];
        assert_eq!(distinct(&shots, 2), [0, 2]);
    }
}
