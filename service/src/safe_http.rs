//! HTTP client for addresses coming from other users (proposed
//! sources and the torrents they cite): it only calls public
//! addresses, verified after the DNS resolution and at each redirect. A
//! domain name that points to the local network is therefore refused too.

use std::net::SocketAddr;
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::{Attempt, Policy};
use veldra_core::network::is_public_ip;

const MAX_REDIRECTS: usize = 5;

/// Resolver that discards any non-public address.
struct PublicOnly;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await?
                .filter(|a| is_public_ip(a.ip()))
                .collect();
            if found.is_empty() {
                return Err(format!("{host} ne mène pas à une adresse publique").into());
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

/// An IP address written as is does not go through the resolver: we
/// check it here. Only http and https are accepted.
pub fn url_allowed(url: &reqwest::Url) -> bool {
    let scheme_ok = matches!(url.scheme(), "http" | "https");
    let host_ok = match url.host() {
        Some(url::Host::Ipv4(ip)) => is_public_ip(ip.into()),
        Some(url::Host::Ipv6(ip)) => is_public_ip(ip.into()),
        Some(url::Host::Domain(d)) => {
            let d = d.to_ascii_lowercase();
            d != "localhost" && !d.ends_with(".localhost") && !d.ends_with(".local")
        }
        None => false,
    };
    scheme_ok && host_ok
}

fn follow(attempt: Attempt) -> reqwest::redirect::Action {
    if attempt.previous().len() >= MAX_REDIRECTS {
        attempt.error("trop de redirections")
    } else if url_allowed(attempt.url()) {
        attempt.follow()
    } else {
        attempt.error("redirection vers une adresse locale refusée")
    }
}

pub fn client(timeout: Duration) -> reqwest::Result<reqwest::Client> {
    crate::vpn::client()
        .timeout(timeout)
        .user_agent(concat!("VeldraMesh/", env!("CARGO_PKG_VERSION")))
        .dns_resolver(PublicOnly)
        .redirect(Policy::custom(follow))
        .build()
}

/// Client to talk directly to a peer (IP:port address already verified
/// by the caller). A peer has no reason to redirect: a redirect
/// could target the local network and bypass this check, so it
/// is never followed.
pub fn peer_client(
    timeout: Duration,
    connect_timeout: Duration,
) -> reqwest::Result<reqwest::Client> {
    crate::vpn::client()
        .timeout(timeout)
        .connect_timeout(connect_timeout)
        .redirect(Policy::none())
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_written_as_ip() {
        let ok = |u: &str| url_allowed(&reqwest::Url::parse(u).unwrap());
        assert!(ok("https://example.org/flux.xml"));
        assert!(ok("https://8.8.8.8/x"));
        assert!(!ok("http://192.168.1.1/admin"));
        assert!(!ok("http://[::1]:8080/"));
        assert!(!ok("http://localhost/"));
        assert!(!ok("file:///etc/passwd"));
    }

    #[test]
    fn name_leading_to_local_network_is_refused() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        // "localhost" resolves to 127.0.0.1: refused before any connection.
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let url = format!("http://localhost.:{port}/");
        let result = rt.block_on(async {
            let client = client(Duration::from_secs(5)).unwrap();
            client.get(url).send().await
        });
        assert!(result.is_err());
    }

    #[test]
    fn peer_cannot_redirect() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        std::thread::spawn(move || {
            if let Ok(req) = server.recv() {
                let location =
                    tiny_http::Header::from_bytes("Location", "http://192.168.1.1/admin").unwrap();
                let _ = req.respond(tiny_http::Response::empty(302).with_header(location));
            }
        });
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let status = rt.block_on(async {
            let client = peer_client(Duration::from_secs(5), Duration::from_secs(2)).unwrap();
            client
                .get(format!("http://127.0.0.1:{port}/"))
                .send()
                .await
                .map(|r| r.status().as_u16())
        });
        assert_eq!(status.unwrap(), 302);
    }
}
