//! GIF keys baked into a build and sealed by `build.rs`. The seal keeps a key out of `strings`
//! output and secret scanners. It isn't secret: anyone who runs the binary can read the key.

pub(crate) struct Sealed {
    pad: &'static [u8],
    cipher: &'static [u8],
}

// No log line can print a key through a `{:?}`.
impl std::fmt::Debug for Sealed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sealed(..)")
    }
}

include!(concat!(env!("OUT_DIR"), "/gif_keys.rs"));

pub(crate) fn key(name: &str) -> Option<String> {
    SEALED
        .iter()
        .find(|(row, _)| *row == name)
        .and_then(|(_, sealed)| reveal(sealed))
}

// Undoes the seal at run time. The black boxes keep the compiler from collapsing the
// plain key into the binary.
#[inline(never)]
fn reveal(sealed: &Sealed) -> Option<String> {
    let pad = std::hint::black_box(sealed.pad);
    let cipher = std::hint::black_box(sealed.cipher);
    let key: Vec<u8> = pad.iter().zip(cipher).map(|(p, c)| p ^ c).collect();
    String::from_utf8(key).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_undoes_seal() {
        static PAD: [u8; 6] = [7, 200, 1, 99, 18, 255];
        let cipher = crate::gif::seal::xor(b"my-key", &PAD);
        let sealed = Sealed {
            pad: &PAD,
            cipher: Box::leak(cipher.into_boxed_slice()),
        };
        assert_eq!(reveal(&sealed).as_deref(), Some("my-key"));
        assert_eq!(format!("{sealed:?}"), "Sealed(..)");
    }

    #[test]
    fn plain_build_bakes_no_key() {
        assert!(SEALED.is_empty(), "GIF key baked");
        assert_eq!(key("KLIPY_API_KEY"), None);
    }

    #[test]
    fn build_script_knows_each_provider() {
        let script = include_str!("../../build.rs");
        for provider in crate::gif::provider::PROVIDERS {
            let row = format!("({:?}, {:?})", provider.env_var, provider.dev_file);
            assert!(script.contains(&row), "{row}");
        }
    }
}
