use crate::onboarding::checklist::Item;

pub(crate) fn checklist_title() -> String {
    gettextrs::gettext("First steps")
}

pub(crate) fn checklist_progress(done: usize, total: usize) -> String {
    gettextrs::gettext("{done} of {total} done")
        .replace("{done}", &done.to_string())
        .replace("{total}", &total.to_string())
}

pub(crate) fn checklist_label(item: Item) -> String {
    match item {
        Item::Message => gettextrs::gettext("Send a message"),
        Item::Recovery => gettextrs::gettext("Create a recovery key"),
        Item::Verify => gettextrs::gettext("Verify this device"),
        Item::Conversation => gettextrs::gettext("Start or join a conversation"),
        Item::Layout => gettextrs::gettext("Choose a layout"),
        Item::SetAvatar => gettextrs::gettext("Add a profile picture"),
    }
}

pub(crate) fn checklist_done_label(item: Item) -> String {
    gettextrs::gettext("Done: {step}").replace("{step}", &checklist_label(item))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::onboarding::checklist::ALL_ITEMS;

    #[test]
    fn every_step_has_text() {
        for item in ALL_ITEMS {
            assert!(!checklist_label(item).trim().is_empty(), "{item:?}");
            assert!(checklist_done_label(item).contains(&checklist_label(item)));
        }
    }

    #[test]
    fn progress_shows_both_numbers() {
        assert_eq!(checklist_progress(2, 6), "2 of 6 done");
    }
}
