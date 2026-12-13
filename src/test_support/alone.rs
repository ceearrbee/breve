//! Aborts a test that maps a popover unless `.config/nextest.toml` runs it alone.

use std::sync::OnceLock;

use glib::translate::IntoGlib;
use gtk::prelude::*;

const CONFIG: &str = include_str!("../../.config/nextest.toml");

static TERMS: OnceLock<Vec<Term>> = OnceLock::new();

/// One `test(...)` term of a nextest filter.
#[derive(Debug)]
pub(crate) enum Term {
    Exact(String),
    Pattern(regex::Regex),
}

impl Term {
    fn matches(&self, name: &str) -> bool {
        match self {
            Self::Exact(exact) => exact == name,
            Self::Pattern(pattern) => pattern.is_match(name),
        }
    }
}

/// The terms of every default-profile override that sets `threads-required = "num-test-threads"`.
pub(crate) fn alone_terms(config: &str) -> Result<Vec<Term>, String> {
    let table: toml::Table = config.parse().map_err(|error| format!("{error}"))?;
    let overrides = table
        .get("profile")
        .and_then(|profile| profile.get("default"))
        .and_then(|default| default.get("overrides"))
        .and_then(toml::Value::as_array)
        .ok_or("no [[profile.default.overrides]]")?;
    let mut terms = Vec::new();
    for entry in overrides {
        if entry.get("threads-required").and_then(toml::Value::as_str) != Some("num-test-threads") {
            continue;
        }
        let filter = entry
            .get("filter")
            .and_then(toml::Value::as_str)
            .ok_or("run-alone override has no filter")?;
        for term in filter.split(" | ") {
            terms.push(parse_term(term.trim())?);
        }
    }
    Ok(terms)
}

// Only `test(=name)` and `test(/regex/)`. Any other term is an error, so no test slips past.
fn parse_term(term: &str) -> Result<Term, String> {
    let unsupported = || format!("unsupported filter term: {term}");
    let inner = term
        .strip_prefix("test(")
        .and_then(|rest| rest.strip_suffix(')'))
        .ok_or_else(unsupported)?;
    if let Some(name) = inner.strip_prefix('=') {
        return Ok(Term::Exact(name.to_owned()));
    }
    let pattern = inner
        .strip_prefix('/')
        .and_then(|rest| rest.strip_suffix('/'))
        .ok_or_else(unsupported)?;
    regex::Regex::new(pattern)
        .map(Term::Pattern)
        .map_err(|error| format!("{term}: {error}"))
}

pub(crate) fn runs_alone(terms: &[Term], test: &str) -> bool {
    terms.iter().any(|term| term.matches(test))
}

/// Installs the `GtkWidget::map` hook once, after `gtk::init`.
pub(super) fn install() {
    if TERMS.get().is_some() {
        return;
    }
    let terms = alone_terms(CONFIG).unwrap_or_else(|error| panic!(".config/nextest.toml: {error}"));
    if TERMS.set(terms).is_err() {
        return;
    }
    let _class = glib::Class::<gtk::Widget>::from_type(gtk::Widget::static_type());
    let signal = glib::subclass::SignalId::lookup("map", gtk::Widget::static_type())
        .expect("GtkWidget has a map signal");
    // SAFETY: the signal ID is valid for GtkWidget, the hook has the `GSignalEmissionHook`
    // signature and takes no data, and it stays for the life of the test process.
    unsafe {
        glib::gobject_ffi::g_signal_add_emission_hook(
            signal.into_glib(),
            0,
            Some(on_map),
            std::ptr::null_mut(),
            None,
        );
    }
}

// `params[0]` is the widget that maps.
unsafe extern "C" fn on_map(
    _hint: *mut glib::gobject_ffi::GSignalInvocationHint,
    n_params: u32,
    params: *const glib::gobject_ffi::GValue,
    _data: glib::ffi::gpointer,
) -> glib::ffi::gboolean {
    if n_params > 0 && !params.is_null() {
        // SAFETY: GLib passes `n_params` initialized values; `glib::Value` is a transparent
        // wrapper of `GValue`, and the borrow ends before the hook returns.
        let instance = unsafe { &*params.cast::<glib::Value>() };
        if instance
            .get::<gtk::Widget>()
            .is_ok_and(|widget| widget.is::<gtk::Popover>())
        {
            check_current_test();
        }
    }
    glib::ffi::GTRUE
}

