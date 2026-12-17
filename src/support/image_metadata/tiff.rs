//! Metadata removal for TIFF. Bytes that no kept tag names become zeros, so offsets stay valid.

use std::ops::Range;

// Tags that draw the image. Exif, GPS, XMP, IPTC, camera, software, dates and names are not here.
const KEEP: [u16; 44] = [
    254, 255, 256, 257, 258, 259, 262, 263, 264, 265, 266, 273, 274, 277, 278, 279, 280, 281, 282,
    283, 284, 290, 291, 292, 293, 296, 301, 317, 318, 319, 320, 321, 322, 323, 324, 325, 332, 334,
    338, 339, 347, 529, 530, 532,
];
// YCbCr positions and the color profile.
const KEEP_COLOR: [u16; 2] = [531, 34675];
const COMPRESSION: u16 = 259;
// Old-style JPEG keeps its tables at offsets in other tags.
const OLD_JPEG: usize = 6;
const DATA: [(u16, u16); 2] = [(273, 279), (324, 325)];
const MAX_PAGES: usize = 4096;
// A camera raw file or a pyramid: other directories, the DNG version, and raw sensor colors.
const RAW: [usize; 2] = [330, 50706];
const PHOTOMETRIC: u16 = 262;
const RAW_COLORS: [usize; 2] = [32803, 34892];

#[derive(Clone, Copy)]
struct File<'a> {
    bytes: &'a [u8],
    big: bool,
}

struct Entry {
    tag: u16,
    raw: Range<usize>,
    width: usize,
    value: Range<usize>,
}

impl File<'_> {
    fn uint(&self, at: usize, width: usize) -> Option<usize> {
        let bytes = self.bytes.get(at..at.checked_add(width)?)?;
        let join = |value: usize, byte: &u8| value << 8 | usize::from(*byte);
        Some(if self.big {
            bytes.iter().fold(0, join)
        } else {
            bytes.iter().rev().fold(0, join)
        })
    }

    fn entry(&self, at: usize) -> Option<Entry> {
        let width = match self.uint(at + 2, 2)? {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 => 8,
            _ => return None,
        };
        let length = self.uint(at + 4, 4)?.checked_mul(width)?;
        let start = if length <= 4 {
            at + 8
        } else {
            self.uint(at + 8, 4)?
        };
        let value = start..start.checked_add(length)?;
        self.bytes.get(value.clone())?;
        Some(Entry {
            tag: u16::try_from(self.uint(at, 2)?).ok()?,
            raw: at..at + 12,
            width,
            value,
        })
    }

    fn values<'a>(&'a self, entry: &'a Entry) -> impl ExactSizeIterator<Item = Option<usize>> + 'a {
        entry
            .value
            .clone()
            .step_by(entry.width)
            .map(|at| self.uint(at, entry.width))
    }
}

// The cleaned file. `left` is the number of bytes that may still be copied into it.
struct Output {
    bytes: Vec<u8>,
    left: usize,
}

impl Output {
    fn copy(&mut self, from: &[u8], range: Range<usize>) -> Option<()> {
        self.left = self.left.checked_sub(range.len())?;
        self.bytes
            .get_mut(range.clone())?
            .copy_from_slice(from.get(range)?);
        Some(())
    }
}

fn is_kept(tag: u16) -> bool {
    KEEP.contains(&tag) || KEEP_COLOR.contains(&tag)
}

pub(super) fn is_tiff(bytes: &[u8]) -> bool {
    [b"II*\0", b"MM\0*", b"II+\0", b"MM\0+"]
        .iter()
        .any(|mark| bytes.starts_with(*mark))
}

/// The file without metadata, or `None` for a damaged file, old-style JPEG data or a `BigTIFF`.
pub(super) fn clean(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.get(2..4)?.contains(&b'+') {
        return None;
    }
    let file = File {
        bytes,
        big: bytes.starts_with(b"MM"),
    };
    let mut out = Output {
        bytes: vec![0; bytes.len()],
        left: bytes.len().checked_add(super::MAX_SHARED)?,
    };
    out.copy(bytes, 0..8)?;
    let mut directory = file.uint(4, 4)?;
    let mut seen = std::collections::HashSet::new();
    while directory != 0 {
        if !seen.insert(directory) || seen.len() > MAX_PAGES {
            return None;
        }
        directory = clean_page(file, &mut out, directory)?;
    }
    (!seen.is_empty()).then_some(out.bytes)
}

// Writes the kept entries of one directory and returns the offset of the next.
fn clean_page(file: File<'_>, out: &mut Output, directory: usize) -> Option<usize> {
    let count = file.uint(directory, 2)?;
    let first = directory.checked_add(2)?;
    let after = first.checked_add(count.checked_mul(12)?)?;
    let next = file.uint(after, 4)?;
    // Pages can overlap, so a directory counts as copied before its entries are read.
    out.copy(file.bytes, directory..after)?;
    let mut kept = Vec::new();
    for at in (first..after).step_by(12) {
        let tag = file.uint(at, 2)?;
        if RAW.contains(&tag) {
            return None;
        }
        if u16::try_from(tag).is_ok_and(is_kept) {
            kept.push(file.entry(at)?);
        }
    }
    for entry in &kept {
        out.copy(file.bytes, entry.value.clone())?;
    }
    let values = |tag: u16| {
        kept.iter()
            .find(|entry| entry.tag == tag)
            .map(|entry| file.values(entry))
    };
    if values(COMPRESSION).is_some_and(|mut values| values.next() == Some(Some(OLD_JPEG))) {
        return None;
    }
    if values(PHOTOMETRIC).is_some_and(|mut values| {
        values.any(|color| color.is_some_and(|c| RAW_COLORS.contains(&c)))
    }) {
        return None;
    }
    for (offsets, lengths) in DATA {
        let (offsets, lengths) = match (values(offsets), values(lengths)) {
            (None, None) => continue,
            (Some(offsets), Some(lengths)) if offsets.len() == lengths.len() => (offsets, lengths),
            // A reader would guess the missing lengths.
            _ => return None,
        };
        for (from, length) in offsets.zip(lengths) {
            let from = from?;
            // A reader guesses a length of zero too.
            let length = length.filter(|length| *length > 0)?;
            out.copy(file.bytes, from..from.checked_add(length)?)?;
        }
    }
    // The directory goes last: its kept entries move up and the rest of it becomes zeros.
    let out = &mut out.bytes;
    out.get_mut(directory..after.checked_add(4)?)?.fill(0);
    let number = u16::try_from(kept.len()).ok()?;
    let mut at = first;
    for entry in &kept {
        out[at..at + 12].copy_from_slice(&file.bytes[entry.raw.clone()]);
        at += 12;
    }
    let next_bytes = file.bytes.get(after..after + 4)?;
    out[at..at + 4].copy_from_slice(next_bytes);
    out[directory..first].copy_from_slice(&if file.big {
        number.to_be_bytes()
    } else {
        number.to_le_bytes()
    });
    Some(next)
}

#[cfg(test)]
mod tests;
