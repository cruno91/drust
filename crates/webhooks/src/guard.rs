//! Keeps webhooks from reaching the inside of the network.
//!
//! The address is looked up here, every answer is checked, and the request is
//! then made to the checked address, so a name cannot answer with a public
//! address for the check and a private one for the request.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use url::{Host, Url};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum GuardError {
    #[error("Enter a web address that starts with https://.")]
    Scheme,
    #[error("Enter a full web address, such as https://example.com/hook.")]
    Invalid,
    #[error("Leave the name and password out of the address.")]
    Credentials,
    #[error("We could not find this address on the internet.")]
    NotFound,
    #[error("This address leads to a computer inside a private network, which is not allowed.")]
    Private,
}

/// Whether the address is on the public internet. Private, loopback,
/// link-local (which holds the cloud metadata address), shared, documentation,
/// multicast and reserved addresses are not.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || a == 0
        // Shared address space for carriers: 100.64.0.0/10.
        || (a == 100 && (64..128).contains(&b))
        // Protocol assignments: 192.0.0.0/24.
        || (a == 192 && b == 0 && c == 0)
        // Benchmarking: 198.18.0.0/15.
        || (a == 198 && (18..20).contains(&b))
        // Reserved: 240.0.0.0/4.
        || a >= 240)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    // ::ffff:a.b.c.d and ::a.b.c.d are IPv4 addresses.
    if let Some(v4) = ip.to_ipv4() {
        return is_public_v4(v4);
    }
    let [a, b, c, d, e, f, ..] = ip.segments();
    // 64:ff9b::/96 translates to IPv4.
    if a == 0x64 && b == 0xff9b && c == 0 && d == 0 && e == 0 && f == 0 {
        let [g, h] = ip.segments()[6..].try_into().unwrap_or([0, 0]);
        let [w, x] = g.to_be_bytes();
        let [y, z] = h.to_be_bytes();
        return is_public_v4(Ipv4Addr::new(w, x, y, z));
    }
    // 6to4, 2002::/16, holds an IPv4 address that decides where it goes.
    if a == 0x2002 {
        let [w, x] = b.to_be_bytes();
        let [y, z] = c.to_be_bytes();
        return is_public_v4(Ipv4Addr::new(w, x, y, z));
    }
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        // NAT64 for local use, 64:ff9b:1::/48, can lead anywhere in a network.
        || (a == 0x64 && b == 0xff9b && c == 1)
        // IPv4-translated, ::ffff:0:0:0/96.
        || (a == 0 && b == 0 && c == 0 && d == 0 && e == 0xffff && f == 0)
        // Teredo, 2001::/32, tunnels to an address of the client's choosing.
        || (a == 0x2001 && b == 0)
        // The discard prefix, 100::/64.
        || (a == 0x100 && b == 0 && c == 0 && d == 0)
        // Unique local fc00::/7, link-local fe80::/10, site-local fec0::/10.
        || (a & 0xfe00) == 0xfc00
        || (a & 0xffc0) == 0xfe80
        || (a & 0xffc0) == 0xfec0
        // Documentation 2001:db8::/32.
        || (a == 0x2001 && b == 0x0db8))
}

/// An address that has been checked, and where to connect to.
#[derive(Debug)]
pub struct Target {
    pub url: Url,
    /// Set when the address has a name, which must be connected to `addrs`.
    pub name: Option<String>,
    pub addrs: Vec<SocketAddr>,
}

