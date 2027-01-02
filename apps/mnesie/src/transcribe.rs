//! Transcription par `parakeet-cli`. Sur un long audio, le Modèle saute des phrases ou
//! passe à l'anglais : l'audio est lu par morceaux courts, qui se recouvrent.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context, Result, bail};

use crate::binary::ensure_present_in;
use crate::language;
use crate::resource::ResourceBudget;

pub const PROVIDER: &str = "parakeet-cli";
const SAMPLE_RATE: usize = 16_000;
/// Une mesure du volume toutes les 50 ms.
const STEP: usize = SAMPLE_RATE / 20;
const STEPS_PER_SECOND: usize = SAMPLE_RATE / STEP;
/// Un morceau déborde d'une seconde de chaque côté : un mot coupé est entier à côté.
const OVERLAP: usize = SAMPLE_RATE;
/// Mots comparés de part et d'autre d'une jonction : plus qu'on n'en dit en deux secondes.
const JOIN_WORDS: usize = 9;
const PIECES: Cut = Cut::seconds(12, 22, 4);
const SMALL_PIECES: Cut = Cut::seconds(5, 10, 3);

/// Paroles lues, avec la raison d'en douter.
#[derive(Debug, PartialEq, Eq)]
pub struct Transcription {
    pub text: String,
    pub doubt: Option<String>,
}

/// Durées d'un morceau, en mesures du volume. `tail` : la plus courte fin admise.
#[derive(Clone, Copy)]
struct Cut {
    min: usize,
    max: usize,
    tail: usize,
}

impl Cut {
    const fn seconds(min: usize, max: usize, tail: usize) -> Self {
        Self {
            min: min.saturating_mul(STEPS_PER_SECOND),
            max: max.saturating_mul(STEPS_PER_SECOND),
            tail: tail.saturating_mul(STEPS_PER_SECOND),
        }
    }
}

struct Piece {
    start: usize,
    end: usize,
    text: String,
}

struct Reader<'a> {
    path_env: OsString,
    model_path: &'a Path,
    threads: u32,
    work_dir: &'a Path,
    launch: &'a dyn Fn(&mut Command) -> Result<Output>,
}

pub fn transcribe_limited(
    model_path: &Path,
    audio_wav: &Path,
    threads: u32,
    work_dir: &Path,
    budget: &ResourceBudget<'_>,
) -> Result<Transcription> {
    Reader {
        path_env: env::var_os("PATH").unwrap_or_default(),
        model_path,
        threads,
        work_dir,
        launch: &|command| budget.output(command),
    }
    .transcribe(&read_samples(audio_wav)?)
}

