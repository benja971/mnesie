//! Tesseract : sa commande et ce qu'il rend.

use std::process::Command;

use anyhow::{Context, Result};

use super::model::ImageRegion;

/// Un seul cœur par lecture : deux `tesseract` qui se disputent les mêmes mettent des
/// minutes au lieu d'une seconde, et deux Captures lisent souvent en même temps.
pub(super) fn tesseract() -> Command {
    let mut command = Command::new("tesseract");
    command.env("OMP_THREAD_LIMIT", "1");
    command
}

pub(super) fn parse_tesseract_tsv(bytes: &[u8]) -> Result<(String, Vec<ImageRegion>)> {
    let tsv = std::str::from_utf8(bytes).context("reading tesseract TSV")?;
    let mut text = Vec::new();
    let mut regions = Vec::new();
    for line in tsv.lines().skip(1) {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != 12 || fields.get(11).is_none_or(|value| value.trim().is_empty()) {
            continue;
        }
        let coordinate = |index: usize, name: &str| -> Result<u32> {
            fields
                .get(index)
                .context("reading tesseract TSV coordinate")?
                .parse()
                .with_context(|| format!("parsing tesseract {name}"))
        };
        regions.push(ImageRegion {
            left: coordinate(6, "left")?,
            top: coordinate(7, "top")?,
            width: coordinate(8, "width")?,
            height: coordinate(9, "height")?,
        });
        text.push(fields.get(11).context("reading tesseract text")?.trim());
    }
    Ok((text.join("\n"), regions))
}
