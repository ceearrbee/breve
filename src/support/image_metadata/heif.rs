//! Metadata removal for HEIC and AVIF. A removed part becomes zeros, so offsets stay valid.

use std::collections::HashSet;
use std::ops::Range;

// Item types that draw the picture: coded images, tiles, crops, overlays and tone maps.
const ITEM_KEEP: [[u8; 4]; 14] = [
    *b"hvc1", *b"hev1", *b"lhv1", *b"av01", *b"avc1", *b"vvc1", *b"evc1", *b"j2k1", *b"unci",
    *b"mski", *b"grid", *b"iovl", *b"iden", *b"tmap",
];
// A type in neither list can draw the picture or hold metadata, so its file is refused. A `jpeg`
// item can hold its own EXIF.
const ITEM_DROP: [[u8; 4]; 4] = [*b"Exif", *b"mime", *b"uri ", SKIPPED];
const META_KEEP: [[u8; 4]; 9] = [
    *b"hdlr", *b"pitm", *b"iloc", *b"iinf", *b"iref", *b"iprp", *b"idat", *b"dinf", *b"grpl",
];
// Properties that describe the picture: titles, tags, alternative text, capture and edit times.
const PROPERTY_DROP: [[u8; 4]; 7] = [
    *b"udes", *b"altt", *b"crtt", *b"mdft", *b"itai", *b"taic", *b"uuid",
];
const SKIPPED: [u8; 4] = *b"skip";

/// MIME type of a HEIC or AVIF file from its brands. `None` for any other file, such as an MP4.
pub(super) fn mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.get(4..8)? != b"ftyp" {
        return None;
    }
    let size = usize::try_from(u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?)).ok()?;
    let brands = bytes.get(8..size)?;
    // The minor version sits between the major brand and the compatible ones.
    let named = |wanted: &[&[u8; 4]]| {
        brands
            .as_chunks()
            .0
            .iter()
            .enumerate()
            .any(|(at, brand)| at != 1 && wanted.contains(&brand))
    };
    if named(&[b"avif", b"avis"]) {
        Some("image/avif")
    } else if named(&[b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx"]) {
        Some("image/heic")
    } else if named(&[b"mif1", b"msf1"]) {
        Some("image/heif")
    } else {
        None
    }
}

#[derive(Debug, Clone)]
struct Part {
    kind: [u8; 4],
    start: usize,
    body: Range<usize>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn uint(&mut self, width: usize) -> Option<usize> {
        let end = self.at.checked_add(width)?;
        let value = self
            .bytes
            .get(self.at..end)?
            .iter()
            .fold(0u64, |value, byte| value << 8 | u64::from(*byte));
        self.at = end;
        usize::try_from(value).ok()
    }
}

fn part_at(bytes: &[u8], start: usize, end: usize) -> Option<Part> {
    let mut reader = Reader {
        bytes: bytes.get(..end)?,
        at: start,
    };
    let size = reader.uint(4)?;
    reader.uint(4)?;
    let kind = bytes.get(start + 4..start + 8)?.try_into().ok()?;
    let size = match size {
        0 => end - start,
        1 => reader.uint(8)?,
        size => size,
    };
    let stop = start.checked_add(size).filter(|stop| *stop <= end)?;
    (reader.at <= stop).then_some(Part {
        kind,
        start,
        body: reader.at..stop,
    })
}

fn parts(bytes: &[u8], span: Range<usize>) -> Option<Vec<Part>> {
    let mut found = Vec::new();
    let mut at = span.start;
    while at < span.end {
        let part = part_at(bytes, at, span.end)?;
        at = part.body.end;
        found.push(part);
    }
    Some(found)
}

// A full box starts with a version byte and three flag bytes.
fn full_body(part: &Part) -> Option<Range<usize>> {
    let start = part.body.start.checked_add(4)?;
    (start <= part.body.end).then_some(start..part.body.end)
}

fn blank(out: &mut [u8], part: &Part) {
    out[part.start + 4..part.start + 8].copy_from_slice(b"free");
    out[part.body.clone()].fill(0);
}

