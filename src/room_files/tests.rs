use super::*;

#[test]
fn growing_list_keeps_held_objects() {
    let store = gio::ListStore::new::<FileObject>();
    let first = FileObject::new(file(FileKind::Image, "a.png", "@alice:example.org", 2));
    store.append(&first);
    let mut older = file(FileKind::Image, "b.png", "@alice:example.org", 1);
    older.event_id = Some("$older:example.org".to_owned());
    let objects = reuse_objects(&store, vec![first.file().clone(), older]);
    assert_eq!(objects.len(), 2);
    assert_eq!(objects[0], first, "held object reused");
}

fn file(kind: FileKind, name: &str, sender: &str, ts: u64) -> RoomFile {
    RoomFile {
        event_id: Some(format!("${name}:example.org")),
        sender: sender.to_owned(),
        sender_id: format!("@{}:example.org", sender.to_lowercase()),
        timestamp_ms: ts,
        kind,
        file_name: name.to_owned(),
        mime: Some("image/png".to_owned()),
        size: Some(1024),
        caption: None,
        source: matrix_sdk::ruma::events::room::MediaSource::Plain(
            matrix_sdk::ruma::OwnedMxcUri::from("mxc://hs/a"),
        ),
        thumbnail_source: None,
        dimensions: None,
        duration: None,
        voice: false,
        sticker: false,
    }
}

fn loaded() -> RoomFilesView {
    let view = RoomFilesView::default();
    view.apply(crate::matrix::RoomFiles {
        files: vec![
            file(FileKind::Image, "holiday.png", "Alice", 300),
            file(FileKind::Video, "clip.mp4", "Bob", 200),
            file(FileKind::Document, "report.pdf", "Alice", 100),
        ],
        links: Vec::new(),

        next: None,

        ..Default::default()
    });
    view
}

// `search-changed` is delayed on purpose (GNOME behavior). Call the refilter directly.
fn search(view: &RoomFilesView, query: &str) {
    view.imp().search_entry.set_text(query);
    view.refilter();
}

fn shown(view: &RoomFilesView) -> Vec<String> {
    let store = view.imp().filtered.get().expect("the filter model");
    crate::support::list_model::items::<FileObject>(store)
        .map(|item| item.file().file_name.clone())
        .collect()
}

#[test]
fn sender_filter_lists_user_files() {
    skip_without_gtk!();
    let view = loaded();
    let senders = view.imp().sender_dropdown.get();
    assert!(senders.is_visible(), "two senders show choice");
    assert_eq!(senders.model().map(|model| model.n_items()), Some(3));
    senders.set_selected(2);
    assert_eq!(shown(&view), ["clip.mp4"], "the files of Bob");
    senders.set_selected(0);
    assert_eq!(shown(&view).len(), 3, "anyone again");
}

#[test]
fn filter_change_reuses_row_objects() {
    skip_without_gtk!();
    let view = loaded();
    let filtered = view.imp().filtered.get().expect("the filter model").clone();
    let object = |name: &str| {
        crate::support::list_model::items::<FileObject>(&filtered)
            .find(|item| item.file().file_name == name)
            .expect("the file")
    };
    let before = object("clip.mp4");
    view.imp().sender_dropdown.set_selected(2);
    assert_eq!(object("clip.mp4"), before);
    view.imp().sender_dropdown.set_selected(0);
    assert_eq!(object("clip.mp4"), before);
}

#[test]
fn time_sort_splits_by_day() {
    const DAY: u64 = 86_400_000;
    const NOON: u64 = 1_772_625_600_000;
    skip_without_gtk!();
    let view = RoomFilesView::default();
    view.apply(crate::matrix::RoomFiles {
        files: vec![
            file(FileKind::Image, "a.png", "Alice", NOON + DAY),
            file(FileKind::Image, "b.png", "Alice", NOON + 60_000),
            file(FileKind::Image, "c.png", "Alice", NOON),
        ],
        links: Vec::new(),

        next: None,

        ..Default::default()
    });
    let sections = view.imp().sections.get().expect("sections").clone();
    let (start, end) = sections.section(0);
    assert_eq!((start, end), (0, 1), "newest day own section");
    assert_eq!(sections.section(1), (1, 3), "day before has two");
    view.imp().sort.set(FileSort::Name);
    view.refilter();
    assert_eq!(sections.section(0), (0, 3), "name sort, no days");
}

