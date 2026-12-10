//! Plugin revocation list: when a plugin (or one of its versions)
//! turns out to be malicious, it is revoked from all Veldra instances.
//!
//! The list is signed like version listings (`release.rs`): on
//! GitHub, after the creator's validation, with a key from
//! `signature-maj.pub`. It then travels like them: from GitHub, and
//! from Veldra to Veldra as a fallback. Its number only goes up: an
//! older list (which would not revoke a plugin revoked since) is rejected.

use serde::{Deserialize, Serialize};

use super::is_hex;
use crate::identity::verify_hex;
use crate::release::{release_keys, KeySignature};

pub const MAX_ENTRIES: usize = 2_000;
pub const MAX_REASON: usize = 300;
pub const MAX_VERSIONS: usize = 100;
/// Maximum weight of a received list.
pub const MAX_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revoked {
    /// Item identifier (32 hexadecimal characters).
    pub id: String,
    /// Revoked versions (item numbers); empty: all.
    #[serde(default)]
    pub versions: Vec<u32>,
    /// Why, shown to the user.
    #[serde(default)]
    #[serde(rename = "raison")]
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevocationsBody {
    /// Only goes up from one list to the next.
    #[serde(rename = "numero")]
    pub number: u64,
    #[serde(rename = "publiee_le")]
    pub published_at: u64,
    pub plugins: Vec<Revoked>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revocations {
    pub body: RevocationsBody,
    pub signatures: Vec<KeySignature>,
}

impl RevocationsBody {
    /// Signed bytes: compact JSON, fields in the order of the structure
    /// (the script `outils/github/signer-retraits.mjs` produces the same).
    pub fn signed_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("a revocation list always serializes")
    }

    fn valid(&self) -> bool {
        self.plugins.len() <= MAX_ENTRIES
            && self.plugins.iter().all(|r| {
                is_hex(&r.id, 32)
                    && r.reason.len() <= MAX_REASON
                    && r.versions.len() <= MAX_VERSIONS
            })
    }

    /// Signs with a publishing key (tests; in real life, GitHub signs).
    pub fn sign(self, key: &crate::Identity) -> Revocations {
        let sig = hex::encode(key.sign(&self.signed_bytes()).to_bytes());
        Revocations {
            body: self,
            signatures: vec![KeySignature {
                key: key.public_key_hex(),
                sig,
            }],
        }
    }
}

impl Revocations {
    /// Correct form and signed by a software publishing key.
    pub fn verify(&self) -> bool {
        self.verify_with(&release_keys())
    }

    pub fn verify_with(&self, keys: &[&str]) -> bool {
        if !self.body.valid() {
            return false;
        }
        let bytes = self.body.signed_bytes();
        self.signatures.iter().any(|s| {
            keys.iter().any(|k| k.eq_ignore_ascii_case(&s.key))
                && verify_hex(&s.key, &bytes, &s.sig)
        })
    }

    /// Reason for revocation if this version of this item is revoked.
    pub fn reason(&self, id: &str, version: u32) -> Option<&str> {
        self.body
            .plugins
            .iter()
            .find(|r| r.id == id && (r.versions.is_empty() || r.versions.contains(&version)))
            .map(|r| r.reason.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Identity;

    fn body() -> RevocationsBody {
        RevocationsBody {
            number: 3,
            published_at: 1_800_000_000,
            plugins: vec![
                Revoked {
                    id: "a".repeat(32),
                    versions: vec![],
                    reason: "envoie le catalogue ailleurs".into(),
                },
                Revoked {
                    id: "b".repeat(32),
                    versions: vec![4, 5],
                    reason: String::new(),
                },
            ],
        }
    }

    #[test]
    fn signed_and_read() {
        let key = Identity::generate();
        let key_hex = key.public_key_hex();
        let list = body().sign(&key);
        assert!(list.verify_with(&[&key_hex]));
        // A key other than the software's own: rejected.
        assert!(!list.verify_with(&[&Identity::generate().public_key_hex()]));
        // Modified after signing: rejected.
        let mut forged = list.clone();
        forged.body.plugins.pop();
        assert!(!forged.verify_with(&[&key_hex]));
        assert_eq!(
            list.reason(&"a".repeat(32), 9),
            Some("envoie le catalogue ailleurs")
        );
        assert_eq!(list.reason(&"b".repeat(32), 4), Some(""));
        assert_eq!(list.reason(&"b".repeat(32), 6), None);
        assert_eq!(list.reason(&"c".repeat(32), 1), None);
    }

    #[test]
    fn malformed_identifier_refused() {
        let key = Identity::generate();
        let mut b = body();
        b.plugins[0].id = "../x".into();
        assert!(!b.sign(&key).verify_with(&[&key.public_key_hex()]));
    }

    #[test]
    fn github_script_signature() {
        let raw = include_str!("../../tests/retraits-test.json");
        let list: Revocations = serde_json::from_str(raw).unwrap();
        let key = list.signatures[0].key.clone();
        assert!(list.verify_with(&[&key]));
        assert!(list.reason("0123456789abcdef0123456789abcdef", 2).is_some());
    }

    #[test]
    fn possible_leak() {
        assert!(super::super::plugin::can_leak(&["internet", "catalogue"]));
        assert!(super::super::plugin::can_leak(&["downloads", "internet"]));
        assert!(super::super::plugin::can_leak(&["internet", "shares"]));
        assert!(!super::super::plugin::can_leak(&["shares", "downloads"]));
        assert!(!super::super::plugin::can_leak(&["internet", "theme"]));
        assert!(!super::super::plugin::can_leak(&["catalogue", "downloads"]));
    }
}
