//! Keeping a fetch on the public internet.
//!
//! A server that imports links its users send must not fetch from its own
//! network for them. The host of a URL is checked after its name is resolved,
//! on the addresses the connection then uses, and again on every redirect.

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::{redirect, ClientBuilder, Url};
use std::error::Error;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;

/// The message for a URL that is not a page on the public internet.
pub const NOT_PUBLIC: &str = "The URL is not a page on the public internet";

/// What a blocked fetch fails with. `reqwest` wraps it, see [`is_not_public`].
#[derive(Debug, thiserror::Error)]
#[error("{NOT_PUBLIC}")]
pub(crate) struct NotPublic;

pub(crate) type AddressRule = fn(IpAddr) -> bool;

/// Makes the client connect to `allowed` addresses only. The first URL of a
/// request needs [`url_allowed`] as well: a redirect policy does not see it,
/// and a resolver is not asked about an IP address.
pub(crate) fn restrict(builder: ClientBuilder, allowed: AddressRule) -> ClientBuilder {
    builder
        // A proxy would resolve the name itself, past the check below.
        .no_proxy()
        .dns_resolver(Arc::new(CheckedResolver(allowed)))
        .redirect(redirect::Policy::custom(move |attempt| {
            if url_allowed(attempt.url(), allowed) {
                redirect::Policy::default().redirect(attempt)
            } else {
                attempt.error(NotPublic)
            }
        }))
}

/// Whether `url` is http(s) and does not name a refused IP address outright.
/// `Url` has already turned spellings such as `http://2130706433/` into plain
/// addresses. Names pass: the resolver checks them.
pub(crate) fn url_allowed(url: &Url, allowed: AddressRule) -> bool {
    let host = url.host_str().unwrap_or_default();
    let host = host.trim_start_matches('[').trim_end_matches(']');
    matches!(url.scheme(), "http" | "https") && host.parse::<IpAddr>().map_or(true, allowed)
}

/// Whether a request failed because of an address that is not allowed.
pub(crate) fn is_not_public(error: &reqwest::Error) -> bool {
    let mut source = error.source();
    while let Some(error) = source {
        if error.is::<NotPublic>() {
            return true;
        }
        source = error.source();
    }
    false
}

struct CheckedResolver(AddressRule);

impl Resolve for CheckedResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let allowed = self.0;
        Box::pin(async move {
            let mut addresses: Vec<_> =
                tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            addresses.retain(|address| allowed(address.ip()));
            if addresses.is_empty() {
                return Err(NotPublic.into());
            }
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

pub(crate) fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_public_v4(v4),
            None => is_public_v6(v6),
        },
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    !(address.is_private()
        || address.is_loopback()
        || address.is_link_local() // cloud metadata services
        || address.is_multicast()
        || address.is_documentation()
        || a == 0
        || a >= 240 // reserved, broadcast
        || (a == 100 && (64..128).contains(&b)) // carrier-grade NAT
        || (a == 192 && b == 0 && c == 0) // protocol assignments
        || (a == 198 && (b == 18 || b == 19))) // benchmarking
}

/// Global unicast is 2000::/3; everything else (loopback, private, link-local,
/// NAT64) is refused, and so are the parts of it that are not plain hosts.
fn is_public_v6(address: Ipv6Addr) -> bool {
    let [a, b, ..] = address.segments();
    (a & 0xe000) == 0x2000
        && !(a == 0x2001 && b < 0x0200) // protocol assignments, Teredo
        && !(a == 0x2001 && b == 0x0db8) // documentation
        && !(a == 0x3fff && b < 0x1000) // documentation
        && a != 0x2002 // 6to4, which wraps an IPv4 address
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_are_allowed() {
        for public in [
            "1.1.1.1",
            "100.63.0.1",
            "172.15.0.1",
            "172.32.0.1",
            "192.0.1.1",
            "198.20.0.1",
            "2606:4700:4700::1111",
            "2a00:1450:4001::1",
            "::ffff:1.1.1.1",
        ] {
            assert!(is_public(public.parse().unwrap()), "{public}");
        }
        for private in [
            "0.0.0.0",
            "10.0.0.5",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.17.0.2",
            "192.0.0.1",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:10.0.0.5",
            "::127.0.0.1",
            "64:ff9b::a00:5",
            "2001::1",
            "2001:db8::1",
            "2002:7f00:1::1",
            "fd00:ec2::254",
            "fe80::1",
            "ff02::1",
        ] {
            assert!(!is_public(private.parse().unwrap()), "{private}");
        }
    }
}
