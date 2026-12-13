//! Crop button of the confirm dialog, and the swap of the cropped file into the batch.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;

use super::staged::{Source, Staged};

/// Local still images only. A crop drops animation frames, and stickers are remote.
pub(super) fn crops(file: &Staged) -> bool {
    matches!(file.source, Source::File(_)) && crate::dialogs::crop::can_crop(&file.mime)
}

pub(super) fn staged_of(cropped: crate::dialogs::crop::Cropped) -> Staged {
    Staged {
        source: Source::File(cropped.path),
        mime: cropped.mime,
        name: cropped.name,
        size: cropped.size,
    }
}

/// Returns `false` if the item with source `old` is gone, for instance after Remove.
pub(super) fn replace(batch: &mut [Staged], old: &Source, new: Staged) -> bool {
    match batch.iter_mut().find(|file| file.source == *old) {
        Some(slot) => {
            *slot = new;
            true
        }
        None => false,
    }
}

pub(super) fn button(
    file: &Staged,
    batch: &Rc<RefCell<Vec<Staged>>>,
    compact: bool,
    done: impl Fn(Staged) + 'static,
) -> gtk::Button {
    let label = gettextrs::gettext("Crop");
    let button = if compact {
        let button = gtk::Button::from_icon_name("breve-crop-symbolic");
        button.add_css_class("circular");
        button.add_css_class("osd");
        button.set_tooltip_text(Some(&label));
        button.update_property(&[gtk::accessible::Property::Label(&label)]);
        button
    } else {
        let content = adw::ButtonContent::builder()
            .icon_name("breve-crop-symbolic")
            .label(gettextrs::gettext("_Crop"))
            .use_underline(true)
            .build();
        gtk::Button::builder().child(&content).build()
    };
    let Source::File(path) = file.source.clone() else {
        return button;
    };
    let (source, mime, name) = (file.source.clone(), file.mime.clone(), file.name.clone());
    let batch = batch.clone();
    let done = Rc::new(done);
    button.connect_clicked(move |button| {
        let request = crate::dialogs::crop::Request {
            path: path.clone(),
            mime: mime.clone(),
            name: name.clone(),
            aspect: crate::domain::crop::Aspect::Free,
            locked: false,
            whole_ok: false,
        };
        let (batch, source, done) = (batch.clone(), source.clone(), done.clone());
        crate::dialogs::crop::run(button, request, move |cropped| {
            let new = staged_of(cropped);
            if replace(&mut batch.borrow_mut(), &source, new.clone()) {
                done(new);
            }
        });
    });
    button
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
    fn only_local_still_pictures_crop() {
        assert!(crops(&file("a.png", "image/png")));
        assert!(crops(&file("a.jpg", "image/jpeg")));
        assert!(!crops(&file("a.gif", "image/gif")));
        assert!(!crops(&file("a.pdf", "application/pdf")));
        let sticker = Staged::from_sticker(
            "cat",
            &matrix_sdk::ruma::owned_mxc_uri!("mxc://localhost/cat"),
            &matrix_sdk::ruma::events::room::ImageInfo::new(),
        );
        assert!(!crops(&sticker), "sticker");
    }

    #[test]
    fn crop_replaces_only_its_file() {
        let mut batch = vec![file("a.png", "image/png"), file("b.png", "image/png")];
        let new = file("b-cropped.png", "image/png");
        assert!(replace(
            &mut batch,
            &Source::File("b.png".into()),
            new.clone()
        ));
        assert_eq!(batch[0].name, "a.png");
        assert_eq!(batch[1], new);
    }

    #[test]
    fn removed_file_crop_is_ignored() {
        let mut batch = vec![file("a.png", "image/png")];
        let before = batch.clone();
        assert!(!replace(
            &mut batch,
            &Source::File("gone.png".into()),
            file("gone-cropped.png", "image/png")
        ));
        assert_eq!(batch, before);
    }

    #[test]
    fn staged_crop_names_its_file() {
        let staged = staged_of(crate::dialogs::crop::Cropped {
            path: "/tmp/x/a-cropped.png".into(),
            mime: "image/png".to_owned(),
            name: "a-cropped.png".to_owned(),
            size: 42,
        });
        assert_eq!(staged.mime, "image/png");
        assert_eq!(staged.size, 42);
        assert_eq!(staged.source, Source::File("/tmp/x/a-cropped.png".into()));
    }
}
