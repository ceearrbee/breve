use super::clean;

struct Page {
    big: bool,
    entries: Vec<(u16, u16, u32, [u8; 4])>,
}

impl Page {
    fn short(&self, value: u16) -> [u8; 2] {
        if self.big {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        }
    }

    fn long(&self, value: u32) -> [u8; 4] {
        if self.big {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        }
    }

    // One strip, a camera name, a GPS pointer and a bits-per-sample list past the directory.
    fn file(big: bool) -> Vec<u8> {
        let mut page = Self {
            big,
            entries: Vec::new(),
        };
        let data_at = 8 + 2 + 7 * 12 + 4;
        let inline = |page: &Self, value| {
            let [a, b] = page.short(value);
            [a, b, 0, 0]
        };
        page.entries = vec![
            (256, 3, 1, inline(&page, 2)),
            (258, 3, 3, page.long(data_at)),
            (259, 3, 1, inline(&page, 1)),
            (271, 2, 7, page.long(data_at + 6)),
            (273, 4, 1, page.long(data_at + 13)),
            (279, 4, 1, page.long(6)),
            (34853, 4, 1, page.long(data_at + 19)),
        ];
        let mut file = if big { b"MM\0*" } else { b"II*\0" }.to_vec();
        file.extend_from_slice(&page.long(8));
        file.extend_from_slice(&page.short(7));
        for (tag, kind, count, value) in &page.entries {
            file.extend_from_slice(&page.short(*tag));
            file.extend_from_slice(&page.short(*kind));
            file.extend_from_slice(&page.long(*count));
            file.extend_from_slice(value);
        }
        file.extend_from_slice(&[0; 4]);
        for _ in 0..3 {
            file.extend_from_slice(&page.short(8));
        }
        file.extend_from_slice(b"Camera\0PIXELSGPS position");
        file
    }
}

fn holds(bytes: &[u8], text: &[u8]) -> bool {
    bytes.windows(text.len()).any(|window| window == text)
}

#[test]
fn camera_and_position_go() {
    for big in [false, true] {
        let file = Page::file(big);
        let cleaned = clean(&file).expect("cleans");
        assert_eq!(cleaned.len(), file.len());
        assert!(!holds(&cleaned, b"Camera") && !holds(&cleaned, b"GPS"));
        assert!(holds(&cleaned, b"PIXELS"));
        let count = [cleaned[8], cleaned[9]];
        let count = if big {
            u16::from_be_bytes(count)
        } else {
            u16::from_le_bytes(count)
        };
        assert_eq!(count, 5);
        assert_eq!(clean(&cleaned), Some(cleaned.clone()), "a second pass");
    }
}

#[test]
fn looped_directories_refused() {
    let mut file = Page::file(false);
    let next = 8 + 2 + 7 * 12;
    file[next..next + 4].copy_from_slice(&8u32.to_le_bytes());
    assert_eq!(clean(&file), None);
}

#[test]
fn damaged_files_never_panic() {
    let file = Page::file(true);
    for end in 0..file.len() {
        let _ = clean(&file[..end]);
    }
    for at in 0..file.len() {
        for value in [0, 1, 0x7F, 0xFF] {
            let mut damaged = file.clone();
            damaged[at] = value;
            let _ = clean(&damaged);
        }
    }
}

#[test]
fn old_jpeg_refused() {
    let mut file = Page::file(false);
    let compression = 8 + 2 + 2 * 12 + 8;
    file[compression] = 6;
    assert_eq!(clean(&file), None);
}

// Little-endian pages of tag, type, count and value, then `data`. `pages` gets the data's offset.
fn paged(counts: &[u32], pages: impl Fn(u32) -> Vec<Vec<[u32; 4]>>, data: &[u8]) -> Vec<u8> {
    let data_at = 8 + counts.iter().map(|count| count * 12 + 6).sum::<u32>();
    let mut file = b"II*\0\x08\0\0\0".to_vec();
    let pages = pages(data_at);
    for (at, entries) in pages.iter().enumerate() {
        assert_eq!(entries.len(), counts[at] as usize);
        let end = u32::try_from(file.len()).expect("small") + counts[at] * 12 + 6;
        file.extend_from_slice(&counts[at].to_le_bytes()[..2]);
        for [tag, kind, count, value] in entries {
            file.extend_from_slice(&tag.to_le_bytes()[..2]);
            file.extend_from_slice(&kind.to_le_bytes()[..2]);
            file.extend_from_slice(&count.to_le_bytes());
            file.extend_from_slice(&value.to_le_bytes());
        }
        let next = if at + 1 == pages.len() { 0 } else { end };
        file.extend_from_slice(&next.to_le_bytes());
    }
    file.extend_from_slice(data);
    file
}

#[test]
fn every_page_loses_camera() {
    let page = |picture, camera| vec![[271, 2, 7, camera], [273, 4, 1, picture], [279, 4, 1, 5]];
    let file = paged(
        &[3, 3],
        |at| vec![page(at, at + 10), page(at + 5, at + 17)],
        b"FIRSTOTHERCamera\0Camera\0",
    );
    let cleaned = clean(&file).expect("cleans");
    assert!(holds(&cleaned, b"FIRSTOTHER") && !holds(&cleaned, b"Camera"));
}

#[test]
fn tiles_stay() {
    let file = paged(
        &[2],
        |at| vec![vec![[324, 4, 2, at], [325, 3, 2, 5 | 5 << 16]]],
        &[
            &(8 + 30 + 8u32).to_le_bytes()[..],
            &(8 + 30 + 13u32).to_le_bytes(),
            b"TILE1TILE2GPS",
        ]
        .concat(),
    );
    let cleaned = clean(&file).expect("cleans");
    assert!(holds(&cleaned, b"TILE1TILE2") && !holds(&cleaned, b"GPS"));
}

#[test]
fn half_named_data_refused() {
    for tag in [273, 279, 324, 325] {
        let file = paged(&[1], |at| vec![vec![[tag, 4, 1, at]]], b"PIXELS");
        assert_eq!(clean(&file), None, "only tag {tag}");
    }
}

// A camera raw file or a pyramid names its other images in tags the cleaner doesn't follow.
#[test]
fn raw_photo_refused() {
    for extra in [
        [330, 4, 1, 8],
        [50706, 1, 4, 1],
        [262, 3, 1, 32803],
        [262, 3, 1, 34892],
    ] {
        let page = |at| vec![vec![[273, 4, 1, at], [279, 4, 1, 6], extra]];
        assert_eq!(clean(&paged(&[3], page, b"PIXELS")), None, "{extra:?}");
    }
}

// A reader guesses the length of such a strip, and the cleaner would send it blank.
#[test]
fn empty_strip_refused() {
    let page = |at| vec![vec![[273, 4, 1, at], [279, 4, 1, 0]]];
    assert_eq!(clean(&paged(&[2], page, b"PIXELS")), None);
}

#[test]
fn repeated_ranges_refused() {
    let file = |count: u32| {
        paged(
            &[count],
            |_| vec![vec![[320, 1, 1 << 20, 0]; count as usize]],
            &vec![0; 1 << 20],
        )
    };
    assert!(clean(&file(2)).is_some());
    assert_eq!(clean(&file(100)), None);
}

#[test]
fn pages_share_profile() {
    let pages = |at| vec![vec![[34675, 7, 3000, at]]; 100];
    let file = paged(&[1; 100], pages, &[7; 3000]);
    assert!(clean(&file).expect("cleans").ends_with(&[7; 3000]));
}