impl Reader<'_> {
    fn transcribe(&self, samples: &[i16]) -> Result<Transcription> {
        let mut pieces = self.read(samples, vec![(0, samples.len())], PIECES)?;
        let mut all = pieces.pop().context("reading no audio")?;
        let spoken = spoken_language(&all);
        let suspects = suspects(&all, samples, spoken);
        let ranges = suspects
            .iter()
            .filter_map(|index| all.get(*index))
            .map(|piece| (piece.start, piece.end))
            .collect::<Vec<_>>();
        for (index, small) in suspects
            .into_iter()
            .zip(self.read(samples, ranges, SMALL_PIECES)?)
        {
            let text = join(small.iter().map(|piece| piece.text.as_str()));
            if let Some(piece) = all.get_mut(index)
                && is_better(&text, &piece.text, spoken)
            {
                piece.text = text;
            }
        }
        let text = join(all.iter().map(|piece| piece.text.as_str()));
        let doubt = doubt(&all, &text, spoken, samples.len());
        Ok(Transcription { text, doubt })
    }

    /// Lit des plages de l'audio, chacune en morceaux, par un seul processus : un second
    /// chargerait le Modèle deux fois en mémoire.
    fn read(
        &self,
        samples: &[i16],
        ranges: Vec<(usize, usize)>,
        cut: Cut,
    ) -> Result<Vec<Vec<Piece>>> {
        if ranges.is_empty() {
            return Ok(Vec::new());
        }
        let directory = self.work_dir.join(format!("pieces-{}", cut.max));
        fs::create_dir_all(&directory).context("creating audio pieces directory")?;
        let mut files = Vec::new();
        let mut plan = Vec::new();
        for (start, end) in ranges {
            let audio = samples.get(start..end).context("selecting audio range")?;
            let mut bounds = Vec::new();
            for (from, to) in cut_points(&volumes(audio), audio.len(), cut) {
                let (from, to) = (start.saturating_add(from), start.saturating_add(to));
                let file = directory.join(format!("{:05}.wav", files.len()));
                let heard = samples
                    .get(
                        from.saturating_sub(OVERLAP)..to.saturating_add(OVERLAP).min(samples.len()),
                    )
                    .context("selecting audio piece")?;
                fs::write(&file, wav(heard)?).context("writing audio piece")?;
                bounds.push((from, to, file.clone()));
                files.push(file);
            }
            plan.push(bounds);
        }
        self.launch(&files)?;
        let read = plan
            .into_iter()
            .map(|bounds| {
                bounds
                    .into_iter()
                    .map(|(start, end, file)| {
                        // Le fichier existe même sans parole : son absence est une panne.
                        let output = file.with_extension("wav.txt");
                        let text = fs::read_to_string(&output)
                            .with_context(|| format!("`{PROVIDER}` left an audio piece unread"))?;
                        Ok(Piece {
                            start,
                            end,
                            text: text.trim().to_string(),
                        })
                    })
                    .collect::<Result<Vec<_>>>()
            })
            .collect::<Result<Vec<_>>>()?;
        fs::remove_dir_all(&directory).context("removing audio pieces")?;
        Ok(read)
    }

    fn launch(&self, files: &[PathBuf]) -> Result<()> {
        ensure_present_in(PROVIDER, &self.path_env)?;
        let mut command = Command::new(PROVIDER);
        command
            .env("PATH", &self.path_env)
            .arg("-m")
            .arg(self.model_path)
            .arg("-t")
            .arg(self.threads.to_string())
            .args(["-np", "-otxt"])
            .args(files);
        let output = (self.launch)(&mut command)
            .with_context(|| format!("failed to launch `{PROVIDER}`"))?;
        if !output.status.success() {
            bail!(
                "`{PROVIDER}` failed (exit code {:?})\nstdout:\n{}\nstderr:\n{}",
                output.status.code(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
        }
        Ok(())
    }
}

/// Échantillons d'un WAV 16 kHz, mono, 16 bits. `ffmpeg` place d'autres blocs avant `data`.
fn read_samples(path: &Path) -> Result<Vec<i16>> {
    let bytes = fs::read(path).with_context(|| format!("reading audio {}", path.display()))?;
    let mut rest = bytes
        .strip_prefix(b"RIFF")
        .and_then(|bytes| bytes.get(4..))
        .and_then(|bytes| bytes.strip_prefix(b"WAVE"))
        .context("extracted audio is not a WAV file")?;
    while let Some((header, body)) = rest.split_first_chunk::<8>() {
        let [a, b, c, d, size @ ..] = *header;
        let size = usize::try_from(u32::from_le_bytes(size)).context("reading WAV block size")?;
        if [a, b, c, d] == *b"data" {
            return Ok(body
                .get(..size)
                .unwrap_or(body)
                .chunks_exact(2)
                .filter_map(|pair| <[u8; 2]>::try_from(pair).ok())
                .map(i16::from_le_bytes)
                .collect());
        }
        // Un bloc de taille impaire est suivi d'un octet vide.
        rest = body
            .get(size.saturating_add(size % 2)..)
            .unwrap_or_default();
    }
    bail!("extracted WAV file has no audio data")
}

fn wav(samples: &[i16]) -> Result<Vec<u8>> {
    let size =
        u32::try_from(samples.len().saturating_mul(2)).context("measuring audio piece size")?;
    let rate = u32::try_from(SAMPLE_RATE).context("converting sample rate")?;
    let mut bytes = Vec::new();
    bytes.extend(b"RIFF");
    bytes.extend(size.saturating_add(36).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(rate.to_le_bytes());
    bytes.extend(rate.saturating_mul(2).to_le_bytes());
    bytes.extend(2_u16.to_le_bytes());
    bytes.extend(16_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(size.to_le_bytes());
    bytes.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    Ok(bytes)
}

/// Volume toutes les 50 ms, lissé sur un quart de seconde : la durée d'une pause courte.
fn volumes(samples: &[i16]) -> Vec<u64> {
    let raw = samples.chunks(STEP).map(volume).collect::<Vec<_>>();
    (0..raw.len())
        .map(|index| {
            raw.iter()
                .skip(index.saturating_sub(2))
                .take(index.min(2).saturating_add(3))
                .sum()
        })
        .collect()
}

fn volume(samples: &[i16]) -> u64 {
    samples
        .iter()
        .map(|sample| u64::from(sample.unsigned_abs()))
        .sum()
}

/// Coupe au moment le plus calme entre `cut.min` et `cut.max`.
fn cut_points(volumes: &[u64], length: usize, cut: Cut) -> Vec<(usize, usize)> {
    let mut pieces = Vec::new();
    let mut start = 0_usize;
    while volumes.len().saturating_sub(start) > cut.max {
        let from = start.saturating_add(cut.min);
        let to = start
            .saturating_add(cut.max)
            .min(volumes.len().saturating_sub(cut.tail));
        let Some((quietest, _)) = volumes
            .iter()
            .enumerate()
            .take(to)
            .skip(from)
            .min_by_key(|(_, volume)| **volume)
        else {
            break;
        };
        pieces.push((start.saturating_mul(STEP), quietest.saturating_mul(STEP)));
        start = quietest;
    }
    pieces.push((start.saturating_mul(STEP), length));
    pieces
}

/// Langue de la plupart des morceaux : un seul passé à l'anglais ne la change pas.
fn spoken_language(pieces: &[Piece]) -> Option<&'static str> {
    let languages = pieces
        .iter()
        .filter_map(|piece| language::detect(&piece.text))
        .collect::<Vec<_>>();
    languages
        .iter()
        .max_by_key(|language| languages.iter().filter(|one| one == language).count())
        .copied()
}

/// Morceaux à relire : passés à l'anglais, ou presque sans mot alors que le son est là.
fn suspects(pieces: &[Piece], samples: &[i16], spoken: Option<&str>) -> Vec<usize> {
    let measures = pieces
        .iter()
        .map(|piece| {
            let length = piece.end.saturating_sub(piece.start).max(1);
            let words = piece.text.split_whitespace().count();
            let per_minute = words
                .saturating_mul(SAMPLE_RATE)
                .saturating_mul(60)
                .checked_div(length)
                .unwrap_or_default();
            let loudness = samples
                .get(piece.start..piece.end)
                .map(volume)
                .and_then(|volume| volume.checked_div(u64::try_from(length).ok()?))
                .unwrap_or_default();
            (per_minute, loudness)
        })
        .collect::<Vec<_>>();
    let pace = median(measures.iter().map(|(pace, _)| *pace).collect());
    let loudness = median(measures.iter().map(|(_, loudness)| *loudness).collect());
    pieces
        .iter()
        .zip(measures)
        .enumerate()
        .filter(|(_, (piece, (piece_pace, piece_loudness)))| {
            let is_slow = pace > MIN_PACE
                && piece_pace.saturating_mul(10) < pace.saturating_mul(4)
                && piece_loudness.saturating_mul(2) > loudness;
            has_drifted(&piece.text, spoken) || is_slow
        })
        .map(|(index, _)| index)
        .collect()
}

/// Une vidéo parlée dépasse vingt mots pour dix secondes, une chanson mal lue en a six.
const MIN_WORDS_PER_TEN_SECONDS: usize = 15;
const MIN_JUDGED_SECONDS: usize = 10;
/// Mots par minute au-delà desquels la vidéo est parlée, et non chantée ou presque muette.
const MIN_PACE: usize = 60;

fn median<T: Copy + Ord + Default>(mut values: Vec<T>) -> T {
    values.sort_unstable();
    values.get(values.len() / 2).copied().unwrap_or_default()
}

fn has_drifted(text: &str, spoken: Option<&str>) -> bool {
    spoken.is_some_and(|spoken| language::has_drifted(text, spoken))
}

/// Un passage dans la langue de la vidéo d'abord, puis le plus complet.
fn is_better(candidate: &str, current: &str, spoken: Option<&str>) -> bool {
    let rank = |text: &str| (!has_drifted(text, spoken), text.split_whitespace().count());
    rank(candidate) > rank(current)
}

fn doubt(pieces: &[Piece], text: &str, spoken: Option<&str>, length: usize) -> Option<String> {
    if !language::is_readable(text) {
        return Some("langue non reconnue".to_string());
    }
    let seconds = |position: usize| position / SAMPLE_RATE;
    let drifted = pieces
        .iter()
        .filter(|piece| has_drifted(&piece.text, spoken))
        .map(|piece| format!("{} à {} s", seconds(piece.start), seconds(piece.end)))
        .collect::<Vec<_>>();
    if !drifted.is_empty() {
        return Some(format!("passages mal lus : {}", drifted.join(", ")));
    }
    // Aucun mot n'est pas un doute : la vidéo n'a pas de paroles.
    let words = text.split_whitespace().count();
    let expected = seconds(length).saturating_mul(MIN_WORDS_PER_TEN_SECONDS);
    (words > 0 && seconds(length) >= MIN_JUDGED_SECONDS && words.saturating_mul(10) < expected)
        .then(|| "peu de mots pour la durée".to_string())
}

/// Réunit des lectures qui se recouvrent sur leur plus longue suite de mots communs.
fn join<'a>(texts: impl Iterator<Item = &'a str>) -> String {
    let mut joined: Vec<&str> = Vec::new();
    for text in texts {
        let next = text.split_whitespace().collect::<Vec<_>>();
        let tail = joined.len().saturating_sub(JOIN_WORDS);
        let (left, right, count) = shared_words(
            joined.get(tail..).unwrap_or_default(),
            next.get(..JOIN_WORDS).unwrap_or(&next),
        );
        if count > 0 {
            // Le dernier mot commun vient de la suite : ici, il porte une fausse fin de phrase.
            let shared = count.saturating_sub(1);
            joined.truncate(tail.saturating_add(left).saturating_add(shared));
            joined.extend(next.iter().skip(right.saturating_add(shared)));
        } else {
            joined.extend(next);
        }
    }
    joined.join(" ")
}

/// Début à gauche, début à droite et longueur. À longueur égale, la suite la plus proche
/// de la jonction : la plus à droite à gauche, la plus à gauche à droite.
fn shared_words(left: &[&str], right: &[&str]) -> (usize, usize, usize) {
    let plain = |words: &[&str]| {
        words
            .iter()
            .map(|word| {
                word.chars()
                    .filter(|character| character.is_alphanumeric())
                    .flat_map(char::to_lowercase)
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
    };
    let (left, right) = (plain(left), plain(right));
    let mut best = (0, 0, 0);
    for start in 0..left.len() {
        for other in 0..right.len() {
            let count = left
                .iter()
                .skip(start)
                .zip(right.iter().skip(other))
                .take_while(|(one, two)| one == two && !one.is_empty())
                .count();
            if count > best.2 || (count > 0 && count == best.2 && other <= best.1) {
                best = (start, other, count);
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects,
        clippy::panic_in_result_fn
    )]

    use std::fs;
    use std::path::Path;
    use std::process::Command;

    use anyhow::{Context, Result};
    use assert_fs::TempDir;

    use super::{
        PIECES, Reader, SAMPLE_RATE, STEP, Transcription, cut_points, join, read_samples, volumes,
        wav,
    };
    use crate::fake_binary::write_executable;

    const ENGLISH: &str = "Here is what you can do with this small tool today and why it was made for people that draw maps of their own garden every single spring";
    const FRENCH: &str = "Voici une petite recette facile que je prépare chaque dimanche avec mes enfants pour le goûter quand il pleut dehors toute la journée et sans four";

    /// Lit `seconds` d'un son constant avec un faux `parakeet-cli`, dont `script` reçoit
    /// chaque morceau dans `$file`.
    fn transcribe(seconds: usize, script: &str) -> Result<Transcription> {
        let root = TempDir::new()?;
        write_executable(
            root.path(),
            "parakeet-cli",
            &format!(
                "#!/bin/sh\nfor file in \"$@\"; do case \"$file\" in *.wav) {script} ;; esac; done\n"
            ),
        );
        let model_path = root.path().join("model.bin");
        Reader {
            path_env: root.path().as_os_str().to_owned(),
            model_path: &model_path,
            threads: 1,
            work_dir: root.path(),
            launch: &|command: &mut Command| command.output().context("launching"),
        }
        .transcribe(&vec![1_000; seconds * SAMPLE_RATE])
    }

    #[test]
    fn a_cut_falls_in_the_quietest_moment() {
        let mut samples = vec![1_000_i16; 40 * SAMPLE_RATE];
        samples[17 * SAMPLE_RATE..17 * SAMPLE_RATE + 8 * STEP].fill(0);
        // Plus calme, mais trop tôt pour y couper.
        samples[3 * SAMPLE_RATE..4 * SAMPLE_RATE].fill(0);

        let pieces = cut_points(&volumes(&samples), samples.len(), PIECES);

        assert_eq!(pieces.len(), 3);
        let cut = pieces[0].1;
        assert!((17 * SAMPLE_RATE..17 * SAMPLE_RATE + 8 * STEP).contains(&cut));
        assert_eq!(pieces[0].0, 0);
        assert!(pieces.windows(2).all(|pair| pair[0].1 == pair[1].0));
        assert_eq!(pieces[2].1, samples.len());
        assert!(pieces[2].1 - pieces[2].0 >= 4 * SAMPLE_RATE);
    }

    #[test]
    fn audio_up_to_the_longest_piece_is_not_cut() {
        let longest = 22 * SAMPLE_RATE;
        let count = |length: usize| cut_points(&volumes(&vec![1; length]), length, PIECES).len();
        assert_eq!(count(0), 1);
        assert_eq!(count(longest), 1);
        assert_eq!(count(longest + 1), 2);
    }

    #[test]
    fn pieces_join_on_their_shared_words() {
        let joined = |pieces: &[&str]| join(pieces.iter().copied());
        assert_eq!(
            joined(&["la confiture de rhu", "Confiture de rhubarbe du jardin"]),
            "la confiture de rhubarbe du jardin"
        );
        assert_eq!(
            joined(&["Le jardin du voisin.", "du voisin a fleuri"]),
            "Le jardin du voisin a fleuri"
        );
        assert_eq!(joined(&["Rien de commun", "", "ici"]), "Rien de commun ici");
    }

    #[test]
    fn a_word_repeated_on_purpose_at_a_join_is_kept() {
        for pieces in [
            ["c'est très très", "très très bien"],
            ["c'est très très", "très bien"],
            ["c'est très", "c'est très très bien"],
        ] {
            assert_eq!(join(pieces.into_iter()), "c'est très très bien");
        }
    }

    #[test]
    fn a_piece_turned_to_english_is_read_again_in_smaller_pieces() -> Result<()> {
        let read = transcribe(
            35,
            &format!(
                "case \"$file\" in *pieces-440/00001.wav) echo '{ENGLISH}' ;; *) echo '{FRENCH}' ;; esac > \"$file.txt\""
            ),
        )?;
        assert!(!read.text.contains("what you can"), "{}", read.text);
        assert_eq!(read.doubt, None);
        Ok(())
    }

    #[test]
    fn a_piece_that_stays_wrong_is_kept_and_reported() -> Result<()> {
        let read = transcribe(
            35,
            &format!(
                "case \"$file\" in *pieces-440/00001.wav|*pieces-200/*) echo '{ENGLISH}' ;; *) echo '{FRENCH}' ;; esac > \"$file.txt\""
            ),
        )?;
        assert!(read.text.contains("what you can"));
        assert!(
            read.doubt
                .is_some_and(|doubt| doubt.starts_with("passages mal lus : 1"))
        );
        Ok(())
    }

    #[test]
    fn speech_in_an_unknown_language_is_kept_and_reported() -> Result<()> {
        let gibberish =
            "Mbaba kamfi ha alfidu ayant shlak mkaifa tabani muk rajmi abu duba kitabahai";
        let read = transcribe(10, &format!("echo '{gibberish}' > \"$file.txt\""))?;
        assert_eq!(read.text, gibberish);
        assert_eq!(read.doubt.as_deref(), Some("langue non reconnue"));
        Ok(())
    }

    #[test]
    fn a_long_audio_with_few_words_is_reported() -> Result<()> {
        let doubt = |seconds, words: usize| -> Result<Option<String>> {
            let text = vec!["le"; words].join(" ");
            Ok(transcribe(seconds, &format!("echo '{text}' > \"$file.txt\""))?.doubt)
        };
        assert_eq!(doubt(10, 15)?, None);
        assert_eq!(doubt(10, 14)?.as_deref(), Some("peu de mots pour la durée"));
        assert_eq!(doubt(9, 1)?, None);
        assert_eq!(doubt(10, 0)?, None);
        Ok(())
    }

    #[test]
    fn audio_without_speech_gives_an_empty_text() -> Result<()> {
        let read = transcribe(10, ": > \"$file.txt\"")?;
        assert_eq!((read.text.as_str(), read.doubt), ("", None));
        Ok(())
    }

    #[test]
    fn a_provider_failure_is_an_error() {
        let failed = |script| format!("{:#}", transcribe(10, script).unwrap_err());
        assert!(failed("echo boom >&2; exit 1").contains("boom"));
        // `parakeet-cli` sort sans erreur même s'il ne lit pas un fichier.
        assert!(failed(":").contains("left an audio piece unread"));
    }

    #[test]
    fn samples_are_found_after_other_wav_blocks() -> Result<()> {
        let root = TempDir::new()?;
        let write = |name: &str, bytes: &[u8]| -> Result<std::path::PathBuf> {
            let path = root.path().join(name);
            fs::write(&path, bytes)?;
            Ok(path)
        };
        let samples = [1_i16, -2, 300];
        let plain = wav(&samples)?;
        let mut tagged = plain[..36].to_vec();
        tagged.extend(b"LIST\x03\x00\x00\x00abc\x00");
        tagged.extend(&plain[36..]);

        assert_eq!(read_samples(&write("plain", &plain)?)?, samples);
        assert_eq!(read_samples(&write("tagged", &tagged)?)?, samples);
        assert!(read_samples(&write("empty", b"")?).is_err());
        assert!(read_samples(&write("cut", &plain[..30])?).is_err());
        assert!(read_samples(Path::new("/absent.wav")).is_err());
        Ok(())
    }
}