// A panic can't unwind out of the C hook, so the check aborts with its message.
fn check_current_test() {
    let Some(test) = current_test_name() else {
        return;
    };
    let terms = TERMS.get().map_or(&[][..], Vec::as_slice);
    if !runs_alone(terms, &test) {
        eprintln!(
            "{test} maps a popover but doesn't run alone: add it to the popover override in \
             .config/nextest.toml"
        );
        std::process::abort();
    }
}

// libtest names a test's thread after its path. A `#[gtk::test]` body runs on an unnamed GLib
// thread, so the name comes from the `--exact NAME` that nextest passes instead.
fn current_test_name() -> Option<String> {
    let thread = std::thread::current();
    match thread.name().filter(|name| *name != "main") {
        Some(name) => Some(name.to_owned()),
        None => test_name_from_args(std::env::args().skip(1)),
    }
}

fn test_name_from_args(args: impl Iterator<Item = String>) -> Option<String> {
    let mut exact = false;
    let mut names = Vec::new();
    for arg in args {
        if arg == "--exact" {
            exact = true;
        } else if !arg.starts_with('-') {
            names.push(arg);
        }
    }
    match names.as_slice() {
        [name] if exact => names.pop(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
[profile.default]
test-threads = 4

[[profile.default.overrides]]
filter = 'test(=a::tests::focus) | test(/^b::(tests|role_tests)::/)'
threads-required = "num-test-threads"

[[profile.default.overrides]]
filter = 'test(=c::tests::slow)'
slow-timeout = "60s"
"#;

    #[test]
    fn exact_and_pattern_terms_match() {
        let terms = alone_terms(SAMPLE).unwrap();
        assert_eq!(terms.len(), 2);
        assert!(runs_alone(&terms, "a::tests::focus"));
        assert!(!runs_alone(&terms, "a::tests::focus_two"));
        assert!(runs_alone(&terms, "b::role_tests::menu"));
        assert!(!runs_alone(&terms, "x::b::tests::menu"));
    }

    #[test]
    fn override_without_thread_cap_ignored() {
        let terms = alone_terms(SAMPLE).unwrap();
        assert!(!runs_alone(&terms, "c::tests::slow"));
    }

    #[test]
    fn unknown_filter_term_rejected() {
        let config = SAMPLE.replace("test(=a::tests::focus)", "package(breve)");
        assert!(alone_terms(&config).unwrap_err().contains("package(breve)"));
        assert!(parse_term("test(/[/)").is_err());
        assert!(parse_term("test(~fuzzy)").is_err());
    }

    #[test]
    fn missing_overrides_rejected() {
        assert!(alone_terms("[profile.default]\ntest-threads = 4\n").is_err());
        assert!(alone_terms("not toml = = 1").is_err());
    }

    #[test]
    fn repo_config_lists_popover_tests() {
        let terms = alone_terms(CONFIG).unwrap();
        assert!(runs_alone(
            &terms,
            "shell::popup_guard::tests::press_in_popup_is_ignored"
        ));
        assert!(!runs_alone(
            &terms,
            "test_support::alone::tests::repo_config_lists_popover_tests"
        ));
    }

    #[test]
    fn name_found_on_named_thread() {
        assert_eq!(
            current_test_name().as_deref(),
            Some("test_support::alone::tests::name_found_on_named_thread")
        );
    }

    // `#[gtk::test]` runs its body on a GLib pool thread, which has no Rust name.
    #[test]
    fn name_found_on_glib_thread() {
        let (send, receive) = std::sync::mpsc::channel();
        let pool = glib::ThreadPool::exclusive(1).unwrap();
        pool.push(move || send.send(current_test_name()).unwrap())
            .unwrap();
        assert_eq!(
            receive.recv().unwrap().as_deref(),
            Some("test_support::alone::tests::name_found_on_glib_thread")
        );
    }

    #[test]
    fn name_needs_exact_single_filter() {
        let args = |list: &[&str]| test_name_from_args(list.iter().map(|arg| (*arg).to_owned()));
        assert_eq!(
            args(&["--exact", "a::b", "--nocapture"]).as_deref(),
            Some("a::b")
        );
        assert_eq!(args(&["a::b", "--nocapture"]), None);
        assert_eq!(args(&["--exact", "a::b", "c::d"]), None);
        assert_eq!(args(&[]), None);
    }
}
