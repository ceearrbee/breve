use super::{clean, mime};

fn part(kind: &[u8], body: &[u8]) -> Vec<u8> {
    let size = u32::try_from(body.len() + 8).expect("a small box");
    [&size.to_be_bytes()[..], kind, body].concat()
}

fn full(kind: &[u8], version: u8, body: &[u8]) -> Vec<u8> {
    part(kind, &[&[version, 0, 0, 0][..], body].concat())
}

fn entry(id: u16, kind: &[u8]) -> Vec<u8> {
    full(
        b"infe",
        2,
        &[&id.to_be_bytes()[..], &[0, 0], kind, b"My house\0"].concat(),
    )
}

const PICTURE: &[u8] = b"PIXELS";
const EXIF: &[u8] = b"Exif GPS 51.05";

// A picture item and an Exif item in `mdat`, with `extra` bytes that no item names.
fn heic(brand: &[u8], extra: &[u8], tail: &[u8]) -> Vec<u8> {
    let brands = part(b"ftyp", &[brand, &[0; 4], b"mif1"].concat());
    let build = |data_at: u32| {
        let mut table = vec![0x44, 0x00, 0, 2];
        let mut at = data_at;
        for (id, bytes) in [(1u16, PICTURE), (2, EXIF)] {
            let length = u32::try_from(bytes.len()).expect("small");
            table.extend_from_slice(&id.to_be_bytes());
            table.extend_from_slice(&[0, 0, 0, 1]);
            table.extend_from_slice(&at.to_be_bytes());
            table.extend_from_slice(&length.to_be_bytes());
            at += length;
        }
        let info = [&[0, 2][..], &entry(1, b"hvc1"), &entry(2, b"Exif")].concat();
        let properties = part(
            b"ipco",
            &[
                part(b"irot", &[1]),
                full(b"udes", 0, b"en\0My title\0"),
                part(b"colr", b"nclx"),
            ]
            .concat(),
        );
        full(
            b"meta",
            0,
            &[
                full(b"pitm", 0, &[0, 1]),
                full(b"iloc", 0, &table),
                full(b"iinf", 0, &info),
                part(b"iprp", &properties),
                part(b"uuid", b"maker's private notes"),
            ]
            .concat(),
        )
    };
    let data_at = u32::try_from(brands.len() + build(0).len() + 8).expect("small");
    [
        brands,
        build(data_at),
        part(b"mdat", &[PICTURE, EXIF, extra].concat()),
        tail.to_vec(),
    ]
    .concat()
}

fn holds(bytes: &[u8], text: &[u8]) -> bool {
    bytes.windows(text.len()).any(|window| window == text)
}

#[test]
fn metadata_zeroed_pixels_stay() {
    let file = heic(b"heic", b"unnamed bytes", b"");
    let cleaned = clean(&file).expect("cleans");
    assert_eq!(cleaned.len(), file.len(), "offsets stay valid");
    for gone in [
        &b"GPS"[..],
        b"Exif",
        b"My title",
        b"My house",
        b"private",
        b"unnamed",
    ] {
        assert!(!holds(&cleaned, gone), "{}", String::from_utf8_lossy(gone));
    }
    for kept in [PICTURE, b"hvc1", b"irot", b"colr", b"skip"] {
        assert!(holds(&cleaned, kept), "{}", String::from_utf8_lossy(kept));
    }
    assert_eq!(clean(&cleaned), Some(cleaned.clone()), "a second pass");
}

#[test]
fn motion_video_and_trailer_go() {
    let video = part(b"mpvd", b"a short video");
    let file = heic(b"heic", b"", &[&video[..], b"\xFFtrailer"].concat());
    let cleaned = clean(&file).expect("cleans");
    assert!(!holds(&cleaned, b"video") && !holds(&cleaned, b"trailer"));
    assert!(holds(&cleaned, PICTURE));
}

#[test]
fn brands_choose_mime() {
    assert_eq!(mime(&heic(b"heic", b"", b"")), Some("image/heic"));
    assert_eq!(mime(&heic(b"avif", b"", b"")), Some("image/avif"));
    assert_eq!(mime(&heic(b"mif1", b"", b"")), Some("image/heif"));
    let video = part(b"ftyp", b"isom\0\0\0\0mp42");
    assert_eq!(mime(&video), None);
    // The minor version is a number, even where its bytes spell a brand.
    assert_eq!(mime(&part(b"ftyp", b"isomheicmp42")), None);
    assert_eq!(mime(b""), None);
}

#[test]
fn every_cut_file_safe() {
    let file = heic(b"heic", b"extra", b"");
    for end in 0..file.len() {
        if let Some(cleaned) = clean(&file[..end]) {
            assert!(!holds(&cleaned, b"GPS"), "cut at {end}");
        }
    }
}

#[test]
fn changed_bytes_never_panic() {
    let file = heic(b"avif", b"extra", b"");
    for at in 0..file.len() {
        for value in [0, 1, 0x7F, 0xFF] {
            let mut damaged = file.clone();
            damaged[at] = value;
            let _ = clean(&damaged);
        }
    }
}

