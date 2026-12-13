use std::net::SocketAddr;

use super::{
    all_public, is_private_ip_host, is_public, keep_public, proxy_hosts, redirect_target,
    PublicOnly,
};

fn addresses(texts: &[&str]) -> Vec<SocketAddr> {
    texts
        .iter()
        .map(|text| SocketAddr::new(text.parse().expect("an address"), 443))
        .collect()
}

const LIMIT: std::time::Duration = std::time::Duration::from_millis(50);

fn url(text: &str) -> url::Url {
    url::Url::parse(text).expect("an address")
}

#[test]
fn only_public_address_fetched() {
    let public = |text: &str| is_public(text.parse().expect("an address"));
    for private in [
        "127.0.0.1",
        "10.0.0.1",
        "192.168.1.1",
        "172.16.0.1",
        "169.254.169.254",
        "100.64.0.1",
        "0.0.0.0",
        "::1",
        "fd00::1",
        "fe80::1",
        "::ffff:127.0.0.1",
    ] {
        assert!(!public(private), "{private}");
    }
    assert!(public("93.184.216.34"));
    assert!(public("2606:2800:220:1::1"));
}

// Reserved ranges are refused too: multicast, the "this network" and future blocks, 6to4,
// Teredo, the old IPv4-compatible form, and DNS64 addresses of a private IPv4 address.
#[test]
fn reserved_address_is_refused() {
    let public = |text: &str| is_public(text.parse().expect("an address"));
    for reserved in [
        "224.0.0.1",
        "239.255.255.250",
        "0.1.2.3",
        "240.0.0.1",
        "192.0.0.8",
        "2001:db8::1",
        "ff02::1",
        "fec0::1",
        "2002:7f00:1::1",
        "2001:0:4136:e378::1",
        "::7f00:1",
        "100::1",
        "64:ff9b:1::1",
        "64:ff9b::7f00:1",
        "64:ff9b::a00:1",
        "3fff::1",
        "::ffff:0:a00:1",
        "2001:2::1",
        "2001:10::1",
        "192.0.2.1",
        "198.51.100.1",
        "203.0.113.255",
        "255.255.255.255",
        "172.31.255.255",
        "100.127.255.255",
        "169.254.0.1",
        "fc00::1",
        "fdff::1",
        "febf::1",
    ] {
        assert!(!public(reserved), "{reserved}");
    }
    for edge in [
        "172.32.0.1",
        "100.128.0.1",
        "100.63.255.255",
        "223.255.255.255",
        "fe00::1",
    ] {
        assert!(public(edge), "{edge}");
    }
    assert!(public("198.18.0.1"));
    assert!(public("3fff:1000::1"), "past the documentation block");
    assert!(public("2001:20::1"), "past the ORCHID block");
    assert!(public("64:ff9b::5db8:d822"));
}

#[tokio::test]
async fn no_redirect_client_checks_address() {
    for refused in [
        "http://im.example/api",
        "https://127.0.0.1/api",
        "https://192.168.1.5/api",
        "https://[fd00::5]/api",
    ] {
        assert!(super::client_for(refused).await.is_err(), "{refused}");
    }
    assert!(super::client_for("https://93.184.216.34/api").await.is_ok());
}

#[test]
fn resolver_drops_private_address() {
    let kept = keep_public(addresses(&["192.168.1.1", "93.184.216.34", "::1"]).into_iter())
        .expect("one address is public");
    assert_eq!(kept, addresses(&["93.184.216.34"]));
}

#[test]
fn private_only_name_refused() {
    assert!(keep_public(addresses(&["10.0.0.7", "fd00::1"]).into_iter()).is_err());
    assert!(keep_public(std::iter::empty()).is_err());
}

#[test]
fn local_redirect_refused() {
    assert!(is_private_ip_host(&url("https://192.168.1.1/admin")));
    assert!(is_private_ip_host(&url("https://[::1]/")));
    assert!(!is_private_ip_host(&url("https://example.org/a.png")));
}

