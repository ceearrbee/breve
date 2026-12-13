//! The GIF providers, with key locations and the wording each provider's terms require.
//! A new provider is a [`Kind`], a row in [`PROVIDERS`] and an arm in [`super::search`].

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Klipy,
    Giphy,
}

#[derive(Debug)]
pub(crate) struct Provider {
    pub(crate) kind: Kind,
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
    /// The search box placeholder. Each provider's terms require these words in every
    /// language, so don't translate them.
    pub(crate) search_hint: &'static str,
    pub(crate) keys_url: &'static str,
    /// The `type` attribute of the keyring item.
    pub(crate) keyring_type: &'static str,
    pub(crate) keyring_label: &'static str,
    pub(crate) env_var: &'static str,
    /// A key file in the working directory, read by a development build only.
    pub(crate) dev_file: &'static str,
    pub(crate) config_file: &'static str,
}

/// KLIPY. `docs.klipy.com/attribution` requires the placeholder.
pub(crate) const KLIPY: Provider = Provider {
    kind: Kind::Klipy,
    id: "klipy",
    name: "KLIPY",
    search_hint: "Search KLIPY",
    keys_url: crate::config::KLIPY_KEYS_URL,
    keyring_type: "klipy-api-key",
    keyring_label: "Klipy API key",
    env_var: "KLIPY_API_KEY",
    dev_file: ".klipy",
    config_file: "klipy",
};

/// GIPHY. Its terms require "Powered by GIPHY" and the logo beside the results.
pub(crate) const GIPHY: Provider = Provider {
    kind: Kind::Giphy,
    id: "giphy",
    name: "GIPHY",
    search_hint: "Search GIPHY",
    keys_url: crate::config::GIPHY_KEYS_URL,
    keyring_type: "giphy-api-key",
    keyring_label: "GIPHY API key",
    env_var: "GIPHY_API_KEY",
    dev_file: ".giphy",
    config_file: "giphy",
};

pub(crate) const PROVIDERS: &[&Provider] = &[&KLIPY, &GIPHY];

fn resolve(id: &str) -> &'static Provider {
    PROVIDERS
        .iter()
        .find(|provider| provider.id == id)
        .unwrap_or(&PROVIDERS[0])
}

/// The provider in use for the setting `choice`: the one it names, or for `auto`
/// the first that `has_key`, so a build that bakes only one key still works.
pub(crate) fn active_id(choice: &str, has_key: impl Fn(&Provider) -> bool) -> &'static Provider {
    if choice != "auto" {
        return resolve(choice);
    }
    PROVIDERS
        .iter()
        .find(|provider| has_key(provider))
        .unwrap_or(&PROVIDERS[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    // KLIPY's key locations are those that 0.1.91 wrote, and an existing key still counts.
    #[test]
    fn klipy_key_locations_stable() {
        assert_eq!(KLIPY.keyring_type, "klipy-api-key");
        assert_eq!(KLIPY.env_var, "KLIPY_API_KEY");
        assert_eq!(KLIPY.dev_file, ".klipy");
        assert_eq!(KLIPY.config_file, "klipy");
    }

    #[test]
    fn providers_have_own_key_locations() {
        for field in [
            |p: &Provider| p.id,
            |p: &Provider| p.keyring_type,
            |p: &Provider| p.env_var,
            |p: &Provider| p.dev_file,
            |p: &Provider| p.config_file,
        ] {
            let names: std::collections::HashSet<_> = PROVIDERS.iter().map(|p| field(p)).collect();
            assert_eq!(names.len(), PROVIDERS.len());
        }
        let kinds: Vec<_> = PROVIDERS.iter().map(|p| p.kind).collect();
        assert_eq!(kinds, [Kind::Klipy, Kind::Giphy]);
    }

    #[test]
    fn unknown_id_resolves_to_klipy() {
        assert_eq!(PROVIDERS[0].id, "klipy", "KLIPY is the default");
        for provider in PROVIDERS {
            assert_eq!(resolve(provider.id).id, provider.id);
        }
        assert_eq!(resolve("tenor").id, "klipy");
    }

    // With no key at all, `auto` takes KLIPY.
    #[test]
    fn auto_takes_first_keyed_provider() {
        let none = |_: &Provider| false;
        let giphy_only = |p: &Provider| p.id == "giphy";
        let both = |_: &Provider| true;
        assert_eq!(active_id("giphy", none).id, "giphy");
        assert_eq!(active_id("klipy", giphy_only).id, "klipy");
        assert_eq!(active_id("auto", none).id, "klipy");
        assert_eq!(active_id("auto", giphy_only).id, "giphy");
        assert_eq!(active_id("auto", both).id, "klipy");
        assert_eq!(active_id("tenor", giphy_only).id, "klipy");
    }
}
