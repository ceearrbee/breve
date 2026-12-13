#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Title {
    Tabs,
    Name,
}

/// Shows the tab strip when tabs are at the top (`top`), the strip is visible
/// (`tabs_shown`, false for one tab or a hidden strip) and Home (`home`) is not over the
/// tabs. Otherwise shows the name.
pub(crate) fn title(top: bool, tabs_shown: bool, home: bool) -> Title {
    if top && tabs_shown && !home {
        Title::Tabs
    } else {
        Title::Name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_only_top_no_home() {
        assert_eq!(title(true, true, false), Title::Tabs);
        for (top, shown, home) in [
            (false, true, false),
            (true, false, false),
            (true, true, true),
            (false, false, true),
        ] {
            assert_eq!(title(top, shown, home), Title::Name, "{top} {shown} {home}");
        }
    }
}
