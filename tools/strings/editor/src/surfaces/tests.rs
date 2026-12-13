// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

use super::*;

fn surface(id: &str) -> Surface {
    Surface {
        id: id.to_owned(),
        group: "Group".to_owned(),
        title: id.to_uppercase(),
    }
}

fn entry(id: &str) -> Entry {
    Entry {
        id: id.to_owned(),
        ..Entry::default()
    }
}

#[test]
fn each_answer_of_breve_parses() {
    let list = r#"{"surfaces":[{"id":"about","group":"Help","title":"About"},{"id":"bad"}]}"#;
    assert_eq!(
        parse(list),
        Some(Answer::List(vec![Surface {
            id: "about".to_owned(),
            group: "Help".to_owned(),
            title: "About".to_owned(),
        }]))
    );
    assert_eq!(
        parse(r#"{"opened":"about","texts":["About",3,"Version"]}"#),
        Some(Answer::Opened {
            id: "about".to_owned(),
            texts: vec!["About".to_owned(), "Version".to_owned()],
        })
    );
    assert_eq!(
        parse(r#"{"failed":"room-menu","why":"Open a conversation first."}"#),
        Some(Answer::Failed {
            id: "room-menu".to_owned(),
            why: "Open a conversation first.".to_owned(),
        })
    );
    assert_eq!(
        parse(r#"{"error":"the line is not JSON"}"#),
        Some(Answer::Error("the line is not JSON".to_owned()))
    );
}

#[test]
fn non_answer_line_gives_nothing() {
    assert_eq!(parse(""), None);
    assert_eq!(parse("not json"), None);
    assert_eq!(parse(r#"{"failed":"x"}"#), None);
    assert_eq!(parse(r#"{"other":1}"#), None);
}

#[test]
fn request_line_escapes_id() {
    let line = open_request("a\"b");
    assert_eq!(line.matches('\n').count(), 1);
    let value: serde_json::Value = serde_json::from_str(line.trim_end()).unwrap();
    assert_eq!(value["open"], "a\"b");
    assert!(list_request().ends_with('\n'));
}

#[test]
fn next_skips_done_and_wraps() {
    let surfaces = vec![surface("a"), surface("b"), surface("c")];
    let mut done = BTreeSet::new();
    assert_eq!(next_after(&surfaces, None, &done).unwrap().id, "a");
    assert_eq!(next_after(&surfaces, Some("a"), &done).unwrap().id, "b");
    assert_eq!(next_after(&surfaces, Some("c"), &done).unwrap().id, "a");
    done.insert("b".to_owned());
    assert_eq!(next_after(&surfaces, Some("a"), &done).unwrap().id, "c");
    assert_eq!(next_after(&surfaces, Some("gone"), &done).unwrap().id, "a");
    done.extend(["a".to_owned(), "c".to_owned()]);
    assert!(next_after(&surfaces, Some("a"), &done).is_none());
    assert!(next_after(&[], None, &done).is_none());
}

#[test]
fn surface_strings_prefer_exact_entry() {
    let entries = vec![entry("Open"), entry("{n} new"), entry("Open")];
    let found = entries_of(
        &entries,
        &["Open".to_owned(), "3 new".to_owned(), "Ada".to_owned()],
    );
    assert_eq!(found.into_iter().collect::<Vec<_>>(), vec![0, 1, 2]);
    assert!(entries_of(&entries, &[]).is_empty());
}

#[test]
fn done_marks_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("po")).unwrap();
    assert!(read_done(dir.path()).unwrap().is_empty());
    let done: BTreeSet<String> = ["about".to_owned(), "help".to_owned()].into();
    write_done(dir.path(), &done).unwrap();
    assert_eq!(read_done(dir.path()).unwrap(), done);
    write_done(dir.path(), &BTreeSet::new()).unwrap();
    assert!(read_done(dir.path()).unwrap().is_empty());
}

#[test]
fn unreadable_done_file_errors() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(done_path(dir.path())).unwrap();
    assert!(read_done(dir.path()).is_err());
}

#[test]
fn question_gets_socket_answer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        assert_eq!(line, open_request("about"));
        (&stream)
            .write_all(b"{\"opened\":\"about\",\"texts\":[\"About\"]}\n")
            .unwrap();
    });
    let answer = ask_at(&path, &open_request("about")).unwrap();
    server.join().unwrap();
    assert_eq!(
        answer,
        Answer::Opened {
            id: "about".to_owned(),
            texts: vec!["About".to_owned()],
        }
    );
}

#[test]
fn no_listener_says_start_preview() {
    let dir = tempfile::tempdir().unwrap();
    let why = ask_at(&dir.path().join("none.sock"), &list_request()).unwrap_err();
    assert!(why.contains("Preview"), "{why}");
}

#[test]
fn non_answer_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        (&stream).write_all(b"garbage\n").unwrap();
    });
    assert!(ask_at(&path, &list_request()).is_err());
    server.join().unwrap();
}