struct Item {
    id: usize,
    kind: [u8; 4],
    kind_at: usize,
    end: usize,
}

impl Item {
    fn draws(&self) -> bool {
        ITEM_KEEP.contains(&self.kind)
    }
}

fn items(bytes: &[u8], info: &Part) -> Option<Vec<Item>> {
    let version = *bytes.get(info.body.start)?;
    let body = full_body(info)?;
    let entries = body.start + if version == 0 { 2 } else { 4 };
    parts(bytes, entries..body.end)?
        .iter()
        .map(|entry| {
            let version = *bytes.get(entry.body.start)?;
            let mut reader = Reader {
                bytes: bytes.get(..entry.body.end)?,
                at: full_body(entry)?.start,
            };
            let id = reader.uint(if version == 3 { 4 } else { 2 })?;
            reader.uint(2)?;
            let kind_at = reader.at;
            let kind = bytes.get(kind_at..kind_at + 4)?.try_into().ok()?;
            // Versions 0 and 1 name no item type.
            let known = version >= 2 && (ITEM_KEEP.contains(&kind) || ITEM_DROP.contains(&kind));
            known.then_some(Item {
                id,
                kind,
                kind_at,
                end: entry.body.end,
            })
        })
        .collect()
}

// File ranges of each item. `None` for a layout whose ranges can't be resolved here.
fn places(
    bytes: &[u8],
    table: &Part,
    data: Option<&Part>,
) -> Option<Vec<(usize, Vec<Range<usize>>)>> {
    let version = *bytes.get(table.body.start)?;
    let mut reader = Reader {
        bytes: bytes.get(..table.body.end)?,
        at: full_body(table)?.start,
    };
    let sizes = reader.uint(2)?;
    let width = |shift: usize| sizes >> shift & 0xF;
    let (offset_width, length_width, base_width) = (width(12), width(8), width(4));
    let index_width = if version == 0 { 0 } else { width(0) };
    let wide = if version < 2 { 2 } else { 4 };
    let count = reader.uint(wide)?;
    let mut left = bytes.len().checked_add(super::MAX_SHARED)?;
    let mut found = Vec::new();
    for _ in 0..count {
        let id = reader.uint(wide)?;
        let method = if version == 0 {
            0
        } else {
            reader.uint(2)? & 0xF
        };
        let elsewhere = reader.uint(2)?;
        let base = reader.uint(base_width)?;
        let start = match method {
            0 => base,
            1 => data?.body.start.checked_add(base)?,
            _ => return None,
        };
        if elsewhere != 0 {
            return None;
        }
        let mut ranges = Vec::new();
        for _ in 0..reader.uint(2)? {
            reader.uint(index_width)?;
            let from = start.checked_add(reader.uint(offset_width)?)?;
            // Zero means "to the end of the source", which would cover other items.
            let length = reader.uint(length_width).filter(|length| *length > 0)?;
            let range = from..from.checked_add(length)?;
            bytes.get(range.clone())?;
            left = left.checked_sub(length)?;
            ranges.push(range);
        }
        found.push((id, ranges));
    }
    Some(found)
}