/// Checks the address, and looks the name up. With `allow_private`, for
/// development, `http` and private addresses are fine.
pub async fn resolve(text: &str, allow_private: bool) -> Result<Target, GuardError> {
    let url = Url::parse(text.trim()).map_err(|_| GuardError::Invalid)?;
    match url.scheme() {
        "https" => {}
        "http" if allow_private => {}
        "http" => return Err(GuardError::Scheme),
        _ => return Err(GuardError::Scheme),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(GuardError::Credentials);
    }
    let port = url.port_or_known_default().ok_or(GuardError::Invalid)?;
    let (name, addrs): (Option<String>, Vec<SocketAddr>) = match url.host() {
        None => return Err(GuardError::Invalid),
        Some(Host::Ipv4(ip)) => (None, vec![SocketAddr::new(ip.into(), port)]),
        Some(Host::Ipv6(ip)) => (None, vec![SocketAddr::new(ip.into(), port)]),
        Some(Host::Domain(name)) => {
            let found = tokio::net::lookup_host((name, port))
                .await
                .map_err(|_| GuardError::NotFound)?;
            (Some(name.to_owned()), found.collect())
        }
    };
    if addrs.is_empty() {
        return Err(GuardError::NotFound);
    }
    // Every answer must be public: one private answer is enough to refuse.
    if !allow_private && addrs.iter().any(|addr| !is_public(addr.ip())) {
        return Err(GuardError::Private);
    }
    Ok(Target { url, name, addrs })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn addresses_inside_a_network_are_not_public() {
        for text in [
            "127.0.0.1",
            "127.1.2.3",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "100.127.255.255",
            "0.0.0.0",
            "0.1.2.3",
            "192.0.0.8",
            "198.18.0.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "192.0.2.1",
            "::1",
            "::",
            "fc00::1",
            "fd00::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
            "2001:db8::1",
            "::ffff:127.0.0.1",
            "::ffff:10.1.1.1",
            "::ffff:169.254.169.254",
            "::127.0.0.1",
            "64:ff9b::7f00:1",
            "64:ff9b::a9fe:a9fe",
            "64:ff9b:1::a00:1",
            "64:ff9b:1:ffff::1",
            // 6to4 with a private, loopback or metadata address inside.
            "2002:0a00:0001::1",
            "2002:7f00:0001::1",
            "2002:a9fe:a9fe::1",
            "::ffff:0:a00:1",
            "2001::1",
            "2001:0:4136:e378:8000:63bf:3fff:fdd2",
            "100::1",
        ] {
            assert!(!is_public(ip(text)), "{text}");
        }
    }

    #[test]
    fn addresses_on_the_internet_are_public() {
        for text in [
            "8.8.8.8",
            "1.1.1.1",
            "172.15.0.1",
            "172.32.0.1",
            "100.63.0.1",
            "100.128.0.1",
            "198.17.0.1",
            "198.20.0.1",
            "2606:4700:4700::1111",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
            // 6to4 with a public address inside.
            "2002:0808:0808::1",
            "2001:4860:4860::8888",
            "2001:1::1",
        ] {
            assert!(is_public(ip(text)), "{text}");
        }
    }

    #[tokio::test]
    async fn private_addresses_are_refused_however_they_are_written() {
        for text in [
            "https://127.0.0.1/hook",
            "https://localhost/hook",
            "https://[::1]/hook",
            "https://10.0.0.1:8443/hook",
            "https://169.254.169.254/latest/meta-data",
            // The url crate turns these into 127.0.0.1.
            "https://0x7f.1/hook",
            "https://2130706433/hook",
            "https://[::ffff:7f00:1]/hook",
        ] {
            assert_eq!(
                resolve(text, false).await.err(),
                Some(GuardError::Private),
                "{text}"
            );
        }
    }

    #[tokio::test]
    async fn only_https_without_a_password_is_accepted() {
        assert_eq!(
            resolve("http://8.8.8.8/", false).await.err(),
            Some(GuardError::Scheme)
        );
        assert_eq!(
            resolve("ftp://8.8.8.8/", false).await.err(),
            Some(GuardError::Scheme)
        );
        assert_eq!(
            resolve("not a url", false).await.err(),
            Some(GuardError::Invalid)
        );
        assert_eq!(
            resolve("https://me:pw@8.8.8.8/", false).await.err(),
            Some(GuardError::Credentials)
        );
        assert!(resolve("https://8.8.8.8/hook", false).await.is_ok());
    }

    #[tokio::test]
    async fn development_allows_private_addresses_and_http() {
        let target = resolve("http://127.0.0.1:8080/hook", true).await.unwrap();
        assert_eq!(target.addrs, ["127.0.0.1:8080".parse().unwrap()]);
        assert_eq!(target.name, None);
    }
}