#[test]
fn gallery_views_share_one_store() {
    skip_without_gtk!();
    let view = RoomFilesView::default();
    assert!(view.imp().store.get().is_some());
    assert!(view.imp().files_grid.model().is_some());
    assert!(view.imp().files_list.model().is_some());
    // One filter tab per kind, plus "All" and "Links".
    assert_eq!(view.imp().kind_filters.observe_children().n_items(), 7);
}

#[test]
fn kind_filters_gifs_after_images() {
    let at = |kind| CHIPS.iter().position(|tab| *tab == Chip::Files(Some(kind)));
    for kind in [
        FileKind::Image,
        FileKind::Gif,
        FileKind::Video,
        FileKind::Audio,
        FileKind::Document,
    ] {
        assert!(at(kind).is_some(), "{kind:?} has no filter");
    }
    assert_eq!(at(FileKind::Gif), at(FileKind::Image).map(|tab| tab + 1));
    assert_eq!(CHIPS[0], Chip::Files(None), "All comes first");
    assert_eq!(CHIPS.last(), Some(&Chip::Links), "Links comes last");
}

#[test]
fn image_gif_filters_split_kinds() {
    skip_without_gtk!();
    let view = RoomFilesView::default();
    view.apply(crate::matrix::RoomFiles {
        files: vec![
            file(FileKind::Image, "still.png", "Alice", 300),
            file(FileKind::Gif, "party.gif", "Bob", 200),
            file(FileKind::Document, "report.pdf", "Alice", 100),
        ],
        links: Vec::new(),

        next: None,

        ..Default::default()
    });
    view.imp().kind.set(Some(FileKind::Image));
    view.refilter();
    assert_eq!(shown(&view), ["still.png"]);

    view.imp().kind.set(Some(FileKind::Gif));
    view.refilter();
    assert_eq!(shown(&view), ["party.gif"]);

    view.imp().kind.set(None);
    view.refilter();
    assert_eq!(shown(&view).len(), 3, "All includes GIFs");
}

#[test]
fn kind_filter_narrows_all_restores() {
    skip_without_gtk!();
    let view = loaded();
    assert_eq!(shown(&view).len(), 3);

    view.imp().kind.set(Some(FileKind::Image));
    view.refilter();
    assert_eq!(shown(&view), ["holiday.png"]);

    view.imp().kind.set(None);
    view.refilter();
    assert_eq!(shown(&view).len(), 3);
}

#[test]
fn search_matches_name_and_sender() {
    skip_without_gtk!();
    let view = loaded();
    search(&view, "bob");
    assert_eq!(shown(&view), ["clip.mp4"]);

    search(&view, "");
    assert_eq!(shown(&view).len(), 3);
}

#[test]
fn order_applies_to_filtered_set() {
    skip_without_gtk!();
    let view = loaded();
    view.imp().sort.set(FileSort::Oldest);
    view.refilter();
    assert_eq!(shown(&view), ["report.pdf", "clip.mp4", "holiday.png"]);

    view.imp().sort.set(FileSort::Name);
    view.refilter();
    assert_eq!(shown(&view), ["clip.mp4", "holiday.png", "report.pdf"]);
}

#[test]
fn empty_search_not_first_run() {
    skip_without_gtk!();
    let view = loaded();
    search(&view, "nothing matches this");
    assert_eq!(
        view.imp().content_stack.visible_child_name().as_deref(),
        Some("empty")
    );
    assert_eq!(view.imp().empty_page.title(), "No matching files");

    let fresh = RoomFilesView::default();
    fresh.apply(crate::matrix::RoomFiles {
        files: Vec::new(),
        links: Vec::new(),

        next: None,

        ..Default::default()
    });
    assert_eq!(fresh.imp().empty_page.title(), "No files yet");
}

#[test]
fn partial_scan_has_coverage_note() {
    skip_without_gtk!();
    let view = RoomFilesView::default();
    view.apply(crate::matrix::RoomFiles {
        files: vec![file(FileKind::Image, "a.png", "Alice", 1)],
        links: Vec::new(),

        next: Some("older".to_owned()),

        ..Default::default()
    });
    assert!(view.imp().coverage_label.is_visible());
    assert!(!view.imp().coverage_label.text().is_empty());
    assert!(
        view.imp().load_older_button.get_visible(),
        "the way further back"
    );

    view.apply(crate::matrix::RoomFiles {
        files: vec![file(FileKind::Image, "a.png", "Alice", 1)],
        links: Vec::new(),

        next: None,

        ..Default::default()
    });
    assert!(!view.imp().coverage_label.is_visible());
    assert!(
        !view.imp().load_older_button.get_visible(),
        "nothing is older"
    );
}

