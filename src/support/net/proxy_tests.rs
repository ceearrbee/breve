use super::*;

#[test]
fn manual_proxy_must_be_http() {
    assert_eq!(
        check_manual("http://proxy.lan:3128").map(|url| url.to_string()),
        Ok("http://proxy.lan:3128/".to_owned())
    );
    assert!(check_manual("https://proxy.example").is_ok());
    assert_eq!(
        check_manual("proxy.lan:3128").map(|u| u.scheme().to_owned()),
        Ok("http".to_owned()),
        "no scheme means http"
    );
    assert_eq!(check_manual(""), Err(ProxyFault::Empty));
    assert_eq!(check_manual("   "), Err(ProxyFault::Empty));
    assert_eq!(check_manual("http://"), Err(ProxyFault::NotAnAddress));
    assert_eq!(check_manual("not a url"), Err(ProxyFault::NotAnAddress));
    assert_eq!(check_manual("://x"), Err(ProxyFault::NotAnAddress));
    assert_eq!(check_manual("ftp://h"), Err(ProxyFault::Kind));
    for socks in ["socks5://h:1080", "socks5h://h:1080", "socks4://h:1080"] {
        assert_eq!(check_manual(socks), Err(ProxyFault::Kind), "{socks}");
    }
}

#[test]
fn manual_password_address_refused() {
    // GSettings is plain text, so a password belongs in the keyring.
    assert_eq!(
        check_manual("http://u:p%40ss@h:3128"),
        Err(ProxyFault::Password)
    );
    assert_eq!(check_manual("http://u@h:3128"), Err(ProxyFault::Password));
}

#[test]
fn stored_proxy_bad_address_faults() {
    assert_eq!(Choice::read("system", ""), Ok(Choice::System));
    assert_eq!(Choice::read("none", "http://h:1"), Ok(Choice::None));
    assert_eq!(
        Choice::read("manual", "h:3128").map(|c| c.host()),
        Ok(Some("h".to_owned()))
    );
    assert_eq!(Choice::read("manual", "socks5://h"), Err(ProxyFault::Kind));
    assert_eq!(
        Choice::read("anything", ""),
        Ok(Choice::System),
        "unknown mode defaults"
    );
}

#[test]
fn system_choice_follows_environment_first() {
    let only_http = |name: &str| (name == "http_proxy").then(|| "http://env:1".to_owned());
    assert!(
        !environment_names_a_proxy(only_http),
        "http_proxy is http only"
    );
    let set = |name: &str| (name == "HTTPS_PROXY").then(|| "http://env:1".to_owned());
    let unset = |_: &str| None;
    assert!(environment_names_a_proxy(set));
    assert!(!environment_names_a_proxy(unset));
    let blank = |_: &str| Some("  ".to_owned());
    assert!(!environment_names_a_proxy(blank));
}

#[test]
fn gio_answer_maps_all_kinds() {
    let proxy = |text: &str| ProxyLookup::Proxy(url::Url::parse(text).expect("a URL"));
    assert_eq!(from_gio(&["direct://"]), ProxyLookup::Direct);
    assert_eq!(from_gio(&["http://p:3128"]), proxy("http://p:3128"));
    assert_eq!(
        from_gio(&["socks5://p:1080", "http://q:8080"]),
        proxy("http://q:8080"),
        "first usable proxy"
    );
    assert_eq!(
        from_gio(&["socks5://p:1080", "direct://"]),
        ProxyLookup::Direct
    );
    // The desktop asked for a proxy that Breve cannot use. Going direct would
    // show the address that the proxy hides.
    assert_eq!(from_gio(&["socks5://p:1080"]), ProxyLookup::Unusable);
    assert_eq!(from_gio(&["http://"]), ProxyLookup::Unusable);
    assert_eq!(from_gio(&[]), ProxyLookup::Unusable);
}

#[test]
fn unusable_routes_to_dead_address() {
    let target = ProxyLookup::Unusable.target().expect("a target");
    assert_eq!(target.host_str(), Some(UNUSABLE_HOST));
    assert_eq!(ProxyLookup::Direct.target(), None);
}

#[test]
fn resolver_sees_scheme_host_port() {
    let url = url::Url::parse("https://search.example:8443/q?key=SECRET#x").expect("a URL");
    assert_eq!(
        lookup_key(&url).as_deref(),
        Some("https://search.example:8443/")
    );
    let plain = url::Url::parse("https://a.example/p").expect("a URL");
    assert_eq!(lookup_key(&plain).as_deref(), Some("https://a.example/"));
}

#[test]
fn answer_cache_evicts_oldest() {
    let mut answers = Vec::new();
    for n in 0..(MAX_CACHE_ENTRIES + 10) {
        remember(
            &mut answers,
            format!("https://h{n}.example/"),
            ProxyLookup::Direct,
        );
    }
    assert_eq!(answers.len(), MAX_CACHE_ENTRIES);
    assert!(
        answers
            .iter()
            .all(|(key, _, _)| key != "https://h0.example/"),
        "the oldest goes"
    );
}

