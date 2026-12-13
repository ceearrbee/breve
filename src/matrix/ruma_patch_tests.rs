//! Tests that remote input which panicked ruma-identifiers-validation 0.12.1 parses since 0.14
//! (RUSTSEC-2026-0588 and 0589).

use matrix_sdk::ruma::{OwnedDeviceKeyId, OwnedMxcUri};

#[test]
fn long_server_mxc_uri_parses() {
    let host = "a".repeat(250);
    let uri = OwnedMxcUri::from(format!("mxc://{host}/media"));
    let (server, media) = uri.parts().expect("a 250-byte server name is valid");
    assert_eq!((server.as_str(), media), (host.as_str(), "media"));
}

#[test]
fn short_mxc_uri_splits_into_parts() {
    let uri = OwnedMxcUri::from("mxc://example.org/media");
    let (server, media) = uri.parts().expect("a valid URI");
    assert_eq!((server.as_str(), media), ("example.org", "media"));
}

#[test]
fn long_unicode_key_id_parses() {
    let id = OwnedDeviceKeyId::try_from(format!("{}:DEVICE", "é".repeat(150)))
        .expect("an unknown algorithm is kept");
    assert_eq!(id.key_name().as_str(), "DEVICE");
}

#[test]
fn device_key_id_exposes_key_name() {
    let id = OwnedDeviceKeyId::try_from("ed25519:DEVICE").expect("a valid key ID");
    assert_eq!(id.key_name().as_str(), "DEVICE");
}
