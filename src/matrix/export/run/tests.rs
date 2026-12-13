use matrix_sdk::ruma::events::AnyTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{owned_mxc_uri, room_id};
use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomMessagesResponseTemplate};

use super::super::options::{Cap, Include, Media};
use super::super::{ExportedAttachment, ExportedMessage, Source};
use super::*;
use crate::test_support::on_app_runtime;

fn attachment(kind: &str, name: &str, size: Option<u64>) -> ExportedAttachment {
    ExportedAttachment {
        kind: kind.to_owned(),
        file_name: name.to_owned(),
        mime: None,
        size,
        mxc_uri: "mxc://hs/x".to_owned(),
        source: Some(Source(MediaSource::Plain(owned_mxc_uri!("mxc://hs/x")))),
        local: None,
    }
}

fn line(attachment: Option<ExportedAttachment>) -> ExportedMessage {
    ExportedMessage {
        event_id: Some("$e".to_owned()),
        sender: "Bob".to_owned(),
        sender_id: "@bob:example.org".to_owned(),
        timestamp_ms: 1,
        date: "2026-11-01".to_owned(),
        time: "10:00".to_owned(),
        body: String::new(),
        action: false,
        attachment,
    }
}

fn export(lines: Vec<ExportedMessage>) -> Export {
    Export {
        room_name: "Apple".to_owned(),
        room_id: "!a:example.org".to_owned(),
        messages: lines,
        complete: true,
    }
}

fn page(include: Include, cap: Cap, packaging: Packaging) -> ExportOptions {
    ExportOptions {
        format: ExportFormat::Html,
        media: Media {
            include,
            cap,
            packaging,
        },
    }
}

#[test]
fn jobs_skip_excluded_count_oversize() {
    let export = export(vec![
        line(Some(attachment("images", "cat.png", Some(10)))),
        line(None),
        line(Some(attachment("docs", "big.pdf", Some(30_000_000)))),
        line(Some(attachment("images", "cat.png", None))),
        line(Some(attachment("video", "clip.mp4", Some(40_000_000)))),
    ]);
    let (jobs, over_cap) = jobs_of(&export, page(Include::All, Cap::Mb25, Packaging::Zip));
    let names: Vec<&str> = jobs.iter().map(|job| job.name.as_str()).collect();
    assert_eq!(names, ["cat.png", "cat (2).png"]);
    assert_eq!(jobs.iter().map(|job| job.index).collect::<Vec<_>>(), [0, 3]);
    assert_eq!(over_cap, 2);

    let (pictures, over_cap) = jobs_of(&export, page(Include::Pictures, Cap::None, Packaging::Zip));
    assert_eq!(pictures.len(), 2);
    assert_eq!(over_cap, 0);

    let (none, over_cap) = jobs_of(&export, page(Include::None, Cap::None, Packaging::Zip));
    assert!(none.is_empty());
    assert_eq!(over_cap, 0);
}

#[test]
fn oversize_files_give_no_job() {
    let export = export(vec![
        line(Some(attachment("images", "a.png", Some(26_000_000)))),
        line(Some(attachment("images", "b.png", Some(100_000_001)))),
    ]);
    let (jobs, over_cap) = jobs_of(&export, page(Include::All, Cap::Mb25, Packaging::Zip));
    assert!(jobs.is_empty());
    assert_eq!(over_cap, 2);
}

#[test]
fn sourceless_file_makes_no_job() {
    let mut no_source = attachment("images", "a.png", Some(1));
    no_source.source = None;
    let export = export(vec![line(Some(no_source))]);
    let (jobs, over_cap) = jobs_of(&export, page(Include::All, Cap::None, Packaging::Zip));
    assert!(jobs.is_empty());
    assert_eq!(over_cap, 0);
}

