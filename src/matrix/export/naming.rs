//! Names of the files an export writes. Another user wrote each name in an event, so a name must
//! not leave the folder, hide its type or replace another file of the same export. Pure.

use std::collections::HashSet;
use std::fmt::Write as _;

use crate::support::chars::byte_prefix;

// Bytes, extension included. Most file systems stop at 255.
const MAX_NAME_BYTES: usize = 200;

const MAX_EXTENSION: usize = 12;

const UNNAMED: &str = "file";

// Names Windows reserves, with any extension (a ZIP file can end up on Windows).
const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Keeps the text after the last separator and drops control characters, hidden format
/// characters, characters Windows refuses, and a leading dot (which hides the file). An empty
/// result, `.` and `..` become `file`.
pub(crate) fn safe_name(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let cleaned: String = last
        .chars()
        .filter(|c| !c.is_control() && !crate::support::chars::is_hidden_format(*c))
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            other => other,
        })
        .collect();
    // Windows drops a trailing dot or space, which can join two names.
    let trimmed = cleaned
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .trim();
    if trimmed.is_empty() {
        return UNNAMED.to_owned();
    }
    let (stem, extension) = split_extension(trimmed);
    let stem = if RESERVED.contains(&stem.to_lowercase().as_str()) {
        format!("_{stem}")
    } else {
        stem.to_owned()
    };
    shorten(&stem, extension)
}

// Splits `name` into stem and extension (with its dot). A name whose only dot is first, or whose
// extension is over `MAX_EXTENSION`, has none.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 && name[at..].chars().count() <= MAX_EXTENSION + 1 => {
            (&name[..at], &name[at..])
        }
        _ => (name, ""),
    }
}

fn shorten(stem: &str, extension: &str) -> String {
    let room = MAX_NAME_BYTES.saturating_sub(extension.len()).max(1);
    let stem = byte_prefix(stem, room).trim_end();
    let stem = if stem.is_empty() { UNNAMED } else { stem };
    format!("{stem}{extension}")
}

fn numbered(stem: &str, n: usize, extension: &str) -> String {
    let mark = format!(" ({n})");
    let room = MAX_NAME_BYTES
        .saturating_sub(extension.len() + mark.len())
        .max(1);
    let stem = byte_prefix(stem, room).trim_end();
    format!("{stem}{mark}{extension}")
}

/// Names differing only in case count as one. Some file systems can't tell them apart.
#[derive(Debug, Default)]
pub(crate) struct Names {
    taken: HashSet<String>,
}

impl Names {
    pub(crate) fn claim(&mut self, raw: &str) -> String {
        let name = safe_name(raw);
        let (stem, extension) = split_extension(&name);
        let mut candidate = name.clone();
        let mut n = 2usize;
        while !self.taken.insert(candidate.to_lowercase()) {
            candidate = numbered(stem, n, extension);
            n += 1;
        }
        candidate
    }
}

pub(crate) fn free_folder(stem: &str, exists: impl Fn(&str) -> bool) -> String {
    let base = gettextrs::gettext("{name} files").replace("{name}", stem);
    let base = safe_name(&base);
    if !exists(&base) {
        return base;
    }
    (2..=u32::MAX)
        .map(|n| format!("{base} ({n})"))
        .find(|name| !exists(name))
        .unwrap_or(base)
}

pub(crate) fn free_file(stem: &str, extension: &str, exists: impl Fn(&str) -> bool) -> String {
    let stem = safe_name(stem);
    let base = shorten(&stem, extension);
    if !exists(&base) {
        return base;
    }
    (2..=usize::MAX)
        .map(|n| numbered(&stem, n, extension))
        .find(|name| !exists(name))
        .unwrap_or(base)
}

pub(crate) fn stem_of(file_name: &str) -> String {
    let (stem, _) = split_extension(file_name);
    let stem = stem.trim();
    if stem.is_empty() {
        UNNAMED.to_owned()
    } else {
        stem.to_owned()
    }
}

/// Relative URL of `file` in `folder`. Each part is percent-encoded, so a space, `#` or `?` can't
/// change it.
pub(crate) fn href(folder: &str, file: &str) -> String {
    format!("{}/{}", encode(folder), encode(file))
}

