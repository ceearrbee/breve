//! Contact section of Join a Room. It lists the users with power in a readable room and the support
//! contact of a homeserver (MSC1929).

use crate::matrix::power::Role;

pub(crate) const MAX_POWER_USERS: usize = 5;

// Spec power levels for admin and moderator.
const ADMIN: i64 = 100;
const MODERATOR: i64 = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PowerUser {
    pub user_id: String,
    pub role: Role,
}

/// Creators of a version 12 room as owners (MSC4289), then each user at admin or moderator level,
/// sorted by role, then level, then ID. Returns at most [`MAX_POWER_USERS`] users.
pub(crate) fn top_power_users(creators: &[String], users: &[(String, i64)]) -> Vec<PowerUser> {
    let mut ranked: Vec<(u8, i64, &str)> = creators
        .iter()
        .map(|id| (0, i64::MAX, id.as_str()))
        .collect();
    for (id, level) in users {
        if creators.contains(id) || ranked.iter().any(|(_, _, seen)| seen == id) {
            continue;
        }
        let rank = match *level {
            l if l >= ADMIN => 1,
            l if l >= MODERATOR => 2,
            _ => continue,
        };
        ranked.push((rank, *level, id.as_str()));
    }
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.cmp(b.2)));
    ranked
        .into_iter()
        .filter(|(_, _, id)| matrix_sdk::ruma::UserId::parse(*id).is_ok())
        .take(MAX_POWER_USERS)
        .map(|(rank, _, id)| PowerUser {
            user_id: id.to_owned(),
            role: match rank {
                0 => Role::Owner,
                1 => Role::Admin,
                _ => Role::Moderator,
            },
        })
        .collect()
}

const CONTACTS_MAX: usize = 5;
// Maximum email address length in the mail spec.
const EMAIL_MAX: usize = 254;

/// One contact of `/.well-known/matrix/support`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SupportContactEntry {
    pub matrix_id: Option<String>,
    pub email: Option<String>,
    /// `m.role.admin`, `m.role.security` or another role, as written in the file.
    pub role: String,
}