fn image_event(id: &str, name: &str, media: &str, size: u64, ts: u64) -> Raw<AnyTimelineEvent> {
    Raw::new(&serde_json::json!({
        "type": "m.room.message",
        "event_id": id,
        "sender": "@alice:localhost",
        "origin_server_ts": ts,
        "content": {
            "msgtype": "m.image",
            "body": name,
            "url": format!("mxc://localhost/{media}"),
            "info": {"mimetype": "image/jpeg", "size": size}
        }
    }))
    .expect("raw json")
    .cast_unchecked()
}

// A room with a small image whose name reaches for a parent folder, and an image over the limit.
// Both download endpoints answer.
async fn room_with_pictures(server: &MatrixMockServer) -> Room {
    let room = crate::test_support::mock_joined_room(server, room_id!("!pics:localhost")).await;
    server
        .mock_room_messages()
        .ok(RoomMessagesResponseTemplate::default().events(vec![
            image_event("$big", "big.jpg", "big", 900_000_000, 2_000),
            image_event("$cat", "../../cat.jpg", "cat", 23, 1_000),
        ]))
        .mount()
        .await;
    server.mock_media_download().ok_image().mount().await;
    server.mock_authed_media_download().ok_image().mount().await;
    room
}

fn plan_in(dir: &Path, options: ExportOptions) -> Plan {
    Plan {
        options,
        staging: dir.join(".Apple.html.partial"),
        chosen_name: "Apple.html".to_owned(),
        parent: Some(dir.to_path_buf()),
    }
}

