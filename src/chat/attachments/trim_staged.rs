//! Trim Sound form of the confirm dialog, and the swap of the trimmed file into the batch.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;

use super::staged::{Source, Staged};
use crate::domain::trim::{clock, Trim};

/// Local sounds the system can decode and write as Opus.
pub(super) fn trims(file: &Staged) -> bool {
    matches!(file.source, Source::File(_))
        && file.mime.starts_with("audio/")
        && crate::support::media_trim::available()
}

pub(super) fn button(
    file: &Staged,
    batch: &Rc<RefCell<Vec<Staged>>>,
    done: impl Fn(Staged) + 'static,
) -> gtk::Button {
    let button = gtk::Button::with_mnemonic(&gettextrs::gettext("_Trim"));
    let Source::File(path) = file.source.clone() else {
        return button;
    };
    let (source, name) = (file.source.clone(), file.name.clone());
    let batch = batch.clone();
    let done: Rc<dyn Fn(Staged)> = Rc::new(done);
    button.connect_clicked(move |button| {
        let (path, name, source, batch, done) = (
            path.clone(),
            name.clone(),
            source.clone(),
            batch.clone(),
            done.clone(),
        );
        let parent = button.clone().upcast::<gtk::Widget>();
        glib::spawn_future_local(async move {
            let probe = path.clone();
            let length =
                gtk::gio::spawn_blocking(move || crate::support::media_trim::duration(&probe))
                    .await;
            let Ok(Ok(length)) = length else {
                crate::support::widgets::toast_near(
                    &parent,
                    &gettextrs::gettext("Couldn't read this audio file"),
                );
                return;
            };
            present(&parent, path, name, length, move |new| {
                if super::crop_staged::replace(&mut batch.borrow_mut(), &source, new.clone()) {
                    done(new);
                }
            });
        });
    });
    button
}

fn slider_row(title: &str, length: Duration, at: Duration) -> (adw::ActionRow, gtk::Scale) {
    let scale = gtk::Scale::with_range(
        gtk::Orientation::Horizontal,
        0.0,
        length.as_secs_f64().max(0.1),
        0.1,
    );
    scale.set_value(at.as_secs_f64());
    scale.set_hexpand(true);
    scale.set_width_request(260);
    scale.set_draw_value(false);
    scale.update_property(&[gtk::accessible::Property::Label(title)]);
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(clock(at))
        .build();
    row.add_suffix(&scale);
    (row, scale)
}

struct Parts {
    form: crate::support::dialog::Form,
    rows: gtk::ListBox,
    start_row: adw::ActionRow,
    start: gtk::Scale,
    end_row: adw::ActionRow,
    end: gtk::Scale,
    kept: gtk::Label,
}

fn build(name: &str, length: Duration) -> Parts {
    let form = crate::support::dialog::Form::new(
        &gettextrs::gettext("Trim Sound"),
        name,
        &gettextrs::gettext("_Trim"),
    );
    let (start_row, start) = slider_row(&gettextrs::gettext("Start"), length, Duration::ZERO);
    let (end_row, end) = slider_row(&gettextrs::gettext("End"), length, length);
    let kept = gtk::Label::builder()
        .css_classes(["dimmed", "caption", "numeric"])
        .xalign(0.0)
        .build();
    let rows = crate::support::widgets::boxed_list();
    rows.append(&start_row);
    rows.append(&end_row);
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .margin_start(12)
        .margin_end(12)
        .margin_top(12)
        .margin_bottom(12)
        .build();
    body.append(&rows);
    body.append(&kept);
    form.set_body(&body);
    Parts {
        form,
        rows,
        start_row,
        start,
        end_row,
        end,
        kept,
    }
}

fn show(parts: &Parts, trim: Trim, busy: bool) {
    parts.form.action.set_sensitive(!busy && !trim.is_whole());
    parts
        .kept
        .set_label(&gettextrs::gettext("{length} kept").replace("{length}", &clock(trim.kept())));
    parts.start_row.set_subtitle(&clock(trim.start));
    parts.end_row.set_subtitle(&clock(trim.end));
    parts.start.set_value(trim.start.as_secs_f64());
    parts.end.set_value(trim.end.as_secs_f64());
}