impl SupportContactEntry {
    /// An unknown role shows only "Contact".
    pub(crate) fn role_label(&self) -> String {
        match self.role.as_str() {
            "m.role.admin" => gettextrs::gettext("Admin"),
            "m.role.security" => gettextrs::gettext("Security"),
            "m.role.moderator" => gettextrs::gettext("Moderator"),
            _ => gettextrs::gettext("Contact"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SupportContact {
    pub entries: Vec<SupportContactEntry>,
    /// `https` pages only.
    pub page: Option<String>,
}

impl SupportContact {
    /// Drops invalid fields and returns `None` if nothing in the file is valid.
    pub(crate) fn parse(json: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(json).ok()?;
        let object = value.as_object()?;
        let list = object
            .get("contacts")
            .or_else(|| object.get("admins"))
            .and_then(serde_json::Value::as_array);
        let entries: Vec<SupportContactEntry> = list
            .into_iter()
            .flatten()
            .filter_map(parse_contact)
            .take(CONTACTS_MAX)
            .collect();
        let page = object
            .get("support_page")
            .and_then(serde_json::Value::as_str)
            .and_then(https_page);
        (!entries.is_empty() || page.is_some()).then_some(Self { entries, page })
    }
}

fn parse_contact(value: &serde_json::Value) -> Option<SupportContactEntry> {
    let matrix_id = value
        .get("matrix_id")
        .and_then(serde_json::Value::as_str)
        .filter(|id| matrix_sdk::ruma::UserId::parse(*id).is_ok())
        .map(ToOwned::to_owned);
    let email = value
        .get("email_address")
        .and_then(serde_json::Value::as_str)
        .filter(|mail| plain_email(mail))
        .map(ToOwned::to_owned);
    if matrix_id.is_none() && email.is_none() {
        return None;
    }
    let role = value
        .get("role")
        .and_then(serde_json::Value::as_str)
        .map(|role| crate::support::chars::prefix(role, 64).to_owned())
        .unwrap_or_default();
    Some(SupportContactEntry {
        matrix_id,
        email,
        role,
    })
}

// A plain email has one `@` with text on each side, no space, no control character and no scheme.
fn plain_email(mail: &str) -> bool {
    let Some((local, domain)) = mail.split_once('@') else {
        return false;
    };
    mail.len() <= EMAIL_MAX
        && !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains('@')
        && !mail.contains(':')
        && mail.chars().all(|c| {
            !c.is_whitespace() && !c.is_control() && !crate::support::chars::is_hidden_format(c)
        })
}

// Returns `page` if it's an `https` URL with a host, else `None`.
fn https_page(page: &str) -> Option<String> {
    let url = url::Url::parse(page.trim()).ok()?;
    (url.scheme() == "https" && url.host_str().is_some_and(|host| !host.is_empty()))
        .then(|| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::{top_power_users, PowerUser, SupportContact, MAX_POWER_USERS};
    use crate::matrix::power::Role;

    fn ids(list: &[PowerUser]) -> Vec<&str> {
        list.iter().map(|p| p.user_id.as_str()).collect()
    }

    #[test]
    fn owners_lead_admins_then_moderators() {
        let users = vec![
            ("@mod:example.org".to_owned(), 50),
            ("@admin:example.org".to_owned(), 100),
            ("@member:example.org".to_owned(), 0),
            ("@high:example.org".to_owned(), 150),
            ("@owner:example.org".to_owned(), 100),
        ];
        let list = top_power_users(&["@owner:example.org".to_owned()], &users);
        assert_eq!(
            ids(&list),
            [
                "@owner:example.org",
                "@high:example.org",
                "@admin:example.org",
                "@mod:example.org"
            ]
        );
        assert_eq!(list[0].role, Role::Owner);
        assert_eq!(list[1].role, Role::Admin);
        assert_eq!(list[3].role, Role::Moderator);
    }

    #[test]
    fn list_stops_at_its_limit() {
        let users: Vec<(String, i64)> =
            (0..9).map(|n| (format!("@m{n}:example.org"), 50)).collect();
        let list = top_power_users(&[], &users);
        assert_eq!(list.len(), MAX_POWER_USERS);
        assert_eq!(
            ids(&list),
            [
                "@m0:example.org",
                "@m1:example.org",
                "@m2:example.org",
                "@m3:example.org",
                "@m4:example.org"
            ]
        );
    }

    #[test]
    fn invalid_id_low_level_dropped() {
        let users = vec![
            ("not an id".to_owned(), 100),
            ("@ok:example.org".to_owned(), 49),
            ("@ok2:example.org".to_owned(), -10),
        ];
        assert!(top_power_users(&[], &users).is_empty());
        assert!(top_power_users(&[], &[]).is_empty());
    }

    #[test]
    fn support_file_reads_valid_fields() {
        let file = r#"{
            "contacts": [
                {"matrix_id": "@admin:example.org", "email_address": "admin@hs.org", "role": "m.role.admin"},
                {"matrix_id": "nope", "email_address": "javascript:alert(1)@x.org", "role": "m.role.security"},
                {"email_address": "help desk@hs.org"},
                {"email_address": "sec@hs.org", "role": "m.role.security"}
            ],
            "support_page": "https://hs.org/help"
        }"#;
        let contact = SupportContact::parse(file).expect("a contact");
        assert_eq!(contact.entries.len(), 2);
        assert_eq!(
            contact.entries[0].matrix_id.as_deref(),
            Some("@admin:example.org")
        );
        assert_eq!(contact.entries[0].email.as_deref(), Some("admin@hs.org"));
        assert_eq!(contact.entries[1].matrix_id, None);
        assert_eq!(contact.entries[1].role_label(), "Security");
        assert_eq!(contact.page.as_deref(), Some("https://hs.org/help"));
    }

    #[test]
    fn only_https_page_kept() {
        for page in [
            "http://hs.org/help",
            "javascript:alert(1)",
            "file:///etc",
            "https://",
            "  ",
        ] {
            let file = format!(r#"{{"support_page": "{page}"}}"#);
            assert_eq!(SupportContact::parse(&file), None, "{page}");
        }
    }

    #[test]
    fn older_admins_key_is_read() {
        let file = r#"{"admins": [{"matrix_id": "@alice:example.org", "role": "m.role.admin"}]}"#;
        let contact = SupportContact::parse(file).expect("a contact");
        assert_eq!(
            contact.entries[0].matrix_id.as_deref(),
            Some("@alice:example.org")
        );
    }

    #[test]
    fn unusable_file_returns_none() {
        assert_eq!(SupportContact::parse("<html>"), None);
        assert_eq!(SupportContact::parse("[]"), None);
        assert_eq!(SupportContact::parse("{}"), None);
        assert_eq!(SupportContact::parse(r#"{"contacts": "x"}"#), None);
        assert_eq!(SupportContact::parse(""), None);
    }

    #[test]
    fn contacts_capped_unknown_role_generic() {
        let many: Vec<String> = (0..20)
            .map(|n| format!(r#"{{"matrix_id": "@a{n}:example.org", "role": "xyz"}}"#))
            .collect();
        let file = format!(r#"{{"contacts": [{}]}}"#, many.join(","));
        let contact = SupportContact::parse(&file).expect("a contact");
        assert_eq!(contact.entries.len(), 5);
        assert_eq!(contact.entries[0].role_label(), "Contact");
    }
}
