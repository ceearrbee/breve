//! Lookup of a named `gio::SimpleAction` in an action map.

use adw::prelude::*;
use gtk::gio;

pub(crate) fn simple_action(
    map: &impl IsA<gio::ActionMap>,
    name: &str,
) -> Option<gio::SimpleAction> {
    map.lookup_action(name).and_downcast::<gio::SimpleAction>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_simple_action() {
        let group = gio::SimpleActionGroup::new();
        group.add_action(&gio::SimpleAction::new("zoom-in", None));
        assert!(simple_action(&group, "zoom-in").is_some());
    }

    #[test]
    fn missing_name_is_none() {
        let group = gio::SimpleActionGroup::new();
        assert!(simple_action(&group, "zoom-in").is_none());
    }
}
