//! Connexion directe (Réglages › Serveur › « Conteneur Docker / NAS »).
//!
//! Dans l'image Docker (voir `docs/DOCKER.md`), le service tourne comme
//! relais, sans SSH ni systemd. L'application le pilote alors par une petite
//! API HTTP propre au conteneur (`ecoute`), à part de l'API locale :
//!
//! - elle n'écoute que si `VELDRA_CONNEXION_DIRECTE` est donné ;
//! - elle ne répond qu'aux adresses du réseau local (privées, `100.64.0.0/10`
//!   de Tailscale et des CGNAT, IPv6 locales `fc00::/7`), jamais à Internet ;
//! - chaque demande est signée (HMAC-SHA256) avec le jeton du conteneur,
//!   datée et à usage unique : le jeton ne circule jamais sur le réseau, et
//!   une demande captée ne peut pas être rejouée. Les réponses sont signées
//!   de même, l'application refuse celles qui ne le sont pas.
//!
//! Les routes (`/v1/direct/…`) sont celles du relais piloté par SSH : état,
//! réglages, journal et redémarrage.

pub mod ecoute;

use std::net::IpAddr;

use sha2::{Digest, Sha256};

/// Port par défaut de la connexion directe (TCP).
pub const DEFAULT_PORT: u16 = 47_820;
/// Préfixe des routes.
pub const PREFIX: &str = "/v1/direct";
/// En-têtes de la signature.
pub const H_DATE: &str = "X-Veldra-Date";
pub const H_NONCE: &str = "X-Veldra-Nonce";
pub const H_SIGNATURE: &str = "X-Veldra-Signature";
/// Écart d'horloge toléré entre le PC et le conteneur, en secondes.
pub const MAX_SKEW: u64 = 300;
/// Longueur minimale d'un jeton donné à la main (`VELDRA_JETON`).
pub const MIN_TOKEN_LEN: usize = 32;

/// Vrai pour une adresse du réseau local : privée (10/8, 172.16/12,
/// 192.168/16), partagée `100.64.0.0/10` (Tailscale, CGNAT), boucle locale,
/// ou IPv6 locale unique (`fc00::/7`). Jamais une adresse d'Internet.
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

/// Signature d'une demande.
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

/// Signature d'une réponse : liée à la demande par son nonce.
pub fn sign_response(token: &str, nonce: &str, status: u16, body: &[u8]) -> String {
    let text = format!(
        "veldra-direct-1-reponse\n{nonce}\n{status}\n{}",
        body_hash(body)
    );
    hex::encode(hmac(token.as_bytes(), text.as_bytes()))
}

/// Comparaison en temps constant.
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

/// Nonce aléatoire : 16 octets en hexadécimal.
pub fn new_nonce() -> String {
    use rand_core::{OsRng, RngCore};
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

pub fn valid_nonce(nonce: &str) -> bool {
    nonce.len() == 32 && nonce.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Jeton acceptable : assez long, sans espace ni caractère de contrôle.
pub fn valid_token(token: &str) -> bool {
    (MIN_TOKEN_LEN..=256).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_rfc4231() {
        // RFC 4231, cas 2.
        let mac = hmac(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            hex::encode(mac),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // Cas 6 : clé plus longue qu'un bloc.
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
