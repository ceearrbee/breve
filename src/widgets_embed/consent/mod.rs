//! Consent for a widget: what it can do in the room, whether it can know who the user is, and the
//! personal placeholders of its URL. An answer can be kept on this device.

#![cfg_attr(not(feature = "web-embed"), allow(dead_code))]

pub(crate) mod memory;
pub(crate) mod text;

#[cfg(feature = "web-embed")]
mod dialog;

#[cfg(feature = "web-embed")]
pub(super) use flow::{ask_capabilities, ask_identity, ask_sticker};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Identity {
    /// Allow, and keep the answer.
    Allow,
    Once,
    /// Refuse, and keep the answer.
    Deny,
    /// The dialog closed without an answer. Refuse this request only.
    Dismiss,
}

impl Identity {
    pub(crate) fn allows(self) -> bool {
        matches!(self, Self::Allow | Self::Once)
    }

    pub(crate) fn kept(self) -> Option<bool> {
        match self {
            Self::Allow => Some(true),
            Self::Deny => Some(false),
            Self::Once | Self::Dismiss => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    /// Granted without a question: kept earlier, or silent.
    pub(crate) granted: Vec<String>,
    pub(crate) ask: Vec<String>,
}

pub(crate) fn plan(asked: &[String], kept: Option<&memory::Grant>) -> Plan {
    let silent: Vec<String> = asked
        .iter()
        .filter(|cap| text::SILENT.contains(&cap.as_str()))
        .cloned()
        .collect();
    let kept_caps = kept.map_or(&[][..], |grant| grant.capabilities.as_slice());
    let mut granted = memory::kept_part(asked, kept_caps);
    granted = memory::merge(&granted, &silent);
    let ask = memory::new_part(&memory::new_part(asked, kept_caps), &silent);
    Plan { granted, ask }
}

#[cfg(feature = "web-embed")]
mod flow {
    use super::dialog::{self, ConsentResponse};
    use super::{memory, plan, text};

    /// The granted part of `asked` for the widget `key`. Asks the user about the part no kept
    /// answer covers. Runs on the GTK thread.
    pub(in crate::widgets_embed) async fn ask_capabilities(
        parent: &gtk::Widget,
        name: &str,
        key: &str,
        asked: &[String],
        personal: bool,
    ) -> Vec<String> {
        let kept = memory::load(key);
        let step = plan(asked, kept.as_ref());
        let lines = text::lines(&step.ask);
        let ask_personal = personal && !kept.as_ref().is_some_and(|grant| grant.personal);
        if lines.is_empty() && !ask_personal {
            return step.granted;
        }
        let mut shown = lines;
        if ask_personal {
            shown.push(text::Line {
                text: text::personal_line(),
                capabilities: vec![PERSONAL.to_owned()],
                checked: true,
            });
        }
        match dialog::ask(parent, name, &shown).await {
            ConsentResponse::Deny => step.granted,
            ConsentResponse::Once(selected) => {
                memory::merge(&step.granted, &without_personal(&selected))
            }
            ConsentResponse::Allow(selected) => {
                // Another question can have kept an answer, so read it again.
                let mut grant = memory::load(key).unwrap_or_default();
                grant.personal |= selected.iter().any(|cap| cap == PERSONAL);
                let selected = without_personal(&selected);
                grant.capabilities = memory::merge(&grant.capabilities, &selected);
                memory::store(key, &grant);
                memory::merge(&step.granted, &selected)
            }
        }
    }

    pub(in crate::widgets_embed) async fn ask_identity(
        parent: &gtk::Widget,
        name: &str,
        key: &str,
    ) -> bool {
        if let Some(answer) = memory::load(key).and_then(|grant| grant.openid) {
            return answer;
        }
        let answer = dialog::ask_identity(parent, name).await;
        if let Some(keep) = answer.kept() {
            let mut grant = memory::load(key).unwrap_or_default();
            grant.openid = Some(keep);
            memory::store(key, &grant);
        }
        answer.allows()
    }

    pub(in crate::widgets_embed) async fn ask_sticker(
        parent: &gtk::Widget,
        name: &str,
        key: &str,
    ) -> bool {
        if let Some(answer) = memory::load(key).and_then(|grant| grant.sticker) {
            return answer;
        }
        let answer = dialog::ask_sticker(parent, name).await;
        if let Some(keep) = answer.kept() {
            let mut grant = memory::load(key).unwrap_or_default();
            grant.sticker = Some(keep);
            memory::store(key, &grant);
        }
        answer.allows()
    }

    // Marker of the personal line. It is not a capability.
    const PERSONAL: &str = "breve.personal_placeholders";

    fn without_personal(selected: &[String]) -> Vec<String> {
        selected
            .iter()
            .filter(|cap| cap.as_str() != PERSONAL)
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn allow_and_deny_are_remembered() {
        assert_eq!(Identity::Allow.kept(), Some(true));
        assert_eq!(Identity::Deny.kept(), Some(false));
        assert_eq!(Identity::Once.kept(), None);
        assert_eq!(Identity::Dismiss.kept(), None);
    }

    #[test]
    fn allow_and_once_pass_request() {
        assert!(Identity::Allow.allows());
        assert!(Identity::Once.allows());
        assert!(!Identity::Deny.allows());
        assert!(!Identity::Dismiss.allows());
    }

    #[test]
    fn no_answer_asks_non_silent() {
        let step = plan(&caps(&["io.element.requires_client", "a", "b"]), None);
        assert_eq!(step.granted, caps(&["io.element.requires_client"]));
        assert_eq!(step.ask, caps(&["a", "b"]));
    }

    #[test]
    fn kept_superset_asks_nothing() {
        let grant = memory::Grant {
            capabilities: caps(&["a", "b", "c"]),
            ..memory::Grant::default()
        };
        let step = plan(&caps(&["b", "a"]), Some(&grant));
        assert!(step.ask.is_empty());
        assert_eq!(step.granted, caps(&["a", "b"]));
    }

    #[test]
    fn larger_request_asks_new_part() {
        let grant = memory::Grant {
            capabilities: caps(&["a"]),
            ..memory::Grant::default()
        };
        let step = plan(&caps(&["a", "z"]), Some(&grant));
        assert_eq!(step.granted, caps(&["a"]));
        assert_eq!(step.ask, caps(&["z"]));
    }

    #[test]
    fn empty_request_asks_nothing() {
        let step = plan(&[], None);
        assert!(step.granted.is_empty() && step.ask.is_empty());
    }
}
