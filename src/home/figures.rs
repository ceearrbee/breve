//! Home page figures at the three breakpoint widths, rendered off screen.
//! Run `cargo test --bin breve home::figures -- --ignored`. `BREVE_FIGURE_DIR` is the output.

use gtk::prelude::*;
use gtk::{gdk, gsk};

use super::HomeView;
use crate::models::{MentionLog, RoomObject, Roster};

struct Fake {
    id: &'static str,
    name: &'static str,
    space: &'static str,
    direct: bool,
    unread: u32,
    mention: bool,
    message: &'static str,
    // Minutes before now.
    age: u64,
}

const ROOMS: [Fake; 10] = [
    Fake {
        id: "!sam:hs",
        name: "Sam Patel",
        space: "",
        direct: true,
        unread: 2,
        mention: false,
        message: "are we still on for tonight?",
        age: 4,
    },
    Fake {
        id: "!rust:hs",
        name: "matrix-rust-sdk",
        space: "",
        direct: false,
        unread: 5,
        mention: false,
        message: "jplatte: the SDK bump is merged",
        age: 16,
    },
    Fake {
        id: "!reading:hs",
        name: "Reading",
        space: "Study group",
        direct: false,
        unread: 1,
        mention: true,
        message: "Devi: @you which chapter is it?",
        age: 48,
    },
    Fake {
        id: "!ana:hs",
        name: "Ana Ruiz",
        space: "",
        direct: true,
        unread: 1,
        mention: false,
        message: "thank you!",
        age: 180,
    },
    Fake {
        id: "!mum:hs",
        name: "Mum",
        space: "",
        direct: true,
        unread: 0,
        mention: false,
        message: "call me when you can",
        age: 900,
    },
    Fake {
        id: "!devi:hs",
        name: "Devi Rao",
        space: "",
        direct: true,
        unread: 0,
        mention: false,
        message: "sent a picture",
        age: 2000,
    },
    Fake {
        id: "!seminar:hs",
        name: "Seminar",
        space: "Study group",
        direct: false,
        unread: 0,
        mention: false,
        message: "the room is booked",
        age: 3000,
    },
    Fake {
        id: "!standup:hs",
        name: "Standup",
        space: "Work",
        direct: false,
        unread: 3,
        mention: false,
        message: "moved to Thursday",
        age: 4000,
    },
    Fake {
        id: "!gnome:hs",
        name: "GNOME hackers",
        space: "",
        direct: false,
        unread: 12,
        mention: false,
        message: "the release is out",
        age: 5000,
    },
    Fake {
        id: "!breve:hs",
        name: "breve",
        space: "",
        direct: false,
        unread: 0,
        mention: false,
        message: "welcome",
        age: 6000,
    },
];

const SPACES: [(&str, &str); 3] = [
    ("!study:hs", "Study group"),
    ("!work:hs", "Work"),
    ("!mozilla:hs", "Mozilla"),
];

const INVITES: [(&str, &str); 2] = [("!hackers:hs", "gnome-hackers"), ("!kim:hs", "Kim Novak")];

fn room_object(fake: &Fake, now_ms: u64) -> RoomObject {
    let object = glib::Object::new::<RoomObject>();
    object.set_room_id(fake.id);
    object.set_display_name(fake.name);
    object.set_is_direct(fake.direct);
    object.set_direct_user_id(if fake.direct { fake.id } else { "" });
    object.set_parent_space_name(fake.space);
    object.set_unread_count(fake.unread);
    object.set_has_unread(fake.unread > 0);
    object.set_has_mention(fake.mention);
    object.set_last_message(fake.message);
    object.set_last_ts(now_ms.saturating_sub(fake.age * 60 * 1000));
    object
}

fn fill_sample(object: &RoomObject) {
    match object.room_id().as_str() {
        "!sam:hs" => object.set_partner_status("Back on Monday"),
        "!ana:hs" => {
            object.set_partner_status("On a train");
            object.set_partner_call("In a call for 12 minutes");
        }
        "!standup:hs" => object.set_call_count(3u32),
        "!gnome:hs" => object.set_is_muted(true),
        _ => {}
    }
}

fn synthetic_roster() -> Roster {
    let roster = Roster::new();
    let now_ms = u64::try_from(glib::real_time() / 1000).unwrap_or(0);
    for fake in &ROOMS {
        let object = room_object(fake, now_ms);
        fill_sample(&object);
        roster.insert_synthetic(&object);
    }
    for (id, name) in SPACES {
        let space = glib::Object::new::<RoomObject>();
        space.set_room_id(id);
        space.set_display_name(name);
        space.set_is_space(true);
        roster.insert_synthetic(&space);
    }
    for (id, name) in INVITES {
        let invite = glib::Object::new::<RoomObject>();
        invite.set_room_id(id);
        invite.set_display_name(name);
        invite.set_is_invite(true);
        roster.insert_synthetic(&invite);
    }
    roster
}

