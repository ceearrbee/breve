//! Client for a URL that another user or a third party chose, such as a link's image or
//! video. It reaches no device on the local network.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use super::{
    builder, describe, secure, user_agent, CONNECT_TIMEOUT, MAX_REDIRECTS, REQUEST_TIMEOUT,
};

const PRIVATE: &str = "the address is on a private network";

const PROXY_VARIABLES: [&str; 4] = ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"];

fn proxy_hosts(read: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let mut hosts: Vec<String> = PROXY_VARIABLES
        .iter()
        .filter_map(|name| read(name))
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .filter_map(|value| {
            let value = if value.contains("://") {
                value
            } else {
                format!("http://{value}")
            };
            url::Url::parse(&value)
                .ok()?
                .host_str()
                .map(str::to_ascii_lowercase)
        })
        .collect();
    hosts.sort();
    hosts.dedup();
    hosts
}

// Resolver that gives only public IP addresses for a name, except the user's chosen proxy host.
struct PublicOnly {
    proxies: Vec<String>,
}

impl PublicOnly {
    // True for a proxy host from the environment or this run's setting.
    fn trusts(&self, name: &str) -> bool {
        self.proxies
            .iter()
            .chain(super::proxy::proxy_hosts().iter())
            .any(|proxy| proxy.eq_ignore_ascii_case(name))
    }
}

// The environment proxy hosts, unless this run uses no proxy.
fn env_trusted(read: impl Fn(&str) -> Option<String>) -> Vec<String> {
    if *super::proxy::choice() == super::proxy::Choice::None {
        Vec::new()
    } else {
        proxy_hosts(read)
    }
}

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        let trusted = self.trusts(&host);
        Box::pin(async move {
            let found = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let kept = if trusted {
                found.collect()
            } else {
                keep_public(found)?
            };
            Ok(Box::new(kept.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

fn keep_public(found: impl Iterator<Item = SocketAddr>) -> Result<Vec<SocketAddr>, &'static str> {
    let public: Vec<SocketAddr> = found.filter(|address| is_public(address.ip())).collect();
    if public.is_empty() {
        Err(PRIVATE)
    } else {
        Ok(public)
    }
}

// Whether `url` is an IP literal that is not public. Names go through [`PublicOnly`].
fn is_private_ip_host(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => !is_public(ip.into()),
        Some(url::Host::Ipv6(ip)) => !is_public(ip.into()),
        Some(url::Host::Domain(_)) => false,
        None => true,
    }
}

// Behind a proxy the proxy resolves the name, which is why the app looks first and refuses a
// name with a private IP address. A name the app can't resolve within [`CONNECT_TIMEOUT`]
// passes: a proxy often resolves what the local resolver can't.
async fn refused_behind_proxy(url: &url::Url) -> bool {
    let Some(url::Host::Domain(host)) = url.host() else {
        return false;
    };
    refused_after(tokio::net::lookup_host((host, 0)), CONNECT_TIMEOUT).await
}

// [`refused_behind_proxy`] with the `lookup` of the name, which can take up to
// `limit`.
async fn refused_after<I: Iterator<Item = SocketAddr>>(
    lookup: impl std::future::Future<Output = std::io::Result<I>>,
    limit: std::time::Duration,
) -> bool {
    match tokio::time::timeout(limit, lookup).await {
        Ok(Ok(found)) => !all_public(found),
        Ok(Err(_)) | Err(_) => false,
    }
}

fn all_public(mut found: impl Iterator<Item = SocketAddr>) -> bool {
    found.all(|address| is_public(address.ip()))
}

// The public client. It follows no redirect. [`get`] checks each hop, and a credentialed
// request stops at the first (307 and 308 carry it on). Its resolver, used for `NO_PROXY` hosts
// too, gives only public addresses. For proxied names [`check_first`] looks first.
fn client_without_redirects() -> Result<&'static reqwest::Client, String> {
    static CLIENT: std::sync::OnceLock<Option<reqwest::Client>> = std::sync::OnceLock::new();

    CLIENT
        .get_or_init(|| {
            builder()
                .ok()?
                .user_agent(user_agent())
                .timeout(REQUEST_TIMEOUT)
                .connect_timeout(CONNECT_TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                .https_only(true)
                .dns_resolver(PublicOnly {
                    proxies: env_trusted(|name| std::env::var(name).ok()),
                })
                .build()
                .ok()
        })
        .as_ref()
        .ok_or_else(|| "could not make the request".to_owned())
}

/// Checks before the first request to `url`: `https`, no private IP literal, and behind a
/// proxy no name with a private IP address.
pub(super) async fn check_first(url: &str) -> Result<(), String> {
    secure(url)?;
    let parsed = url::Url::parse(url).map_err(|_| "the address does not read".to_owned())?;
    if is_private_ip_host(&parsed) {
        return Err(PRIVATE.to_owned());
    }
    // The proxy's own name is trusted for the proxy connection, never as a link.
    if parsed.host_str().is_some_and(|host| {
        let host = host.trim_matches(['[', ']']);
        super::proxy::proxy_hosts()
            .iter()
            .any(|proxy| proxy.eq_ignore_ascii_case(host))
    }) {
        return Err(PRIVATE.to_owned());
    }
    let behind_proxy = !env_trusted(|name| std::env::var(name).ok()).is_empty()
        || super::proxy::proxied(&parsed).await;
    if behind_proxy && refused_behind_proxy(&parsed).await {
        return Err(PRIVATE.to_owned());
    }
    Ok(())
}

/// The public client with no redirects, after [`check_first`] of `url`.
pub(super) async fn client_for(url: &str) -> Result<&'static reqwest::Client, String> {
    check_first(url).await?;
    client_without_redirects()
}

/// [`super::get`] through the public client. Each redirect goes through [`check_first`], which
/// refuses a hop to a private name behind a proxy too.
pub(super) async fn get(
    url: &str,
    shape: impl Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
) -> Result<reqwest::Response, String> {
    let mut at = url::Url::parse(url).map_err(|_| "the address does not read".to_owned())?;
    for _ in 0..=MAX_REDIRECTS {
        check_first(at.as_str()).await?;
        let response = shape(client_without_redirects()?.get(at.as_str()))
            .send()
            .await
            .map_err(|error| describe(&error))?;
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok());
        match redirect_target(&at, response.status(), location) {
            None => {
                return response
                    .error_for_status()
                    .map_err(|error| describe(&error));
            }
            Some(next) => at = next?,
        }
    }
    Err("too many redirects".to_owned())
}

