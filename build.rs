// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Writes `$OUT_DIR/gif_keys.rs`, which `src/gif/baked.rs` includes.
//! With `BREVE_BAKE_GIF_KEYS=1` (meson `-Dbake-gif-keys=true`), keys from the environment or key
//! files are baked in, sealed. Otherwise the table is empty and the build is reproducible.
//! A missing key never fails the build; the user brings a key of their own.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::Path;

#[path = "src/gif/seal.rs"]
mod seal;

const PROVIDERS: &[(&str, &str)] = &[("KLIPY_API_KEY", ".klipy"), ("GIPHY_API_KEY", ".giphy")];

const SWITCH: &str = "BREVE_BAKE_GIF_KEYS";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/gif/seal.rs");
    println!("cargo::rerun-if-env-changed={SWITCH}");
    let out = Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("gif_keys.rs");
    let rows = if seal::wants_bake(std::env::var(SWITCH).ok().as_deref()) {
        bake()
    } else {
        Vec::new()
    };
    std::fs::write(out, seal::render(&rows)).expect("OUT_DIR takes a file");
}

/// Seals each key. The warning names the providers baked in, never a key.
fn bake() -> Vec<(&'static str, Vec<u8>, Vec<u8>)> {
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it")).to_owned();
    let mut rows = Vec::new();
    let mut missing = Vec::new();
    for &(variable, file) in PROVIDERS {
        // Cargo stores watched env values in its fingerprints, so only a baking build watches them.
        // A watch on a missing file reruns every build, so watch only files that exist.
        println!("cargo::rerun-if-env-changed={variable}");
        let path = root.join(file);
        if path.exists() {
            println!("cargo::rerun-if-changed={}", path.display());
        }
        let key = std::env::var(variable)
            .ok()
            .and_then(|raw| seal::clean_key(&raw))
            .or_else(|| {
                std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|raw| seal::clean_key(&raw))
            });
        match key {
            Some(key) => {
                let pad = random_pad(key.len());
                assert!(seal::pad_ok(&pad, key.len()), "a pad with a zero byte");
                let cipher = seal::xor(key.as_bytes(), &pad);
                rows.push((variable, pad, cipher));
            }
            None => missing.push(variable),
        }
    }
    let baked: Vec<_> = rows.iter().map(|(variable, ..)| *variable).collect();
    println!(
        "cargo::warning=GIF keys baked: [{}]; no key: [{}]",
        baked.join(", "),
        missing.join(", ")
    );
    rows
}

/// `len` nonzero random bytes, seeded from the per-process keys of `RandomState`.
fn random_pad(len: usize) -> Vec<u8> {
    let state = RandomState::new();
    let mut pad = Vec::with_capacity(len + 8);
    let mut counter = 0_u64;
    while pad.len() < len {
        let mut hasher = state.build_hasher();
        hasher.write_u64(counter);
        counter += 1;
        pad.extend(
            hasher
                .finish()
                .to_le_bytes()
                .into_iter()
                .filter(|&b| b != 0),
        );
    }
    pad.truncate(len);
    pad
}