// Each hop is read here and `check_first` sees it, behind a proxy too.
#[test]
fn redirect_names_next_hop() {
    use reqwest::StatusCode;
    let at = url("https://example.org/a/b.png");
    let next = |status, location| redirect_target(&at, status, location);
    assert_eq!(
        next(StatusCode::FOUND, Some("https://intranet.corp/x")),
        Some(Ok(url("https://intranet.corp/x")))
    );
    assert_eq!(
        next(StatusCode::MOVED_PERMANENTLY, Some("/c.png")),
        Some(Ok(url("https://example.org/c.png")))
    );
    assert!(matches!(
        next(StatusCode::TEMPORARY_REDIRECT, None),
        Some(Err(_))
    ));
    assert_eq!(next(StatusCode::OK, Some("/c.png")), None);
    assert_eq!(next(StatusCode::NOT_MODIFIED, None), None);
    assert_eq!(next(StatusCode::MULTIPLE_CHOICES, Some("/c.png")), None);
    assert_eq!(next(StatusCode::USE_PROXY, Some("/c.png")), None);
}

#[test]
fn proxy_hosts_come_from_environment() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        }
    };
    assert!(proxy_hosts(env(&[])).is_empty());
    assert!(proxy_hosts(env(&[("HTTPS_PROXY", "  ")])).is_empty());
    assert_eq!(
        proxy_hosts(env(&[
            ("HTTPS_PROXY", "http://Proxy.Corp:3128"),
            ("all_proxy", "socks5h://10.0.0.2:1080"),
            ("https_proxy", "proxy.corp:3128"),
        ])),
        vec!["10.0.0.2".to_owned(), "proxy.corp".to_owned()]
    );
    assert!(proxy_hosts(env(&[("HTTP_PROXY", "http://plain.corp")])).is_empty());
}

#[test]
fn resolver_trusts_only_proxy() {
    let resolver = PublicOnly {
        proxies: vec!["proxy.corp".to_owned()],
    };
    assert!(resolver.trusts("proxy.corp"));
    assert!(resolver.trusts("PROXY.corp"));
    assert!(!resolver.trusts("router.local"));
    assert!(!PublicOnly {
        proxies: Vec::new()
    }
    .trusts("proxy.corp"));
}

#[test]
fn proxy_private_answer_refuses() {
    assert!(all_public(addresses(&["93.184.216.34"]).into_iter()));
    assert!(!all_public(
        addresses(&["93.184.216.34", "192.168.0.10"]).into_iter()
    ));
}

#[tokio::test]
async fn proxy_private_name_refused() {
    let found = |texts: &'static [&'static str]| async move {
        std::io::Result::Ok(addresses(texts).into_iter())
    };
    assert!(super::refused_after(found(&["127.0.0.1"]), LIMIT).await);
    assert!(!super::refused_after(found(&["93.184.216.34"]), LIMIT).await);
    let failed = async {
        std::io::Result::<std::vec::IntoIter<SocketAddr>>::Err(std::io::ErrorKind::NotFound.into())
    };
    assert!(!super::refused_after(failed, LIMIT).await);
}

// A local resolver that never answers, as on a network where only the proxy
// resolves, holds the request no longer than the connect limit. The request then
// passes.
#[tokio::test]
async fn silent_resolver_behind_proxy_passes() {
    let silent = std::future::pending::<std::io::Result<std::vec::IntoIter<SocketAddr>>>();
    let answer = tokio::time::timeout(LIMIT * 20, super::refused_after(silent, LIMIT)).await;
    assert_eq!(answer, Ok(false), "gives up at limit");
}

#[test]
fn resolver_trusts_manual_proxy() {
    let manual =
        super::super::proxy::Choice::read("manual", "http://proxy.lan:3128").expect("an address");
    super::super::set_choice(manual);
    let resolver = PublicOnly {
        proxies: Vec::new(),
    };
    assert!(resolver.trusts("proxy.lan"), "typed proxy trusted");
    assert!(!resolver.trusts("router.lan"));
}

#[test]
fn no_proxy_ignores_env_proxy() {
    super::super::set_choice(super::super::ProxyChoice::None);
    let env = |name: &str| (name == "HTTPS_PROXY").then(|| "http://proxy.corp:3128".to_owned());
    assert!(super::env_trusted(env).is_empty());
}

#[tokio::test]
async fn proxy_address_refused() {
    let manual = super::super::proxy::Choice::read("manual", "http://proxy.example:3128")
        .expect("an address");
    super::super::set_choice(manual);
    assert_eq!(
        super::check_first("https://proxy.example/a.png").await,
        Err(super::PRIVATE.to_owned()),
        "proxy trust not reused"
    );
}
