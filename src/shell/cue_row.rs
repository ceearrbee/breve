//! Row for picking a message sound from the user's sound theme, used by contact cards and the room
//! Notifications page. Position 0 is the shared default. The rest follow `sound::CONTACT_SOUNDS`.

use adw::prelude::*;

/// `standard` labels position 0, which sets no cue of its own. `stored` is the cue name to select.
pub(crate) fn cue_row(
    title: &str,
    subtitle: &str,
    standard: &str,
    stored: Option<&str>,
) -> adw::ComboRow {
    let names = gtk::StringList::new(&[]);
    names.append(standard);
    for (_, label) in crate::shell::sound::CONTACT_SOUNDS {
        names.append(&gettextrs::gettext(label));
    }
    let row = adw::ComboRow::builder()
        .title(title)
        .subtitle(subtitle)
        .model(&names)
        .build();
    row.set_selected(selected_cue(stored));
    row
}

/// Row position of a stored cue name: 0 for the shared cue, else list index plus one.
pub(crate) fn selected_cue(stored: Option<&str>) -> u32 {
    stored
        .and_then(|name| {
            crate::shell::sound::CONTACT_SOUNDS
                .iter()
                .position(|(id, _)| *id == name)
        })
        .and_then(|index| u32::try_from(index + 1).ok())
        .unwrap_or(0)
}

/// `None` for position 0, the shared cue.
pub(crate) fn cue_at(position: u32) -> Option<&'static str> {
    let index = usize::try_from(position).ok()?.checked_sub(1)?;
    crate::shell::sound::CONTACT_SOUNDS
        .get(index)
        .map(|(id, _)| *id)
}

#[cfg(test)]
mod tests {
    use super::{cue_at, cue_row, selected_cue};
    use adw::prelude::*;

    #[test]
    fn cue_row_position_round_trips() {
        assert_eq!(cue_at(0), None);
        assert_eq!(selected_cue(None), 0);
        assert_eq!(selected_cue(Some("a-sound-we-never-offer")), 0);
        for (name, _) in crate::shell::sound::CONTACT_SOUNDS {
            let position = selected_cue(Some(name));
            assert!(position > 0, "{name} needs a row");
            assert_eq!(cue_at(position), Some(name));
        }
        assert_eq!(cue_at(u32::MAX), None);
    }

    #[test]
    fn row_lists_cues_after_default() {
        skip_without_gtk!();
        let row = cue_row("Sound", "A sound", "Default", Some("bell"));
        let count = row.model().map_or(0, |model| model.n_items());
        assert_eq!(
            usize::try_from(count).ok(),
            Some(crate::shell::sound::CONTACT_SOUNDS.len() + 1)
        );
        assert_eq!(row.selected(), selected_cue(Some("bell")));
        assert_eq!(cue_row("Sound", "A sound", "Default", None).selected(), 0);
    }
}