#[test]
fn older_files_append_to_list() {
    skip_without_gtk!();
    let view = RoomFilesView::default();
    view.apply(crate::matrix::RoomFiles {
        files: vec![file(FileKind::Image, "new.png", "Alice", 2)],
        links: Vec::new(),

        next: Some("older".to_owned()),

        ..Default::default()
    });
    assert_eq!(view.imp().scan_from.borrow().as_deref(), Some("older"));
    view.apply(crate::matrix::RoomFiles {
        files: vec![file(FileKind::Image, "old.png", "Alice", 1)],
        links: Vec::new(),

        next: None,

        ..Default::default()
    });
    let names: Vec<String> = view
        .imp()
        .all_files
        .borrow()
        .iter()
        .map(|file| file.file_name.clone())
        .collect();
    assert_eq!(names, ["new.png", "old.png"]);
    assert_eq!(*view.imp().scan_from.borrow(), None);
    assert!(!view.imp().load_older_button.get_visible());
}

#[test]
fn failed_scan_offers_retry() {
    skip_without_gtk!();
    let view = RoomFilesView::default();
    view.imp().content_stack.set_visible_child_name("error");
    assert!(view.imp().retry_button.is_visible());
    view.imp().retry_button.emit_clicked();
    assert_eq!(
        view.imp().content_stack.visible_child_name().as_deref(),
        Some("loading"),
        "Try Again rescans"
    );
}

#[test]
fn coverage_note_names_load_button() {
    skip_without_gtk!();
    let view = RoomFilesView::default();
    view.apply(crate::matrix::RoomFiles {
        files: vec![file(FileKind::Image, "a.png", "Alice", 1)],
        links: Vec::new(),

        next: Some("older".to_owned()),

        ..Default::default()
    });
    assert_eq!(
        view.imp().coverage_label.text(),
        "Showing files from recent history."
    );
    assert_eq!(
        view.imp().load_older_button.label().as_deref(),
        Some("Load Older Files")
    );
}

#[test]
fn refilter_closes_panel_of_hidden_file() {
    skip_without_gtk!();
    let view = loaded();
    view.imp()
        .detail_event
        .replace(Some("$holiday.png:example.org".to_owned()));
    view.imp().split.set_show_sidebar(true);
    search(&view, "holiday");
    assert!(view.imp().split.shows_sidebar());
    search(&view, "clip");
    assert!(!view.imp().split.shows_sidebar());
}

#[test]
fn refilter_hides_dropped_file_panel() {
    skip_without_gtk!();
    let view = loaded();
    view.imp().split.set_show_sidebar(true);
    search(&view, "holiday");
    assert!(!view.imp().split.shows_sidebar(), "panel closes");
}

fn link_sent(event_id: &str, sender: &str, ts: u64, url: &str) -> crate::matrix::FoundLinks {
    crate::matrix::FoundLinks::Sent {
        share: crate::matrix::LinkShare {
            event_id: event_id.to_owned(),
            sender: sender.to_owned(),
            sender_id: format!("@{}:example.org", sender.to_lowercase()),
            timestamp_ms: ts,
            body: format!("look at {url}"),
        },
        urls: vec![url.to_owned()],
    }
}

// Three files, plus three messages that sent two URLs.
fn with_links() -> RoomFilesView {
    let view = RoomFilesView::default();
    view.apply(crate::matrix::RoomFiles {
        files: vec![
            file(FileKind::Image, "holiday.png", "Alice", 300),
            file(FileKind::Document, "report.pdf", "Alice", 100),
        ],
        links: vec![
            link_sent("$3", "Cy", 30, "https://docs.example/a"),
            link_sent("$2", "Alice", 20, "https://news.example/b"),
            link_sent("$1", "Alice", 10, "https://docs.example/a"),
        ],
        next: None,
        ..Default::default()
    });
    view
}

fn shown_links(view: &RoomFilesView) -> Vec<String> {
    let filtered = &view.imp().links.get().expect("the links").filtered;
    crate::support::list_model::items::<links::LinkObject>(filtered)
        .map(|item| item.link().url.clone())
        .collect()
}

#[test]
fn links_chip_lists_each_url() {
    skip_without_gtk!();
    let view = with_links();
    view.choose(Chip::Links);
    let imp = view.imp();
    assert_eq!(
        imp.view_stack.visible_child_name().as_deref(),
        Some("links")
    );
    assert!(!imp.grid_toggle.is_sensitive(), "links have no gallery");
    assert_eq!(
        shown_links(&view),
        ["https://docs.example/a", "https://news.example/b"]
    );
    let sorts = imp.sort_dropdown.model().map(|model| model.n_items());
    assert_eq!(sorts, Some(4), "no sort by size");

    view.choose(Chip::Files(None));
    assert_eq!(imp.view_stack.visible_child_name().as_deref(), Some("grid"));
    assert!(imp.grid_toggle.is_sensitive());
    assert_eq!(shown(&view).len(), 2, "All has files only");
}

