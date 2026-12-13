use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
use matrix_sdk::ruma::events::room::MediaSource;

#[test]
fn refetch_reads_media_cache() {
    let client = crate::test_support::offline_client();
    let request = MediaRequestParameters {
        source: MediaSource::Plain(matrix_sdk::ruma::owned_mxc_uri!("mxc://localhost/gif")),
        format: MediaFormat::File,
    };
    let seeded = (client.clone(), request.clone());
    crate::test_support::on_app_runtime(async move {
        let store = seeded.0.media_store().lock().await.expect("store");
        store
            .add_media_content(
                &seeded.1,
                b"GIF89a".to_vec(),
                matrix_sdk_base::media::store::IgnoreMediaRetentionPolicy::No,
            )
            .await
            .expect("seeded");
    });
    let bytes = glib::MainContext::new().block_on(super::refetch((client, request)));
    assert_eq!(bytes.as_deref(), Some(&b"GIF89a"[..]));
}