// Next URL of a redirect response, or `None` for any other response.
fn redirect_target(
    at: &url::Url,
    status: reqwest::StatusCode,
    location: Option<&str>,
) -> Option<Result<url::Url, String>> {
    use reqwest::StatusCode;
    // The codes reqwest's own policy follows.
    let follows = [
        StatusCode::MOVED_PERMANENTLY,
        StatusCode::FOUND,
        StatusCode::SEE_OTHER,
        StatusCode::TEMPORARY_REDIRECT,
        StatusCode::PERMANENT_REDIRECT,
    ];
    if !follows.contains(&status) {
        return None;
    }
    Some(
        location
            .and_then(|location| at.join(location).ok())
            .ok_or_else(|| "the redirect has no address".to_owned()),
    )
}

// IPv4 prefixes that are not public, as (network, prefix length). The broadcast address is
// inside 240/4.
const RESERVED_V4: [(Ipv4Addr, u8); 13] = [
    (Ipv4Addr::UNSPECIFIED, 8),           // this network
    (Ipv4Addr::new(10, 0, 0, 0), 8),      // private
    (Ipv4Addr::new(100, 64, 0, 0), 10),   // shared
    (Ipv4Addr::new(127, 0, 0, 0), 8),     // loopback
    (Ipv4Addr::new(169, 254, 0, 0), 16),  // link-local
    (Ipv4Addr::new(172, 16, 0, 0), 12),   // private
    (Ipv4Addr::new(192, 0, 0, 0), 24),    // protocol assignments
    (Ipv4Addr::new(192, 0, 2, 0), 24),    // documentation
    (Ipv4Addr::new(192, 168, 0, 0), 16),  // private
    (Ipv4Addr::new(198, 51, 100, 0), 24), // documentation
    (Ipv4Addr::new(203, 0, 113, 0), 24),  // documentation
    (Ipv4Addr::new(224, 0, 0, 0), 4),     // multicast
    (Ipv4Addr::new(240, 0, 0, 0), 4),     // future use and broadcast
];

// IPv6 prefixes that are not public, as (network, prefix length). The IPv4-mapped and
// `64:ff9b::/96` forms are not listed; [`is_public`] checks the IPv4 address inside them.
const RESERVED_V6: [(Ipv6Addr, u8); 14] = [
    (Ipv6Addr::UNSPECIFIED, 96), // IPv4-compatible, unspecified, loopback
    (Ipv6Addr::new(0, 0, 0, 0, 0xffff, 0, 0, 0), 96), // IPv4-translated
    (Ipv6Addr::new(0x64, 0xff9b, 1, 0, 0, 0, 0, 0), 48), // local NAT64
    (Ipv6Addr::new(0x100, 0, 0, 0, 0, 0, 0, 0), 64), // discard
    (Ipv6Addr::new(0x2001, 0, 0, 0, 0, 0, 0, 0), 32), // Teredo
    (Ipv6Addr::new(0x2001, 2, 0, 0, 0, 0, 0, 0), 48), // benchmark
    (Ipv6Addr::new(0x2001, 0x10, 0, 0, 0, 0, 0, 0), 28), // ORCHID
    (Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0), 32), // documentation
    (Ipv6Addr::new(0x2002, 0, 0, 0, 0, 0, 0, 0), 16), // 6to4
    (Ipv6Addr::new(0x3fff, 0, 0, 0, 0, 0, 0, 0), 20), // documentation
    (Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0), 7), // unique local
    (Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 10), // link-local
    (Ipv6Addr::new(0xfec0, 0, 0, 0, 0, 0, 0, 0), 10), // site-local
    (Ipv6Addr::new(0xff00, 0, 0, 0, 0, 0, 0, 0), 8), // multicast
];

// Whether `ip` is on the public internet: not loopback, private, link-local, shared, multicast,
// reserved or unspecified. The benchmark block 198.18/15 passes: a TUN proxy gives it for
// every name.
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let bits = u32::from(v4);
            !RESERVED_V4
                .iter()
                .any(|&(net, len)| (bits ^ u32::from(net)) >> (32 - len) == 0)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public(IpAddr::V4(v4));
            }
            let seg = v6.segments();
            if seg[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                let embedded = (u32::from(seg[6]) << 16) | u32::from(seg[7]);
                return is_public(IpAddr::V4(embedded.into()));
            }
            let bits = u128::from(v6);
            !RESERVED_V6
                .iter()
                .any(|&(net, len)| (bits ^ u128::from(net)) >> (128 - len) == 0)
        }
    }
}

#[cfg(test)]
mod tests;
