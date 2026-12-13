/// `consents` plus `key`, without duplicating it.
pub(super) fn with(consents: &[String], key: &str) -> Vec<String> {
    let mut out = consents.to_vec();
    if !out.iter().any(|kept| kept == key) {
        out.push(key.to_owned());
    }
    out
}

pub(super) fn stored() -> Vec<String> {
    crate::settings::integration_manager_consents()
}

pub(super) fn allow(user: &str, api_url: &str) {
    let key = crate::matrix::integrations::consent_key(user, api_url);
    crate::settings::set_integration_manager_consents(&with(&stored(), &key));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(urls: &[&str]) -> Vec<String> {
        urls.iter().map(|url| (*url).to_owned()).collect()
    }

    #[test]
    fn adding_twice_stores_one_copy() {
        let once = with(&[], "https://a.example/api");
        assert_eq!(once, list(&["https://a.example/api"]));
        assert_eq!(with(&once, "https://a.example/api"), once);
        assert_eq!(
            with(&once, "https://b.example/api"),
            list(&["https://a.example/api", "https://b.example/api"])
        );
    }

    #[test]
    fn match_is_exact() {
        let all = list(&["https://a/api"]);
        assert_eq!(with(&all, "https://a/api/").len(), 2);
        assert_eq!(with(&all, "https://A/api").len(), 2);
    }
}