// Closing before the cut finishes drops the cut.
fn present(
    parent: &gtk::Widget,
    path: std::path::PathBuf,
    name: String,
    length: Duration,
    on_done: impl Fn(Staged) + 'static,
) {
    let parts = Rc::new(build(&name, length));
    let trim = Rc::new(Cell::new(Trim::whole(length)));
    let busy = Rc::new(Cell::new(false));
    show(&parts, trim.get(), false);
    for (scale, is_start) in [(&parts.start, true), (&parts.end, false)] {
        // The parts own the slider, so the handler holds them weakly.
        let (held, weak, busy) = (trim.clone(), Rc::downgrade(&parts), busy.clone());
        scale.connect_value_changed(move |scale| {
            let mut now = held.get();
            let at = Duration::from_secs_f64(scale.value().max(0.0));
            if is_start {
                now.set_start(at);
            } else {
                now.set_end(at);
            }
            if let (true, Some(parts)) = (now != held.get(), weak.upgrade()) {
                held.set(now);
                show(&parts, now, busy.get());
            }
        });
    }
    crate::support::hold::hold_until_closed(&parts.form.dialog, parts.clone());
    let closed = Rc::new(Cell::new(false));
    let flag = closed.clone();
    parts.form.dialog.connect_closed(move |_| flag.set(true));
    let on_done: Rc<dyn Fn(Staged)> = Rc::new(on_done);
    let (weak, toast_at) = (Rc::downgrade(&parts), parent.downgrade());
    parts.form.action.connect_clicked(move |action| {
        if busy.replace(true) {
            return;
        }
        action.set_sensitive(false);
        if let Some(parts) = weak.upgrade() {
            parts.rows.set_sensitive(false);
        }
        let now = trim.get();
        let (path, name, weak, toast_at, on_done, closed) = (
            path.clone(),
            name.clone(),
            weak.clone(),
            toast_at.clone(),
            on_done.clone(),
            closed.clone(),
        );
        glib::spawn_future_local(async move {
            let done = gtk::gio::spawn_blocking(move || {
                crate::support::media_trim::trim_file(&path, &name, now.start, now.end).map(|out| {
                    let size = std::fs::metadata(&out).map_or(0, |meta| meta.len());
                    (out, size)
                })
            })
            .await;
            finish(
                done.ok(),
                closed.get(),
                weak.upgrade(),
                toast_at.upgrade(),
                &*on_done,
            );
        });
    });
    parts.form.dialog.present(Some(parent));
}

// If the dialog closed before the trim ended, delete the clip and its temporary folder.
fn finish(
    done: Option<Result<(std::path::PathBuf, u64), crate::support::media_trim::TrimError>>,
    closed: bool,
    parts: Option<Rc<Parts>>,
    toast_at: Option<gtk::Widget>,
    on_done: &dyn Fn(Staged),
) {
    let out = match done {
        Some(Ok(out)) => Some(out),
        Some(Err(error)) => {
            tracing::warn!(?error, "audio trim failed");
            None
        }
        None => None,
    };
    if closed {
        if let Some(folder) = out.as_ref().and_then(|(out, _)| out.parent()) {
            crate::logging::warn_err(
                "failed to remove dropped trim",
                std::fs::remove_dir_all(folder),
            );
        }
        return;
    }
    if let Some(parts) = parts {
        parts.form.dialog.close();
    }
    let Some((out, size)) = out else {
        if let Some(parent) = toast_at {
            crate::support::widgets::toast_near(
                &parent,
                &gettextrs::gettext("Couldn't trim the audio"),
            );
        }
        return;
    };
    let name = out
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_owned();
    on_done(Staged {
        source: Source::File(out),
        mime: "audio/ogg".to_owned(),
        name,
        size,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, mime: &str) -> Staged {
        Staged {
            source: Source::File(name.into()),
            mime: mime.to_owned(),
            name: name.to_owned(),
            size: 10,
        }
    }

    #[test]
    fn only_local_sound_trims() {
        let can = crate::support::media_trim::available();
        assert_eq!(trims(&file("a.mp3", "audio/mpeg")), can);
        assert!(!trims(&file("a.mp4", "video/mp4")), "a video waits");
        assert!(!trims(&file("a.png", "image/png")));
    }

    #[test]
    fn cut_after_close_is_dropped() {
        let dir = tempfile::tempdir().expect("a folder");
        let folder = dir.path().join("0123");
        std::fs::create_dir(&folder).expect("a folder");
        let out = folder.join("talk.ogg");
        std::fs::write(&out, b"ogg").expect("written");
        let given = Rc::new(Cell::new(false));
        let sink = given.clone();
        finish(Some(Ok((out, 3))), true, None, None, &move |_| {
            sink.set(true);
        });
        assert!(!given.get());
        assert!(!folder.exists());
    }

    #[test]
    fn cut_returns_ogg_file() {
        let dir = tempfile::tempdir().expect("a folder");
        let out = dir.path().join("talk.ogg");
        std::fs::write(&out, b"ogg").expect("written");
        let given = Rc::new(RefCell::new(None));
        let sink = given.clone();
        finish(
            Some(Ok((out.clone(), 3))),
            false,
            None,
            None,
            &move |staged| {
                sink.replace(Some(staged));
            },
        );
        let staged = given.borrow().clone().expect("a file");
        assert_eq!(staged.mime, "audio/ogg");
        assert_eq!(staged.size, 3);
        assert_eq!(staged.source, Source::File(out));
    }

    #[test]
    fn slider_row_states_its_time() {
        skip_without_gtk!();
        let (row, scale) = slider_row("Start", Duration::from_secs(90), Duration::from_secs(65));
        assert_eq!(row.subtitle().as_deref(), Some("1:05.0"));
        assert!((scale.value() - 65.0).abs() < 1e-9);
        assert!((scale.adjustment().upper() - 90.0).abs() < 1e-9);
    }
}
