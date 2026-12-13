//! Profile choice at startup: `--profile` or `--new-profile`, then `BREVE_PROFILE`, then the chosen
//! default. A bad value is an error and never falls back. Only `--new-profile` creates a profile.

use std::ffi::{OsStr, OsString};

use super::name::{NameError, Parsed, ProfileName};

pub(crate) const PROFILE_FLAG: &str = "profile";
/// The option that names the profile and creates it if it's new.
pub(crate) const NEW_FLAG: &str = "new-profile";
pub(crate) const ISOLATED_FLAG: &str = "isolated";
pub(crate) const PICKER_FLAG: &str = "profile-picker";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Request {
    /// `None` when neither the flag nor the variable names a profile, and the chosen default
    /// applies.
    pub(crate) profile: Option<Parsed>,
    pub(crate) create: bool,
    pub(crate) isolated: bool,
    pub(crate) picker: bool,
}

#[derive(Debug)]
pub(crate) enum SelectError {
    MissingValue,
    Twice,
    BadName(NameError),
    NotText,
    DefaultIsolated,
    AlreadyShares,
    /// A symlink stands in for one of the profile's directories.
    Link(std::path::PathBuf),
    Io(std::io::Error),
    /// The profile was read before startup picked it.
    TooLate,
    Unknown {
        name: String,
        known: Vec<String>,
    },
    NewDefault,
    IsolatedNotNew,
}

impl std::fmt::Display for SelectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingValue => f.write_str("--profile needs a name"),
            Self::Twice => f.write_str("--profile was given twice"),
            Self::BadName(error) => write!(f, "the profile name isn't valid: {error}"),
            Self::NotText => f.write_str("the profile name isn't text"),
            Self::DefaultIsolated => {
                f.write_str("--isolated applies only to a profile with a name")
            }
            Self::AlreadyShares => f.write_str(
                "this profile already shares data. --isolated applies only to a new profile",
            ),
            Self::Link(path) => write!(
                f,
                "a symlink replaces a profile directory: {}",
                path.display()
            ),
            Self::Io(error) => write!(f, "couldn't open the profile directory: {error}"),
            Self::TooLate => f.write_str("the profile was chosen too late"),
            Self::Unknown { name, known } => {
                write!(
                    f,
                    "there is no profile {name}. To create it, use --new-profile {name}"
                )?;
                if known.is_empty() {
                    f.write_str(". There are no other profiles")
                } else {
                    write!(f, ". The profiles are: {}", known.join(", "))
                }
            }
            Self::NewDefault => f.write_str("--new-profile needs a name other than default"),
            Self::IsolatedNotNew => f.write_str("--isolated applies only with --new-profile"),
        }
    }
}

/// The request from `args` (program name first) and `env`, the value
/// of `BREVE_PROFILE`. The flag wins over the variable.
pub(crate) fn choose(args: &[OsString], env: Option<&OsStr>) -> Result<Request, SelectError> {
    let flags = scan(args)?;
    let profile = match (flags.profile, env) {
        (Some(value), _) => Some(parse(&value)?),
        // D-Bus activation runs the service file of the base app id, which only Main owns.
        (None, _) if dbus_service(args) => Some(Parsed::Default),
        (None, Some(value)) if !value.is_empty() => Some(parse(value)?),
        (None, _) => None,
    };
    let unnamed = !matches!(profile, Some(Parsed::Named(_)));
    if flags.create && unnamed {
        return Err(SelectError::NewDefault);
    }
    if flags.isolated && !flags.create {
        return Err(if unnamed {
            SelectError::DefaultIsolated
        } else {
            SelectError::IsolatedNotNew
        });
    }
    Ok(Request {
        profile,
        create: flags.create,
        isolated: flags.isolated,
        picker: flags.picker,
    })
}

fn dbus_service(args: &[OsString]) -> bool {
    args.iter()
        .skip(1)
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--gapplication-service")
}

fn parse(value: &OsStr) -> Result<Parsed, SelectError> {
    let text = value.to_str().ok_or(SelectError::NotText)?;
    ProfileName::parse(text).map_err(SelectError::BadName)
}

#[derive(Default)]
struct Flags {
    profile: Option<OsString>,
    create: bool,
    isolated: bool,
    picker: bool,
}