#[test]
fn sequence_loses_times_and_user_data() {
    let header = full(b"mvhd", 0, b"CREATED!rest");
    let track = part(b"trak", &full(b"tkhd", 1, b"CREATEDTMODIFIEDrest"));
    let movie = part(b"moov", &[header, track, part(b"udta", b"home")].concat());
    let file = [
        part(b"ftyp", b"avis\0\0\0\0msf1"),
        movie,
        part(b"mdat", b"FRAMES"),
    ]
    .concat();
    let cleaned = clean(&file).expect("cleans");
    for gone in [&b"CREATED"[..], b"MODIFIED", b"home"] {
        assert!(!holds(&cleaned, gone));
    }
    assert!(holds(&cleaned, b"FRAMES") && holds(&cleaned, b"rest"));
}

fn swapped(file: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let at = file
        .windows(from.len())
        .position(|window| window == from)
        .expect("the bytes to swap");
    [&file[..at], to, &file[at + from.len()..]].concat()
}

#[test]
fn deep_tracks_refused() {
    let nested = |levels| (0..levels).fold(Vec::new(), |inner, _| part(b"trak", &inner));
    let file = |levels| {
        [
            part(b"ftyp", b"avis\0\0\0\0msf1"),
            part(b"moov", &nested(levels)),
        ]
        .concat()
    };
    assert!(clean(&file(2)).is_some());
    assert_eq!(clean(&file(3)), None);
}

#[test]
fn repeated_box_refused() {
    let second = full(b"meta", 0, &part(b"hdlr", EXIF));
    assert_eq!(clean(&heic(b"heic", b"", &second)), None);
    let brands = heic(b"heic", b"", &part(b"ftyp", EXIF));
    assert!(!holds(&clean(&brands).expect("cleans"), EXIF));
    let file = heic(b"heic", b"", b"");
    assert_eq!(clean(&swapped(&file, b"uuid", b"iprp")), None);
}

#[test]
fn unknown_item_refused() {
    let file = heic(b"heic", b"", b"");
    for kind in [b"tili", b"sato", b"jpeg"] {
        assert_eq!(clean(&swapped(&file, b"hvc1", kind)), None);
    }
    let untyped = swapped(&file, b"infe\x02", b"infe\x00");
    assert_eq!(clean(&untyped), None, "no item type");
}

#[test]
fn capture_time_property_goes() {
    for kind in [b"itai", b"taic"] {
        let file = swapped(&heic(b"heic", b"", b""), b"udes", kind);
        assert!(!holds(&clean(&file).expect("cleans"), b"My title"));
    }
}

// A track of positions or times keeps its samples in `mdat`, where nothing names them.
#[test]
fn metadata_track_refused() {
    let file = |handler: &[u8]| {
        let handler = full(b"hdlr", 0, &[&[0; 4], handler, &[0; 13]].concat());
        let track = part(b"trak", &part(b"mdia", &handler));
        [
            part(b"ftyp", b"avis\0\0\0\0msf1"),
            part(b"moov", &track),
            part(b"mdat", b"FRAMES"),
        ]
        .concat()
    };
    for drawn in [b"pict", b"auxv", b"vide"] {
        assert!(clean(&file(drawn)).is_some());
    }
    assert_eq!(clean(&file(b"meta")), None);
}

// Only the box in the track names the ranges of its Exif data in `mdat`.
#[test]
fn track_items_go() {
    let length = u8::try_from(EXIF.len()).expect("small");
    let build = |at: u8| {
        let table = [
            0x44, 0x00, 0, 1, 0, 1, 0, 0, 0, 1, 0, 0, 0, at, 0, 0, 0, length,
        ];
        let meta = full(b"meta", 0, &full(b"iloc", 0, &table));
        let brands = part(b"ftyp", b"avis\0\0\0\0msf1");
        [brands, part(b"moov", &part(b"trak", &meta))].concat()
    };
    let at = u8::try_from(build(0).len() + 8 + 6).expect("small");
    let file = [build(at), part(b"mdat", &[b"FRAMES", EXIF].concat())].concat();
    let cleaned = clean(&file).expect("cleans");
    assert!(holds(&cleaned, b"FRAMES") && !holds(&cleaned, EXIF));
}

// The fragments say where the samples are, so the picture is lost without them.
#[test]
fn fragmented_sequence_refused() {
    let file = [
        part(b"ftyp", b"avis\0\0\0\0msf1"),
        part(b"moov", &full(b"mvhd", 0, b"CREATED!rest")),
        part(b"moof", &full(b"mfhd", 0, &[0, 0, 0, 1])),
        part(b"mdat", b"FRAMES"),
    ]
    .concat();
    assert_eq!(clean(&file), None);
}

#[test]
fn alternative_text_goes() {
    let file = swapped(&heic(b"heic", b"", b""), b"udes", b"altt");
    assert!(!holds(&clean(&file).expect("cleans"), b"My title"));
}

#[test]
fn repeated_ranges_refused() {
    let table = |extents: u8| {
        let mut body = vec![0x44, 0x00, 0, 1, 0, 1, 0, 0, 0, extents];
        for _ in 0..extents {
            body.extend_from_slice(&[0, 0, 0, 0, 0, 0x10, 0, 0]);
        }
        let mut file = full(b"iloc", 0, &body);
        file.resize(2 << 20, 0);
        file
    };
    let found = |file: &[u8]| {
        let table = super::part_at(file, 0, file.len()).expect("a box");
        super::places(file, &table, None).is_some()
    };
    assert!(found(&table(2)));
    assert!(!found(&table(100)));
}
