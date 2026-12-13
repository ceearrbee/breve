//! Derives the widget kind from its `type` string. The type is attacker-controlled room state. It
//! only picks an icon and a label, never a permission.

use crate::support::i18n::N_;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WidgetKind {
    /// Jitsi, Element Call and other call widgets.
    Call,
    Document,
    Whiteboard,
    Video,
    /// Anything else, which uses the type string as its label.
    Custom,
}

impl WidgetKind {
    /// Every name is bundled in `src/icons/`.
    pub(crate) fn icon_name(self) -> &'static str {
        match self {
            Self::Call => "system-users-symbolic",
            Self::Document => "document-edit-symbolic",
            Self::Whiteboard => "color-select-symbolic",
            Self::Video => "video-x-generic-symbolic",
            Self::Custom => "web-browser-symbolic",
        }
    }

    /// `None` for a custom widget, which shows its type string instead.
    pub(crate) fn label(self) -> Option<&'static str> {
        match self {
            Self::Call => Some(N_("Video call")),
            Self::Document => Some(N_("Shared document")),
            Self::Whiteboard => Some(N_("Whiteboard")),
            Self::Video => Some(N_("Video")),
            Self::Custom => None,
        }
    }
}

/// Substring match on the lowercased type: one kind has many spellings (`m.jitsi`,
/// `io.element.call`).
pub(crate) fn classify(widget_type: &str) -> WidgetKind {
    let ty = widget_type.to_ascii_lowercase();
    let has = |needle: &str| ty.contains(needle);
    if has("jitsi") || has("call") || has("videoconf") || has("meet") {
        WidgetKind::Call
    } else if has("etherpad") || has("pad") || has("docs") {
        WidgetKind::Document
    } else if has("whiteboard") || has("excalidraw") || has("draw") {
        WidgetKind::Whiteboard
    } else if has("video") || has("stream") {
        WidgetKind::Video
    } else {
        WidgetKind::Custom
    }
}

// Exact match: `classify`'s substrings would give `recall` or `meetup` a call button.
const CALL_TYPES: [&str; 4] = ["jitsi", "m.jitsi", "io.element.call", "m.call"];

pub(crate) fn is_call_type(widget_type: &str) -> bool {
    CALL_TYPES
        .iter()
        .any(|call| widget_type.eq_ignore_ascii_case(call))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_call_types_match() {
        for ty in [
            "jitsi",
            "m.jitsi",
            "io.element.call",
            "m.call",
            "Jitsi",
            "IO.Element.Call",
        ] {
            assert!(is_call_type(ty), "{ty}");
        }
        for ty in [
            "com.example.recall",
            "meetup",
            "callback",
            "m.jitsi.extra",
            "",
            " jitsi",
        ] {
            assert!(!is_call_type(ty), "{ty}");
        }
    }

    #[test]
    fn jitsi_spellings_classify_as_call() {
        for ty in ["jitsi", "m.jitsi", "io.element.call", "Jitsi"] {
            assert_eq!(classify(ty), WidgetKind::Call, "{ty}");
        }
    }

    #[test]
    fn unknown_type_gets_default_icon() {
        let kind = classify("com.example.dashboard");
        assert_eq!(kind, WidgetKind::Custom);
        assert_eq!(kind.icon_name(), "web-browser-symbolic");
        assert_eq!(kind.label(), None);
    }

    #[test]
    fn known_kinds_have_own_icons() {
        assert_eq!(classify("m.etherpad").icon_name(), "document-edit-symbolic");
        assert_eq!(classify("excalidraw").icon_name(), "color-select-symbolic");
        assert_eq!(classify("m.video").icon_name(), "video-x-generic-symbolic");
    }
}