fn clean_meta(bytes: &[u8], out: &mut [u8], meta: &Part) -> Option<()> {
    let children = parts(bytes, full_body(meta)?)?;
    let child = |kind: &[u8; 4]| children.iter().find(|part| part.kind == *kind);
    let mut seen = HashSet::new();
    for part in &children {
        if !META_KEEP.contains(&part.kind) {
            blank(out, part);
        } else if !seen.insert(part.kind) {
            return None;
        }
    }
    if let Some(properties) = child(b"iprp") {
        for list in parts(bytes, properties.body.clone())? {
            if list.kind != *b"ipco" {
                continue;
            }
            // Items name a property by its position, so a blank one keeps its place.
            for property in parts(bytes, list.body.clone())? {
                if PROPERTY_DROP.contains(&property.kind) {
                    blank(out, &property);
                }
            }
        }
    }
    let items = items(bytes, child(b"iinf")?)?;
    let data = child(b"idat");
    let places = places(bytes, child(b"iloc")?, data)?;
    if let Some(data) = data {
        out[data.body.clone()].fill(0);
    }
    let drawn: HashSet<usize> = items
        .iter()
        .filter(|item| item.draws())
        .map(|item| item.id)
        .collect();
    for (_, ranges) in places.iter().filter(|(id, _)| !drawn.contains(id)) {
        for range in ranges {
            out[range.clone()].fill(0);
        }
    }
    // After the zeros, so a range that two items share stays with the one that draws.
    for (_, ranges) in places.iter().filter(|(id, _)| drawn.contains(id)) {
        for range in ranges {
            out[range.clone()].copy_from_slice(&bytes[range.clone()]);
        }
    }
    for item in &items {
        let name_at = item.kind_at + 4;
        if !item.draws() {
            out[item.kind_at..name_at].copy_from_slice(&SKIPPED);
        }
        out[name_at..item.end].fill(0);
    }
    Some(())
}

// An image sequence. Drops the user data and the times of the movie and of each track.
// `levels` is the number of boxes that may nest below this one.
fn clean_movie(bytes: &[u8], out: &mut [u8], span: Range<usize>, levels: u8) -> Option<()> {
    for part in parts(bytes, span)? {
        match &part.kind {
            b"udta" | b"uuid" => blank(out, &part),
            b"meta" => {
                let children = parts(bytes, full_body(&part)?)?;
                let child = |kind: &[u8; 4]| children.iter().find(|part| part.kind == *kind);
                if let Some(table) = child(b"iloc") {
                    for range in places(bytes, table, child(b"idat"))?
                        .into_iter()
                        .flat_map(|(_, ranges)| ranges)
                    {
                        out[range].fill(0);
                    }
                }
                blank(out, &part);
            }
            b"trak" | b"mdia" => {
                clean_movie(bytes, out, part.body.clone(), levels.checked_sub(1)?)?;
            }
            b"mvhd" | b"tkhd" | b"mdhd" => {
                let wide = *bytes.get(part.body.start)? == 1;
                let from = part.body.start + 4;
                let times = from..from + if wide { 16 } else { 8 };
                if times.end > part.body.end {
                    return None;
                }
                out[times].fill(0);
            }
            // A track of positions or times. Its samples are in `mdat` with the pictures.
            b"hdlr" if bytes.get(part.body.start + 8..part.body.start + 12)? == b"meta" => {
                return None;
            }
            _ => {}
        }
    }
    Some(())
}

/// The file without metadata, or `None` for a damaged file or a layout it can't follow.
pub(super) fn clean(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut top = Vec::new();
    let mut at = 0;
    // Some cameras append a trailer with no box around it. The file ends before it.
    while let Some(part) = part_at(bytes, at, bytes.len()) {
        at = part.body.end;
        top.push(part);
        if at == bytes.len() {
            break;
        }
    }
    let bytes = &bytes[..at];
    let mut out = bytes.to_vec();
    let movie = top.iter().any(|part| part.kind == *b"moov");
    for part in &top {
        match &part.kind {
            b"ftyp" if part.start == 0 => {}
            b"meta" => {}
            b"moov" => clean_movie(bytes, &mut out, part.body.clone(), 2)?,
            // The samples of a sequence are not items, so its data stays.
            b"mdat" if movie => {}
            b"mdat" => out[part.body.clone()].fill(0),
            // Fragments, which hold the places of a sequence's samples.
            b"moof" => return None,
            _ => blank(&mut out, part),
        }
    }
    let mut metas = top.iter().filter(|part| part.kind == *b"meta");
    match (metas.next(), metas.next()) {
        (Some(meta), None) => clean_meta(bytes, &mut out, meta)?,
        (None, None) if movie => {}
        _ => return None,
    }
    Some(out)
}

#[cfg(test)]
mod tests;
