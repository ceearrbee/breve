//! XOR seal for a baked GIF key, with a random pad. It hides the key from `strings` output and
//! secret scanners, not from a reader. `build.rs` includes it, and the crate only for tests.

pub(crate) fn xor(data: &[u8], pad: &[u8]) -> Vec<u8> {
    data.iter().zip(pad).map(|(byte, key)| byte ^ key).collect()
}

/// A zero pad byte would leave its key byte unchanged in the cipher.
pub(crate) fn pad_ok(pad: &[u8], len: usize) -> bool {
    pad.len() == len && !pad.contains(&0)
}

/// Only `1` in `BREVE_BAKE_GIF_KEYS` asks for a bake.
pub(crate) fn wants_bake(value: Option<&str>) -> bool {
    value == Some("1")
}

pub(crate) fn clean_key(raw: &str) -> Option<String> {
    let key = raw.trim();
    (!key.is_empty()).then(|| key.to_owned())
}

/// Rows are (variable, pad, cipher) per provider. No rows gives an empty table.
pub(crate) fn render(rows: &[(&str, Vec<u8>, Vec<u8>)]) -> String {
    use std::fmt::Write as _;

    let rows = rows
        .iter()
        .fold(String::new(), |mut out, (name, pad, cipher)| {
            let _ = writeln!(
                out,
                "    ({name:?}, Sealed {{ pad: &{pad:?}, cipher: &{cipher:?} }}),"
            );
            out
        });
    format!(
        "// Written by build.rs. Do not edit.\n\
         pub(crate) static SEALED: &[(&str, Sealed)] = &[\n{rows}];\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &[u8] = b"a-made-up-key-0123456789";

    fn pad() -> Vec<u8> {
        (1..=u8::try_from(KEY.len()).expect("a short key"))
            .map(|n| n.wrapping_mul(37) | 1)
            .collect()
    }

    #[test]
    fn seal_round_trips() {
        let pad = pad();
        assert_eq!(xor(&xor(KEY, &pad), &pad), KEY);
    }

    #[test]
    fn pad_has_no_zero_byte() {
        assert!(pad_ok(&pad(), KEY.len()));
        assert!(!pad_ok(&[1, 0, 2], 3));
        assert!(!pad_ok(&[1, 2], 3));
    }

    #[test]
    fn source_holds_no_plain_key() {
        let pad = pad();
        let source = render(&[("KLIPY_API_KEY", pad.clone(), xor(KEY, &pad))]);
        assert!(!source.contains(std::str::from_utf8(KEY).expect("text")));
        let in_a_row = format!("{KEY:?}").trim_matches(['[', ']']).to_owned();
        assert!(!source.contains(&in_a_row));
        assert!(source.contains("(\"KLIPY_API_KEY\", Sealed { pad: &["));
    }

    #[test]
    fn no_row_is_empty_table() {
        assert!(render(&[]).contains("SEALED: &[(&str, Sealed)] = &[\n];"));
    }

    #[test]
    fn only_one_asks_for_bake() {
        assert!(wants_bake(Some("1")));
        for value in [None, Some(""), Some("0"), Some("true"), Some(" 1")] {
            assert!(!wants_bake(value), "{value:?}");
        }
    }

    #[test]
    fn key_is_trimmed() {
        assert_eq!(clean_key(" key\n").as_deref(), Some("key"));
        assert_eq!(clean_key(" \n\t"), None);
    }
}