#[test]
fn unusable_answer_expires_first() {
    assert_eq!(ProxyLookup::Unusable.ttl(), UNUSABLE_TTL);
    assert_eq!(ProxyLookup::Direct.ttl(), SYSTEM_TTL);
    assert!(UNUSABLE_TTL < SYSTEM_TTL);
}

#[test]
fn cache_answers_only_while_fresh() {
    let proxy = url::Url::parse("http://p.example:3128/").expect("a URL");
    let mut answers = Vec::new();
    remember(
        &mut answers,
        "https://a.example/".to_owned(),
        ProxyLookup::Proxy(proxy.clone()),
    );
    assert_eq!(
        fresh_in(&answers, "https://a.example/"),
        Some(ProxyLookup::Proxy(proxy))
    );
    assert_eq!(fresh_in(&answers, "https://b.example/"), None);
    if let Some(old) = Instant::now().checked_sub(SYSTEM_TTL * 2) {
        answers[0].1 = old;
        assert_eq!(fresh_in(&answers, "https://a.example/"), None);
    }
}

#[test]
fn proxy_host_is_noted_once() {
    let mut hosts = Vec::new();
    add_host(&mut hosts, "Proxy.Example");
    add_host(&mut hosts, "proxy.example");
    assert_eq!(hosts, ["proxy.example"]);
}

#[test]
fn localhost_never_uses_manual_proxy() {
    for host in ["localhost", "127.0.0.1", "::1", "matrix.localhost"] {
        assert!(bypasses(host), "{host}");
    }
    assert!(!bypasses("matrix.org"));
    assert!(!bypasses("localhost.example"));
}

#[test]
fn each_choice_builds_client() {
    for choice in [
        Choice::System,
        Choice::None,
        Choice::read("manual", "http://p:3128").expect("an address"),
    ] {
        assert!(
            apply(reqwest::Client::builder(), &choice)
                .expect("a builder")
                .build()
                .is_ok(),
            "{choice:?}"
        );
    }
}

#[test]
fn system_choice_falls_to_sdk() {
    assert!(Choice::System.allows_fallback());
    assert!(!Choice::None.allows_fallback());
    assert!(!Choice::read("manual", "p:1")
        .expect("an address")
        .allows_fallback());
}

#[test]
fn resolver_trusts_manual_host() {
    let manual = Choice::read("manual", "http://proxy.lan:3128").expect("an address");
    assert_eq!(manual.host(), Some("proxy.lan".to_owned()));
    assert_eq!(Choice::None.host(), None);
    assert_eq!(Choice::System.host(), None);
}

#[test]
fn fault_hides_address() {
    for fault in [
        ProxyFault::Empty,
        ProxyFault::NotAnAddress,
        ProxyFault::Kind,
        ProxyFault::Password,
    ] {
        let text = fault.to_string();
        assert!(text.contains("proxy"), "{text}");
        assert!(!text.contains("http"), "{text}");
    }
}

#[tokio::test]
async fn manual_proxy_skips_local_machine() {
    set_choice(Choice::read("manual", "http://proxy.lan:3128").expect("an address"));
    let url = |text: &str| url::Url::parse(text).expect("a URL");
    assert!(proxied(&url("https://matrix.org/a")).await);
    assert!(!proxied(&url("http://localhost:8008/")).await);
    assert!(!proxied(&url("http://[::1]:8008/")).await);
}

#[tokio::test]
async fn no_proxy_proxies_nothing() {
    set_choice(Choice::None);
    let url = url::Url::parse("https://matrix.org/a").expect("a URL");
    assert!(!proxied(&url).await);
}

#[test]
fn bad_stored_address_fails_closed() {
    let choice = Choice::stored("manual", "socks5://h:1080");
    assert_eq!(choice, Choice::Unusable(ProxyFault::Kind));
    assert!(apply(reqwest::Client::builder(), &choice).is_err());
    assert!(!choice.allows_fallback());
    assert_eq!(Choice::stored("none", ""), Choice::None);
}

#[test]
fn bypass_list_adds_no_proxy_hosts() {
    let env = |name: &str| (name == "NO_PROXY").then(|| "matrix.lan, 192.168.1.0/24".to_owned());
    let list = bypass_list(env);
    assert!(list.contains("localhost"));
    assert!(list.contains("matrix.lan"));
    assert!(list.contains("192.168.1.0/24"));
    assert_eq!(bypass_list(|_| None), LOCAL);
}

#[test]
fn web_view_gets_same_choice() {
    assert_eq!(web_proxy(&Choice::None), WebProxy::NoProxy);
    assert_eq!(web_proxy(&Choice::System), WebProxy::Default);
    let manual = Choice::read("manual", "http://p:3128").expect("an address");
    assert_eq!(
        web_proxy(&manual),
        WebProxy::Custom("http://p:3128/".to_owned())
    );
    let unusable = web_proxy(&Choice::Unusable(ProxyFault::Kind));
    assert!(
        matches!(&unusable, WebProxy::Custom(uri) if uri.contains(UNUSABLE_HOST)),
        "{unusable:?}"
    );
}
