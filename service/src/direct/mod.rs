//! Direct connection (Settings › Server › "Docker container / NAS").
//!
//! In the Docker image (see `docs/DOCKER.md`), the service runs as a
//! relay, without SSH or systemd. The application then drives it through a small
//! HTTP API specific to the container (`listen`), separate from the local API:
//!
//! - it only listens if `VELDRA_CONNEXION_DIRECTE` is given;
//! - it only answers local network addresses (private, `100.64.0.0/10`
//!   of Tailscale and CGNATs, local IPv6 `fc00::/7`), never the Internet;
//! - each request is signed (HMAC-SHA256) with the container's token,
//!   dated and single-use: the token never travels over the network, and
//!   a captured request cannot be replayed. The responses are signed
//!   the same way, and the application refuses those that are not.
//!
//! The routes (`/v1/direct/…`) are those of the SSH-driven relay: status,
//! settings, log and restart.

pub mod listen;

use std::net::IpAddr;

use sha2::{Digest, Sha256};

/// Default port of the direct connection (TCP).
pub const DEFAULT_PORT: u16 = 47_820;
/// Route prefix.
pub const PREFIX: &str = "/v1/direct";
/// Signature headers.
pub const H_DATE: &str = "X-Veldra-Date";
pub const H_NONCE: &str = "X-Veldra-Nonce";
pub const H_SIGNATURE: &str = "X-Veldra-Signature";
/// Tolerated clock difference between the PC and the container, in seconds.
pub const MAX_SKEW: u64 = 300;
/// Minimum length of a token given by hand (`VELDRA_JETON`).
pub const MIN_TOKEN_LEN: usize = 32;

/// True for a local network address: private (10/8, 172.16/12,
/// 192.168/16), shared `100.64.0.0/10` (Tailscale, CGNAT), loopback,
/// or unique local IPv6 (`fc00::/7`). Never an Internet address.
pub fn local_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private() || v4.is_loopback() || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => local_address(IpAddr::V4(v4)),
            None => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
        },
    }
}

/// HMAC-SHA256 (RFC 2104).
pub fn hmac(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let pad = |byte: u8| k.map(|b| b ^ byte);
    let inner = Sha256::new()
        .chain_update(pad(0x36))
        .chain_update(message)
        .finalize();
    Sha256::new()
        .chain_update(pad(0x5c))
        .chain_update(inner)
        .finalize()
        .into()
}

fn body_hash(body: &[u8]) -> String {
    hex::encode(Sha256::digest(body))
}

/// Signature of a request.
pub fn sign_request(
    token: &str,
    method: &str,
    url: &str,
    date: u64,
    nonce: &str,
    body: &[u8],
) -> String {
    let text = format!(
        "veldra-direct-1\n{method}\n{url}\n{date}\n{nonce}\n{}",
        body_hash(body)
    );
    hex::encode(hmac(token.as_bytes(), text.as_bytes()))
}

/// Signature of a response: tied to the request by its nonce.
pub fn sign_response(token: &str, nonce: &str, status: u16, body: &[u8]) -> String {
    let text = format!(
        "veldra-direct-1-reponse\n{nonce}\n{status}\n{}",
        body_hash(body)
    );
    hex::encode(hmac(token.as_bytes(), text.as_bytes()))
}

/// Constant-time comparison.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Random nonce: 16 bytes in hexadecimal.
pub fn new_nonce() -> String {
    use rand_core::{OsRng, RngCore};
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

pub fn valid_nonce(nonce: &str) -> bool {
    nonce.len() == 32 && nonce.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Acceptable token: long enough, with no space or control character.
pub fn valid_token(token: &str) -> bool {
    (MIN_TOKEN_LEN..=256).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_rfc4231() {
        // RFC 4231, case 2.
        let mac = hmac(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            hex::encode(mac),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // Case 6: key longer than a block.
        let mac = hmac(
            &[0xaa; 131],
            b"Test Using Larger Than Block-Size Key - Hash Key First",
        );
        assert_eq!(
            hex::encode(mac),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn local_addresses_only() {
        let ok = [
            "192.168.1.20",
            "10.0.0.5",
            "172.16.0.1",
            "172.31.255.1",
            "100.64.0.1",
            "100.127.255.254",
            "127.0.0.1",
            "::1",
            "fd12:3456::1",
            "::ffff:192.168.0.2",
        ];
        let refused = [
            "8.8.8.8",
            "100.63.255.255",
            "100.128.0.1",
            "172.32.0.1",
            "169.254.1.1",
            "2001:db8::1",
            "fe80::1",
            "::ffff:8.8.8.8",
            "0.0.0.0",
        ];
        for a in ok {
            assert!(local_address(a.parse().unwrap()), "{a}");
        }
        for a in refused {
            assert!(!local_address(a.parse().unwrap()), "{a}");
        }
    }

    #[test]
    fn signatures_bind_everything() {
        let t = "a".repeat(64);
        let n = new_nonce();
        assert!(valid_nonce(&n));
        let s = sign_request(&t, "PUT", "/v1/direct/config", 100, &n, b"{}");
        assert_eq!(
            s,
            sign_request(&t, "PUT", "/v1/direct/config", 100, &n, b"{}")
        );
        assert_ne!(
            s,
            sign_request(&t, "GET", "/v1/direct/config", 100, &n, b"{}")
        );
        assert_ne!(
            s,
            sign_request(&t, "PUT", "/v1/direct/etat", 100, &n, b"{}")
        );
        assert_ne!(
            s,
            sign_request(&t, "PUT", "/v1/direct/config", 101, &n, b"{}")
        );
        assert_ne!(
            s,
            sign_request(&t, "PUT", "/v1/direct/config", 100, &n, b"[]")
        );
        let other = "b".repeat(64);
        assert_ne!(
            s,
            sign_request(&other, "PUT", "/v1/direct/config", 100, &n, b"{}")
        );
        assert_ne!(
            sign_response(&t, &n, 200, b"x"),
            sign_response(&t, &n, 400, b"x")
        );
        assert!(valid_token(&t));
        assert!(!valid_token("court"));
        assert!(!valid_token(&format!("{} ", "a".repeat(40))));
    }
}
