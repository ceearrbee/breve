#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Problem {
    SwitchOff,
    NoService,
    NotPermitted,
    DoNotDisturb,
    QuitsOnClose,
}

/// Check results; `None` means this system cannot tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Facts {
    pub switch_on: bool,
    pub service: Option<bool>,
    pub permitted: Option<bool>,
    pub do_not_disturb: bool,
    pub quits_on_close: bool,
}

/// Lists problems from most to least disruptive. An unknown fact is not a problem.
pub(crate) fn problems(facts: Facts) -> Vec<Problem> {
    [
        (!facts.switch_on, Problem::SwitchOff),
        (facts.service == Some(false), Problem::NoService),
        (facts.permitted == Some(false), Problem::NotPermitted),
        (facts.do_not_disturb, Problem::DoNotDisturb),
        (facts.quits_on_close, Problem::QuitsOnClose),
    ]
    .into_iter()
    .filter_map(|(found, problem)| found.then_some(problem))
    .collect()
}

pub(crate) fn words(problem: Problem) -> String {
    match problem {
        Problem::SwitchOff => gettextrs::gettext(
            "Show notifications is off. Turn it on here.",
        ),
        Problem::NoService => gettextrs::gettext(
            "No notification service is running on this system. Start your desktop's notification service.",
        ),
        Problem::NotPermitted => gettextrs::gettext(
            "System notifications are disabled for Breve. Allow them in your system's notification settings.",
        ),
        Problem::DoNotDisturb => gettextrs::gettext(
            "Do Not Disturb is on. Notifications are silenced and sent to your notification list without banners.",
        ),
        Problem::QuitsOnClose => gettextrs::gettext(
            "Closing the window quits the app. To receive notifications after closing, set After you close the buddy list to Run in the background.",
        ),
    }
}

pub(crate) fn all_clear() -> String {
    gettextrs::gettext("No issues found. Send a test notification to verify.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clear() -> Facts {
        Facts {
            switch_on: true,
            service: Some(true),
            permitted: Some(true),
            do_not_disturb: false,
            quits_on_close: false,
        }
    }

    #[test]
    fn working_system_has_no_problem() {
        assert!(problems(clear()).is_empty());
        let unknown = Facts {
            service: None,
            permitted: None,
            ..clear()
        };
        assert!(problems(unknown).is_empty(), "unknown facts pass");
    }

    #[test]
    fn facts_yield_problems_in_order() {
        let all = Facts {
            switch_on: false,
            service: Some(false),
            permitted: Some(false),
            do_not_disturb: true,
            quits_on_close: true,
        };
        assert_eq!(
            problems(all),
            vec![
                Problem::SwitchOff,
                Problem::NoService,
                Problem::NotPermitted,
                Problem::DoNotDisturb,
                Problem::QuitsOnClose,
            ]
        );
        let dnd = Facts {
            do_not_disturb: true,
            ..clear()
        };
        assert_eq!(problems(dnd), vec![Problem::DoNotDisturb]);
    }

    #[test]
    fn each_problem_has_own_sentence() {
        let all = [
            Problem::SwitchOff,
            Problem::NoService,
            Problem::NotPermitted,
            Problem::DoNotDisturb,
            Problem::QuitsOnClose,
        ];
        let sentences: std::collections::HashSet<String> = all.into_iter().map(words).collect();
        assert_eq!(sentences.len(), all.len());
    }
}
