//! Homeserver facts for Diagnostics. They cover the Matrix versions, the unstable features Breve
//! reads and the endpoints the homeserver didn't serve this run (`super::support`).

use matrix_sdk::Client;

const READ_FEATURES: &[&str] = &[
    super::scheduled::FEATURE,
    super::extended_profile::PROFILE_FIELDS[0],
    super::extended_profile::PROFILE_FIELDS[1],
    super::thread_follow::FEATURE,
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HomeserverFacts {
    pub homeserver_base_url: String,
    pub versions: Vec<String>,
    pub features: Vec<String>,
    pub not_served: Vec<&'static str>,
}

pub(crate) async fn homeserver_facts(client: &Client) -> HomeserverFacts {
    let homeserver_base_url = client.homeserver().to_string();
    let not_served = super::support::not_served_names(&homeserver_base_url);
    let mut facts = HomeserverFacts {
        homeserver_base_url,
        not_served,
        ..HomeserverFacts::default()
    };
    if let Ok(supported) = client.supported_versions().await {
        facts.versions = supported
            .versions
            .iter()
            .map(|version| {
                version
                    .as_str()
                    .map_or_else(|| format!("{version:?}"), str::to_owned)
            })
            .collect();
        facts.features = read_features(
            supported
                .features
                .iter()
                .map(matrix_sdk::ruma::api::FeatureFlag::as_str),
        );
    }
    facts
}

fn read_features<'a>(advertised: impl Iterator<Item = &'a str>) -> Vec<String> {
    let advertised: Vec<&str> = advertised.collect();
    READ_FEATURES
        .iter()
        .filter(|name| advertised.contains(name))
        .map(|name| (*name).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::read_features;

    #[test]
    fn only_read_features_show() {
        let found = read_features(["org.example.other", "org.matrix.msc4140"].into_iter());
        assert_eq!(found, ["org.matrix.msc4140"]);
        assert!(read_features(std::iter::empty()).is_empty());
        let stable = read_features(["uk.tcpip.msc4133.stable"].into_iter());
        assert_eq!(stable, ["uk.tcpip.msc4133.stable"]);
    }
}
