//! Account of the server web page (Docker, NAS): the same username and
//! password as the app, picked up automatically.
//!
//! The password never leaves the app or the browser.
//! The app derives a key from the password (PBKDF2-HMAC-SHA256, random
//! salt) and sends the server only that key, the salt and the username.
//! To log in, the browser redoes the same computation and sends back a
//! proof: HMAC(key, challenge), the challenge being drawn by the server on each
//! attempt. The server therefore never sees the password, and an
//! intercepted proof cannot be reused.
//!
//! PBKDF2 rather than Argon2id: the web page is served over HTTP on the local
//! network, where the browser does not offer WebCrypto; the computation is done in
//! plain JavaScript (js/web/pbkdf2.js), which must give the same result.

use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// PBKDF2 rounds: about one second in a browser.
pub const ITERATIONS: u32 = 200_000;
/// Limits accepted by the server (account sent by the app).
const MIN_ITERATIONS: u32 = 100_000;
const MAX_ITERATIONS: u32 = 2_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebAccount {
    pub pseudo: String,
    /// Account fingerprint (shown in the interface, as in the app).
    #[serde(default)]
    pub fingerprint: String,
    /// Salt, in hexadecimal.
    pub salt: String,
    pub iterations: u32,
    /// Key derived from the password, in hexadecimal. It only allows logging
    /// in to the web page; it does not give the password back.
    pub key: String,
    /// Date (seconds): the server keeps the most recent account.
    pub set_at: u64,
}

impl WebAccount {
    /// Account to send to the server, with a fresh salt.
    pub fn new(pseudo: &str, fingerprint: &str, password: &str, now: u64) -> Self {
        let mut salt = [0u8; 16];
        OsRng.fill_bytes(&mut salt);
        let key = pbkdf2(password.as_bytes(), &salt, ITERATIONS);
        Self {
            pseudo: pseudo.to_owned(),
            fingerprint: fingerprint.to_owned(),
            salt: hex::encode(salt),
            iterations: ITERATIONS,
            key: hex::encode(key),
            set_at: now,
        }
    }

    /// The account is complete and reasonable.
    pub fn valid(&self) -> bool {
        let pseudo = self.pseudo.chars().count();
        (1..=64).contains(&pseudo)
            && hex::decode(&self.salt).is_ok_and(|s| (8..=64).contains(&s.len()))
            && hex::decode(&self.key).is_ok_and(|k| k.len() == 32)
            && (MIN_ITERATIONS..=MAX_ITERATIONS).contains(&self.iterations)
    }

    /// Checks the browser's proof for this challenge (hexadecimal).
    pub fn check(&self, challenge: &str, proof: &str) -> bool {
        let (Ok(key), Ok(proof)) = (hex::decode(&self.key), hex::decode(proof)) else {
            return false;
        };
        let expected = hmac(&key, challenge.as_bytes());
        proof.len() == expected.len()
            && proof
                .iter()
                .zip(expected.iter())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                == 0
    }

    /// What the server says about the account, without the key.
    pub fn public(&self) -> serde_json::Value {
        serde_json::json!({ "pseudo": self.pseudo, "fingerprint": self.fingerprint, "set_at": self.set_at })
    }
}

/// Browser proof: HMAC(key, challenge), in hexadecimal.
pub fn proof(key: &[u8], challenge: &str) -> String {
    hex::encode(hmac(key, challenge.as_bytes()))
}

const BLOCK: usize = 64;

fn pads(key: &[u8]) -> (Sha256, Sha256) {
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let inner = Sha256::new().chain_update(k.map(|b| b ^ 0x36));
    let outer = Sha256::new().chain_update(k.map(|b| b ^ 0x5c));
    (inner, outer)
}

/// HMAC-SHA256 (RFC 2104).
pub fn hmac(key: &[u8], message: &[u8]) -> [u8; 32] {
    let (inner, outer) = pads(key);
    let i = inner.chain_update(message).finalize();
    outer.chain_update(i).finalize().into()
}

/// PBKDF2-HMAC-SHA256 (RFC 8018), one 32-byte key.
pub fn pbkdf2(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let (inner, outer) = pads(password);
    let mac = |data: &[u8]| -> [u8; 32] {
        let i = inner.clone().chain_update(data).finalize();
        outer.clone().chain_update(i).finalize().into()
    };
    let mut first = salt.to_vec();
    first.extend_from_slice(&1u32.to_be_bytes());
    let mut u = mac(&first);
    let mut out = u;
    for _ in 1..iterations.max(1) {
        u = mac(&u);
        for (o, x) in out.iter_mut().zip(u.iter()) {
            *o ^= x;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbkdf2_rfc7914() {
        // RFC 7914 §11: PBKDF2-HMAC-SHA256("passwd", "salt", 1).
        assert_eq!(
            hex::encode(pbkdf2(b"passwd", b"salt", 1)),
            "55ac046e56e3089fec1691c22544b605f94185216dde0465e68b9d57c20dacbc"
        );
        // 2 rounds (same value as Python's hashlib.pbkdf2_hmac).
        assert_eq!(
            hex::encode(pbkdf2(b"password", b"salt", 2)),
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
        );
    }

    #[test]
    fn proof_accepted_for_one_key_only() {
        let a = WebAccount::new("damien", "AB12", "un mot de passe", 1);
        assert!(a.valid());
        let key = pbkdf2(
            b"un mot de passe",
            &hex::decode(&a.salt).unwrap(),
            a.iterations,
        );
        assert!(a.check("defi-1", &proof(&key, "defi-1")));
        assert!(!a.check("defi-2", &proof(&key, "defi-1")), "other challenge");
        let wrong = pbkdf2(b"autre", &hex::decode(&a.salt).unwrap(), a.iterations);
        assert!(!a.check("defi-1", &proof(&wrong, "defi-1")));
        assert!(
            !a.public().to_string().contains(&a.key),
            "the key does not leak"
        );
    }

    #[test]
    fn invalid_account_refused() {
        let mut a = WebAccount::new("damien", "", "x", 1);
        a.iterations = 10;
        assert!(!a.valid());
    }
}