fn space_children() -> std::collections::HashMap<String, std::collections::HashSet<String>> {
    let mut map = std::collections::HashMap::new();
    map.insert(
        "!study:hs".to_owned(),
        ["!reading:hs", "!seminar:hs"]
            .iter()
            .map(|id| (*id).to_owned())
            .collect(),
    );
    map.insert(
        "!work:hs".to_owned(),
        std::iter::once("!standup:hs".to_owned()).collect(),
    );
    map.insert("!mozilla:hs".to_owned(), std::collections::HashSet::new());
    map
}

pub(crate) fn load_style() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&crate::appearance::base_css());
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

pub(crate) fn render(widget: &impl IsA<gtk::Widget>, width: i32, height: i32, path: &str) {
    let window = gtk::Window::builder()
        .default_width(width)
        .default_height(height)
        .child(widget)
        .build();
    window.present();
    // The breakpoint bin reads the allocated width, which the first frame sets.
    let context = glib::MainContext::default();
    let mut spins = 0;
    while widget.as_ref().width() == 0 && spins < 5_000 {
        context.iteration(true);
        spins += 1;
    }
    for _ in 0..200 {
        while context.pending() {
            context.iteration(false);
        }
    }

    let paintable = gtk::WidgetPaintable::new(Some(widget));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, f64::from(width), f64::from(height));
    let Some(node) = snapshot.to_node() else {
        panic!("{path}: the page rendered no node");
    };
    let renderer = gsk::CairoRenderer::new();
    renderer.realize(None).expect("an off-screen renderer");
    let texture = renderer.render_texture(&node, None);
    texture.save_to_png(path).expect("the figure is written");
    renderer.unrealize();
    window.destroy();
}

fn busy_roster() -> Roster {
    let roster = Roster::new();
    let now_ms = u64::try_from(glib::real_time() / 1000).unwrap_or(0);
    let names = [
        "Matrix United",
        "RPG",
        "PopCulture",
        "Offtopic Space",
        "EFY",
        "MUD",
        "Photography & Videography",
        "Canada space",
    ];
    for (index, name) in names.iter().enumerate() {
        let space = glib::Object::new::<RoomObject>();
        space.set_room_id(format!("!space{index}:hs"));
        space.set_display_name(*name);
        space.set_is_space(true);
        roster.insert_synthetic(&space);
    }
    for index in 0..29 {
        let person = glib::Object::new::<RoomObject>();
        person.set_room_id(format!("!p{index}:hs"));
        person.set_display_name(format!("Person Number {index}"));
        person.set_is_direct(true);
        person.set_direct_user_id(format!("@p{index}:hs"));
        person.set_last_message("everything is a series of requirements");
        person.set_last_ts(now_ms.saturating_sub(index * 60 * 1000));
        roster.insert_synthetic(&person);
    }
    for index in 0..10 {
        let room = glib::Object::new::<RoomObject>();
        room.set_room_id(format!("!r{index}:hs"));
        room.set_display_name(format!("EFY / Frontend Web Development {index}"));
        room.set_unread_count(index + 1);
        room.set_has_unread(true);
        room.set_last_message("bkil: how about teaching them how to continue your research");
        room.set_last_ts(now_ms.saturating_sub(u64::from(index) * 90 * 1000));
        roster.insert_synthetic(&room);
    }
    roster
}

#[test]
#[ignore = "writes PNG files; run it to see Home at the size of a real account"]
fn render_busy_home_figure() {
    skip_without_gtk!();
    load_style();
    let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
    let roster = busy_roster();
    let mentions = MentionLog::default();
    let home = HomeView::default();
    home.set_roster(&roster);
    home.set_mention_log(&mentions);
    home.set_space_children_source(std::collections::HashMap::new);
    render(&home, 1080, 1400, &format!("{directory}/home-busy.png"));
}

#[test]
#[ignore = "writes PNG files; run it to rebuild the design figures"]
fn render_home_figures() {
    skip_without_gtk!();
    load_style();
    let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
    let roster = synthetic_roster();
    let mentions = MentionLog::default();
    mentions.record(&crate::matrix::MentionEntry {
        sender_id: String::new(),
        room_id: matrix_sdk::ruma::OwnedRoomId::try_from("!reading:hs").expect("a room id"),
        room_name: "Reading".to_owned(),
        sender: "Devi Rao".to_owned(),
        body: "which chapter is it this week?".to_owned(),
        event_id: matrix_sdk::ruma::OwnedEventId::try_from("$m:hs").expect("an event id"),
        timestamp_ms: u64::try_from(glib::real_time() / 1000).unwrap_or(0),
        emote: false,
    });

    for (width, height, name) in [(1180, 900, "home-wide.png"), (700, 900, "home-720sp.png")] {
        let home = HomeView::default();
        home.set_roster(&roster);
        home.set_mention_log(&mentions);
        home.set_space_children_source(space_children);
        render(&home, width, height, &format!("{directory}/{name}"));
    }
    let home = HomeView::default();
    home.set_roster(&Roster::new());
    home.set_mention_log(&MentionLog::default());
    render(&home, 700, 600, &format!("{directory}/home-quiet.png"));
}