fn encode(part: &str) -> String {
    let mut out = String::with_capacity(part.len());
    for byte in part.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_name_cannot_leave_folder() {
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("..\\..\\boot.ini"), "boot.ini");
        assert_eq!(safe_name("/"), "file");
        assert_eq!(safe_name(".."), "file");
        assert_eq!(safe_name("."), "file");
        assert_eq!(safe_name("dir/.."), "file");
        assert_eq!(safe_name(""), "file");
        assert_eq!(safe_name("   "), "file");
    }

    #[test]
    fn name_cannot_hide_file_type() {
        assert_eq!(safe_name(".bashrc"), "bashrc");
        assert_eq!(safe_name("invoice\u{202e}fdp.exe"), "invoicefdp.exe");
        assert_eq!(safe_name("a\nb\0c.png"), "abc.png");
        assert_eq!(safe_name("what?.png"), "what_.png");
        assert_eq!(safe_name("a<b>:c|d*\".txt"), "a_b__c_d__.txt");
        assert_eq!(safe_name("trailing. . "), "trailing");
    }

    #[test]
    fn reserved_windows_name_gets_mark() {
        assert_eq!(safe_name("CON.txt"), "_CON.txt");
        assert_eq!(safe_name("nul"), "_nul");
        assert_eq!(safe_name("console.txt"), "console.txt");
    }

    #[test]
    fn long_name_keeps_its_extension() {
        let long = format!("{}.png", "é".repeat(300));
        let safe = safe_name(&long);
        assert!(safe.len() <= MAX_NAME_BYTES, "{} bytes", safe.len());
        assert!(safe.len() > MAX_NAME_BYTES - 4);
        assert!(std::path::Path::new(&safe)
            .extension()
            .is_some_and(|extension| extension == "png"));
        // A long tail after the last dot is no extension, and the cut keeps the start.
        let tail = format!("a.{}", "b".repeat(300));
        assert_eq!(safe_name(&tail).len(), MAX_NAME_BYTES);
        assert!(safe_name(&tail).starts_with("a."));
    }

    #[test]
    fn wide_name_fits_byte_limit() {
        // 100 characters of four bytes each are 400 bytes: too long for ext4.
        let wide = format!("{}.jpg", "😀".repeat(100));
        let safe = safe_name(&wide);
        assert!(safe.len() <= MAX_NAME_BYTES, "{} bytes", safe.len());
        assert_eq!(&safe[safe.len() - 4..], ".jpg");
        let mut names = Names::default();
        names.claim(&wide);
        let second = names.claim(&wide);
        assert!(second.len() <= MAX_NAME_BYTES, "{} bytes", second.len());
        assert!(second.ends_with(" (2).jpg"), "{second}");
    }

    #[test]
    fn second_same_name_gets_number() {
        let mut names = Names::default();
        assert_eq!(names.claim("photo.png"), "photo.png");
        assert_eq!(names.claim("photo.png"), "photo (2).png");
        assert_eq!(names.claim("PHOTO.PNG"), "PHOTO (3).PNG");
        assert_eq!(names.claim("dir/photo.png"), "photo (4).png");
        assert_eq!(names.claim(""), "file");
        assert_eq!(names.claim("../.."), "file (2)");
        assert_eq!(names.claim("photo (2).png"), "photo (2) (2).png");
    }

    #[test]
    fn folder_of_earlier_export_stays() {
        assert_eq!(free_folder("Apple", |_| false), "Apple files");
        let taken = ["Apple files", "Apple files (2)"];
        assert_eq!(
            free_folder("Apple", |name| taken.contains(&name)),
            "Apple files (3)"
        );
        assert_eq!(free_folder("a/b", |_| false), "b files");
    }

    #[test]
    fn folder_page_avoids_taken_names() {
        assert_eq!(free_file("Apple", ".html", |_| false), "Apple.html");
        let taken = ["Apple.html", "Apple (2).html"];
        assert_eq!(
            free_file("Apple", ".html", |name| taken.contains(&name)),
            "Apple (3).html"
        );
        assert_eq!(free_file("a/b", ".html", |_| false), "b.html");
        let long = free_file(&"é".repeat(300), ".html", |_| false);
        assert!(long.len() <= MAX_NAME_BYTES);
        assert_eq!(&long[long.len() - 5..], ".html");
    }

    #[test]
    fn stem_drops_last_extension() {
        assert_eq!(stem_of("Apple.html"), "Apple");
        assert_eq!(stem_of("Apple.tar.zip"), "Apple.tar");
        assert_eq!(stem_of("Apple"), "Apple");
        assert_eq!(stem_of(".html"), ".html");
        assert_eq!(stem_of(""), "file");
    }

    #[test]
    fn file_link_encodes_each_part() {
        assert_eq!(
            href("Apple files", "a #1?.png"),
            "Apple%20files/a%20%231%3F.png"
        );
        assert_eq!(href("x", "é.png"), "x/%C3%A9.png");
        assert_eq!(href("x", "100%.txt"), "x/100%25.txt");
    }
}