#[test]
fn page_folder_downloads_small_file() {
    on_app_runtime(async {
        let server = MatrixMockServer::new().await;
        let room = room_with_pictures(&server).await;
        let dir = tempfile::tempdir().expect("a folder");
        let plan = plan_in(
            dir.path(),
            page(Include::All, Cap::Mb25, Packaging::PageAndFolder),
        );
        let progress = Arc::new(ExportProgress::default());
        let summary = run(
            room,
            plan.clone(),
            Arc::clone(&progress),
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .expect("an export");
        assert_eq!((summary.messages, summary.files), (2, 1));
        assert_eq!((summary.over_cap, summary.failed), (1, 0));
        let folder = summary.folder.expect("a folder");
        assert_eq!(folder, dir.path().join("Apple files"));
        assert_eq!(
            std::fs::read(folder.join("cat.jpg")).expect("the copy"),
            b"binaryjpegfullimagedata"
        );
        let page = std::fs::read_to_string(&plan.staging).expect("the page");
        assert!(page.contains("src=\"Apple%20files/cat.jpg\""));
        assert!(
            page.contains("mxc://localhost/big"),
            "large file stays link"
        );
        let done = progress.snapshot();
        assert_eq!((done.files_done, done.files_total), (1, 1));
    });
}

#[test]
fn stopped_export_writes_nothing() {
    on_app_runtime(async {
        let server = MatrixMockServer::new().await;
        let room = room_with_pictures(&server).await;
        let dir = tempfile::tempdir().expect("a folder");
        let plan = plan_in(
            dir.path(),
            page(Include::All, Cap::None, Packaging::PageAndFolder),
        );
        let outcome = run(
            room,
            plan,
            Arc::new(ExportProgress::default()),
            Arc::new(AtomicBool::new(true)),
        )
        .await;
        assert_eq!(outcome, Err(Failure::Stopped));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    });
}

#[test]
fn text_export_downloads_nothing() {
    on_app_runtime(async {
        let server = MatrixMockServer::new().await;
        let room = room_with_pictures(&server).await;
        let dir = tempfile::tempdir().expect("a folder");
        let mut plan = plan_in(dir.path(), ExportOptions::default());
        plan.options.format = ExportFormat::Text;
        let progress = Arc::new(ExportProgress::default());
        let summary = run(
            room,
            plan.clone(),
            Arc::clone(&progress),
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .expect("an export");
        assert_eq!((summary.files, summary.folder), (0, None));
        assert!(std::fs::read_to_string(&plan.staging)
            .unwrap()
            .contains("mxc://localhost/cat"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        assert_eq!(progress.snapshot().files_total, 0);
    });
}

#[test]
fn text_export_sweeps_stale_staging() {
    on_app_runtime(async {
        let server = MatrixMockServer::new().await;
        let room = room_with_pictures(&server).await;
        let dir = tempfile::tempdir().expect("a folder");
        let then = std::time::SystemTime::now()
            - super::super::sweep::STALE_AFTER
            - std::time::Duration::from_secs(3600);
        let leftovers = [".breve-old123.partial", ".breve-Apple.html.4242-3.partial"];
        for name in leftovers
            .iter()
            .chain(&[".breve-fresh9.partial", "notes.txt"])
        {
            std::fs::write(dir.path().join(name), b"decrypted").expect("a file");
        }
        for name in leftovers {
            std::fs::File::open(dir.path().join(name))
                .and_then(|file| file.set_modified(then))
                .expect("a time of change");
        }
        let mut plan = plan_in(dir.path(), ExportOptions::default());
        plan.options.format = ExportFormat::Text;
        run(
            room,
            plan,
            Arc::new(ExportProgress::default()),
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .expect("an export");
        for name in leftovers {
            assert!(!dir.path().join(name).exists(), "{name} stayed");
        }
        for name in [".breve-fresh9.partial", "notes.txt"] {
            assert!(dir.path().join(name).exists(), "{name} went");
        }
    });
}

#[test]
fn zip_holds_page_and_copy() {
    on_app_runtime(async {
        let server = MatrixMockServer::new().await;
        let room = room_with_pictures(&server).await;
        let dir = tempfile::tempdir().expect("a folder");
        let mut plan = plan_in(dir.path(), page(Include::All, Cap::Mb25, Packaging::Zip));
        plan.chosen_name = "Apple.zip".to_owned();
        let summary = run(
            room,
            plan.clone(),
            Arc::new(ExportProgress::default()),
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .expect("an export");
        assert_eq!((summary.files, summary.folder), (1, None));
        let archive =
            zip::ZipArchive::new(std::fs::File::open(&plan.staging).unwrap()).expect("a zip");
        let names: Vec<String> = archive
            .file_names()
            .map(|name| name.expect("a name").into_owned())
            .collect();
        assert!(
            names.iter().any(|n| n == "Apple files/cat.jpg"),
            "{names:?}"
        );
        assert!(names.iter().any(|n| n == "Apple.html"), "{names:?}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    });
}

#[test]
fn panicked_write_leaves_files_removable() {
    let parent = tempfile::tempdir().expect("a folder");
    let sink = Sink::folder(parent.path(), "export").expect("the folder of files");
    let (sink, first) = put_kept(sink, |sink| sink.put("a.png", "image", None, b"secret"));
    first.expect("the first file is written");
    let Sink::Folder { dir: folder, .. } = &sink else {
        panic!("a folder sink");
    };
    let folder = folder.clone();
    let listed = |dir: &std::path::Path| {
        std::fs::read_dir(dir).map_or(0, |entries| {
            entries
                .flatten()
                .filter(|entry| entry.file_name() != crate::matrix::export::sweep::MARK)
                .count()
        })
    };
    assert_eq!(listed(&folder), 1, "{folder:?} holds the first file");

    let (sink, second) = put_kept(sink, |_| -> Result<String, Failure> {
        panic!("the write broke")
    });
    assert!(second.is_err(), "panic fails");
    sink.discard(&parent.path().join("staging"));
    assert!(!folder.exists(), "discard removes file");
}

#[test]
fn skips_count_in_own_field() {
    let mut summary = Summary::default();
    for skip in [Skip::Failed, Skip::OverCap, Skip::OverBudget, Skip::Unsaved] {
        skip.tally(&mut summary);
    }
    Skip::Failed.tally(&mut summary);
    assert_eq!(
        summary,
        Summary {
            failed: 2,
            over_cap: 1,
            over_budget: 1,
            unsaved: 1,
            ..Summary::default()
        }
    );
}
