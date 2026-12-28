//! Durée d'une vidéo MP4, lue dans son en-tête sans lancer de Provider.

use std::io::{Read, Seek, SeekFrom};

const SHORT_HEADER: u64 = 8;
const LONG_HEADER: u64 = 16;

/// `None` si le fichier n'est pas un MP4 lisible : la durée est facultative.
pub(super) fn duration_secs(mut file: impl Read + Seek) -> Option<f64> {
    let mut position = 0_u64;
    loop {
        file.seek(SeekFrom::Start(position)).ok()?;
        let short_size = u64::from(u32::from_be_bytes(bytes(&mut file)?));
        let kind = bytes::<4>(&mut file)?;
        let (size, header) = if short_size == 1 {
            (u64::from_be_bytes(bytes(&mut file)?), LONG_HEADER)
        } else {
            (short_size, SHORT_HEADER)
        };
        match &kind {
            b"mvhd" => return movie_header(&mut file),
            b"moov" => position = position.checked_add(header)?,
            _ if size >= header => position = position.checked_add(size)?,
            _ => return None,
        }
    }
}

fn movie_header(file: &mut impl Read) -> Option<f64> {
    let [version, ..] = bytes::<4>(file)?;
    let (timescale, duration) = if version == 1 {
        bytes::<16>(file)?;
        (
            u32::from_be_bytes(bytes(file)?),
            u32::try_from(u64::from_be_bytes(bytes(file)?)).ok()?,
        )
    } else {
        bytes::<8>(file)?;
        (
            u32::from_be_bytes(bytes(file)?),
            u32::from_be_bytes(bytes(file)?),
        )
    };
    (timescale > 0 && duration > 0).then(|| f64::from(duration) / f64::from(timescale))
}

fn bytes<const LENGTH: usize>(file: &mut impl Read) -> Option<[u8; LENGTH]> {
    let mut buffer = [0; LENGTH];
    file.read_exact(&mut buffer).ok()?;
    Some(buffer)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::Cursor;

    use super::duration_secs;

    fn part(kind: [u8; 4], content: &[u8]) -> Vec<u8> {
        let size = u32::try_from(content.len()).unwrap().saturating_add(8);
        [&size.to_be_bytes(), kind.as_slice(), content].concat()
    }

    #[test]
    fn the_duration_is_found_after_the_media_data() {
        let header = [
            [0; 12].as_slice(),
            &1_000_u32.to_be_bytes(),
            &42_500_u32.to_be_bytes(),
        ]
        .concat();
        let file = [
            part(*b"ftyp", b"isom"),
            part(*b"mdat", &[7; 50]),
            part(*b"moov", &part(*b"mvhd", &header)),
        ]
        .concat();

        assert_eq!(duration_secs(Cursor::new(file)), Some(42.5));
    }

    #[test]
    fn another_file_has_no_duration() {
        assert_eq!(duration_secs(Cursor::new(b"not a video at all")), None);
        assert_eq!(duration_secs(Cursor::new([0; 64])), None);
        assert_eq!(duration_secs(Cursor::new([])), None);
    }
}