fn scan(args: &[OsString]) -> Result<Flags, SelectError> {
    let long = |name: &str| format!("--{name}");
    let profile_flag = long(PROFILE_FLAG);
    let profile_eq = format!("{profile_flag}=");
    let new_flag = long(NEW_FLAG);
    let new_eq = format!("{new_flag}=");
    let mut flags = Flags::default();
    let set = |value: OsString, flags: &mut Flags| match &flags.profile {
        Some(earlier) if *earlier != value => Err(SelectError::Twice),
        _ => {
            flags.profile = Some(value);
            Ok(())
        }
    };
    let mut rest = args.iter().skip(1);
    while let Some(arg) = rest.next() {
        let Some(text) = arg.to_str() else {
            continue;
        };
        if text == "--" {
            break;
        }
        if text == profile_flag || text == new_flag {
            let value = rest.next().ok_or(SelectError::MissingValue)?;
            set(value.clone(), &mut flags)?;
            flags.create |= text == new_flag;
        } else if let Some(value) = text.strip_prefix(&profile_eq) {
            set(value.into(), &mut flags)?;
        } else if let Some(value) = text.strip_prefix(&new_eq) {
            set(value.into(), &mut flags)?;
            flags.create = true;
        } else if text == long(ISOLATED_FLAG) {
            flags.isolated = true;
        } else if text == long(PICKER_FLAG) {
            flags.picker = true;
        }
    }
    Ok(flags)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        std::iter::once("breve")
            .chain(list.iter().copied())
            .map(OsString::from)
            .collect()
    }

    fn name_of(request: &Request) -> Option<&str> {
        match &request.profile {
            None | Some(Parsed::Default) => None,
            Some(Parsed::Named(name)) => Some(name.as_str()),
        }
    }

    #[test]
    fn flag_beats_variable_default() {
        let env = Some(OsStr::new("home"));
        let r = choose(&args(&["--profile", "work"]), env).unwrap();
        assert_eq!(name_of(&r), Some("work"));
        let r = choose(&args(&["--profile=work"]), env).unwrap();
        assert_eq!(name_of(&r), Some("work"));
        let r = choose(&args(&[]), env).unwrap();
        assert_eq!(name_of(&r), Some("home"));
        let r = choose(&args(&[]), None).unwrap();
        assert_eq!(name_of(&r), None);
        let r = choose(&args(&[]), Some(OsStr::new(""))).unwrap();
        assert_eq!(name_of(&r), None);
        let r = choose(&args(&["--profile", "default"]), env).unwrap();
        assert_eq!(name_of(&r), None, "default means unnamed");
    }

    #[test]
    fn unnamed_start_takes_default() {
        assert!(choose(&args(&[]), None).unwrap().profile.is_none());
        assert!(choose(&args(&[]), Some(OsStr::new("")))
            .unwrap()
            .profile
            .is_none());
        assert!(choose(&args(&["--", "--profile", "work"]), None)
            .unwrap()
            .profile
            .is_none());
        for (list, env) in [
            (&["--profile", "default"][..], None),
            (&["--profile=work"], None),
            (&["--new-profile", "work"], None),
            (&[], Some(OsStr::new("work"))),
            (&[], Some(OsStr::new("default"))),
        ] {
            assert!(
                choose(&args(list), env).unwrap().profile.is_some(),
                "{list:?} {env:?}"
            );
        }
    }

    // D-Bus starts the service for the base app id and must own that id.
    #[test]
    fn dbus_start_uses_unnamed_profile() {
        let env = Some(OsStr::new("work"));
        for env in [None, env] {
            let r = choose(&args(&["--gapplication-service"]), env).unwrap();
            assert_eq!(r.profile, Some(Parsed::Default), "{env:?}");
        }
        let r = choose(&args(&["--gapplication-service", "--profile", "home"]), env).unwrap();
        assert_eq!(name_of(&r), Some("home"), "named flag wins");
        let r = choose(&args(&["--", "--gapplication-service"]), None).unwrap();
        assert!(r.profile.is_none(), "address after end mark");
    }

    #[test]
    fn bad_profile_flag_always_errors() {
        let env = Some(OsStr::new("home"));
        for list in [
            &["--profile", "../x"][..],
            &["--profile=a/b"],
            &["--profile", ""],
            &["--profile"],
            &["--profile", "work", "--profile", "home"],
        ] {
            assert!(choose(&args(list), env).is_err(), "{list:?}");
        }
        assert!(choose(&args(&[]), Some(OsStr::new("../x"))).is_err());
    }

    #[test]
    fn repeated_flag_same_value_ok() {
        let r = choose(&args(&["--profile", "work", "--profile=work"]), None).unwrap();
        assert_eq!(name_of(&r), Some("work"));
    }

    #[test]
    fn end_mark_options_are_addresses() {
        let r = choose(&args(&["--", "--profile", "work"]), None).unwrap();
        assert_eq!(name_of(&r), None);
        let r = choose(
            &args(&["matrix:r/x:y", "--new-profile=w", "--isolated"]),
            None,
        )
        .unwrap();
        assert!(r.isolated && r.create);
    }

    #[test]
    fn isolated_picker_flags_read() {
        let r = choose(&args(&["--profile-picker"]), None).unwrap();
        assert!(r.picker && !r.isolated);
        let r = choose(&args(&["--isolated", "--new-profile", "x"]), None).unwrap();
        assert!(r.isolated && r.create && !r.picker);
    }

    #[test]
    fn new_profile_flag_alone_creates() {
        let r = choose(&args(&["--profile", "work"]), None).unwrap();
        assert!(!r.create);
        let r = choose(&args(&[]), Some(OsStr::new("work"))).unwrap();
        assert!(!r.create, "variable never creates");
        for list in [&["--new-profile", "work"][..], &["--new-profile=work"]] {
            let r = choose(&args(list), None).unwrap();
            assert_eq!(name_of(&r), Some("work"));
            assert!(r.create, "{list:?}");
        }
        let r = choose(&args(&["--profile", "work", "--new-profile", "work"]), None).unwrap();
        assert!(r.create);
        for (list, env) in [
            (&["--new-profile", "default"][..], None),
            (&["--new-profile"], None),
            (&["--new-profile", "work", "--profile", "home"], None),
            (&["--isolated", "--profile", "work"], None),
            (&["--isolated"], Some(OsStr::new("work"))),
        ] {
            assert!(choose(&args(list), env).is_err(), "{list:?}");
        }
    }

    #[test]
    fn non_text_profile_value_errors() {
        use std::os::unix::ffi::OsStrExt;
        let bad = OsStr::from_bytes(b"w\xffrk");
        let list = vec![OsString::from("breve"), "--profile".into(), bad.into()];
        assert!(matches!(choose(&list, None), Err(SelectError::NotText)));
        assert!(matches!(
            choose(&args(&[]), Some(bad)),
            Err(SelectError::NotText)
        ));
    }
}