#[test]
fn search_and_sender_narrow_links() {
    skip_without_gtk!();
    let view = with_links();
    view.choose(Chip::Links);
    search(&view, "news");
    assert_eq!(shown_links(&view), ["https://news.example/b"]);
    search(&view, "");
    let senders = view.imp().sender_dropdown.get();
    assert_eq!(
        senders.model().map(|model| model.n_items()),
        Some(3),
        "Anyone, Alice, Cy (sent only a link)"
    );
    senders.set_selected(2);
    assert_eq!(shown_links(&view), ["https://docs.example/a"]);
}

#[test]
fn url_sort_survives_chip_change() {
    skip_without_gtk!();
    let view = with_links();
    view.choose(Chip::Links);
    view.imp().sort_dropdown.set_selected(1);
    assert_eq!(view.imp().sort.get(), FileSort::Oldest);
    assert_eq!(
        shown_links(&view),
        ["https://news.example/b", "https://docs.example/a"],
        "docs.example resent later"
    );
    view.choose(Chip::Files(None));
    assert_eq!(view.imp().sort.get(), FileSort::Oldest, "files keep order");
}

#[test]
fn empty_states_explain_themselves() {
    skip_without_gtk!();
    let view = loaded();
    view.choose(Chip::Links);
    assert_eq!(
        view.imp().content_stack.visible_child_name().as_deref(),
        Some("empty")
    );
    assert_eq!(view.imp().empty_page.title(), "No links yet");

    let view = with_links();
    view.choose(Chip::Links);
    search(&view, "nothing matches this");
    assert_eq!(view.imp().empty_page.title(), "No matching links");
}

#[test]
fn link_panel_follows_listing_chips() {
    skip_without_gtk!();
    let view = with_links();
    view.choose(Chip::Links);
    view.imp()
        .detail_link
        .replace(Some("https://news.example/b".to_owned()));
    view.imp().split.set_show_sidebar(true);
    search(&view, "news");
    assert!(view.imp().split.shows_sidebar());
    search(&view, "docs");
    assert!(!view.imp().split.shows_sidebar());

    view.imp().split.set_show_sidebar(true);
    view.choose(Chip::Files(None));
    assert!(!view.imp().split.shows_sidebar(), "file list closes panel");
}

#[test]
fn new_open_forgets_links() {
    skip_without_gtk!();
    let view = with_links();
    let links = view.imp().links.get().expect("the links");
    assert!(!links.is_empty());
    links.clear();
    assert!(links.is_empty());
}

#[test]
fn scan_failure_leaves_links_shown() {
    skip_without_gtk!();
    let view = RoomFilesView::default();
    view.apply(crate::matrix::RoomFiles {
        files: Vec::new(),
        links: vec![link_sent("$1", "Ana", 1, "https://a.example/")],
        next: Some("older".to_owned()),
        ..Default::default()
    });
    view.choose(Chip::Links);
    view.scan_failed();
    assert_eq!(
        view.imp().content_stack.visible_child_name().as_deref(),
        Some("files"),
        "links stay shown"
    );

    let empty = RoomFilesView::default();
    empty.scan_failed();
    assert_eq!(
        empty.imp().content_stack.visible_child_name().as_deref(),
        Some("error")
    );
}

#[test]
fn coverage_note_counts_unreadable_messages() {
    assert_eq!(super::coverage_note(true, 0), None);
    let partial = super::coverage_note(false, 0).expect("a partial scan");
    assert!(!partial.contains("can't read"));
    let both = super::coverage_note(false, 3).expect("both");
    assert!(both.starts_with(&partial));
    assert!(both.contains("can't read 3 messages"));
    let one = super::coverage_note(true, 1).expect("one");
    assert!(one.contains("can't read 1 message,"));
}

#[test]
fn new_scan_retires_older() {
    skip_without_gtk!();
    let (_server, room) =
        glib::MainContext::new().block_on(crate::test_support::on_runtime(async {
            let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(
                &server,
                matrix_sdk::ruma::room_id!("!files:localhost"),
            )
            .await;
            (server, room)
        }));
    let view = RoomFilesView::default();
    view.open(room.clone());
    let first = view.imp().scan_load.current();
    view.open(room);
    assert!(!view.imp().scan_load.is_current(first));
}
