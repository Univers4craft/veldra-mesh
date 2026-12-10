//! Proposed sources: a user can propose one of their sources
//! (Archive.org collection or RSS feed) to other Veldra users.
//! The proposal is signed; on the others' side, it appears in
//! Settings > Sources and is added only by a click, never on its own.
//!
//! An address that contains a personal key (passkey...) or that targets a
//! local network is never proposed or accepted.

use serde::{Deserialize, Serialize};

use crate::identity::{verify_hex, Identity};
use crate::listing::Category;
use crate::sources::{is_collection, is_feed_url};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProposalBody {
    /// "archive" or "rss".
    pub kind: String,
    pub name: String,
    pub value: String,
    pub category: String,
    pub publisher: String,
    pub publisher_name: String,
    pub published_at: u64,
    /// Content source X (absent otherwise: signatures of old
    /// proposals unchanged).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adult: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    #[serde(flatten)]
    pub body: ProposalBody,
    pub signature: String,
}

impl ProposalBody {
    pub fn sign(self, identity: &Identity) -> Result<Proposal, &'static str> {
        self.validate()?;
        let bytes = serde_json::to_vec(&self).map_err(|_| "proposition illisible")?;
        Ok(Proposal {
            signature: hex::encode(identity.sign(&bytes).to_bytes()),
            body: self,
        })
    }

    fn validate(&self) -> Result<(), &'static str> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 60 || self.publisher_name.chars().count() > 40
        {
            return Err("nom invalide");
        }
        if Category::parse(&self.category).is_none() {
            return Err("catégorie inconnue");
        }
        check_shareable(&self.kind, &self.value)
    }
}

impl Proposal {
    /// Form and signature: to be called on every received proposal.
    pub fn verify(&self) -> bool {
        self.body.validate().is_ok()
            && serde_json::to_vec(&self.body)
                .is_ok_and(|b| verify_hex(&self.body.publisher, &b, &self.signature))
    }
}

/// Can a source leave this PC? Feeds must be https,
/// on a public domain name, and contain no personal key.
pub fn check_shareable(kind: &str, value: &str) -> Result<(), &'static str> {
    match kind {
        "archive" if is_collection(value) => Ok(()),
        "rss" if is_feed_url(value) => {
            let rest = value
                .strip_prefix("https://")
                .ok_or("seules les adresses https peuvent être proposées")?;
            let (host_port, path) = rest.split_once('/').unwrap_or((rest, ""));
            let host = host_port
                .rsplit('@')
                .next()
                .unwrap_or("")
                .split(':')
                .next()
                .unwrap_or("");
            if host_port.contains('@') || !is_public_host(host) {
                return Err("adresse locale ou invalide");
            }
            if has_personal_key(path) {
                return Err("l'adresse contient une clé personnelle");
            }
            Ok(())
        }
        _ => Err("source invalide"),
    }
}

/// Public domain name: no IP address, no local name.
fn is_public_host(host: &str) -> bool {
    let host = host.to_lowercase();
    host.contains('.')
        && host.parse::<std::net::IpAddr>().is_err()
        && !host.starts_with('[')
        && !["localhost", ".local", ".lan", ".home", ".internal", ".arpa"]
            .iter()
            .any(|s| host == *s || host.ends_with(s))
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// Parameter or segment that looks like a key: passkey=, token=..., or a
/// long hexadecimal sequence in the path.
fn has_personal_key(path: &str) -> bool {
    const NAMES: [&str; 12] = [
        "passkey",
        "pass",
        "key",
        "token",
        "auth",
        "apikey",
        "api_key",
        "secret",
        "sid",
        "uid",
        "torrent_pass",
        "rsskey",
    ];
    let lower = path.to_lowercase();
    let (path, query) = lower.split_once('?').unwrap_or((&lower, ""));
    let named = query.split('&').any(|pair| {
        let name = pair.split('=').next().unwrap_or("");
        NAMES
            .iter()
            .any(|n| name == *n || name.ends_with(&format!("_{n}")))
    });
    let long_secret = path
        .split(['/', '.', '-', '_'])
        .chain(query.split(['=', '&']))
        .any(|part| part.len() >= 20 && part.chars().all(|c| c.is_ascii_hexdigit()));
    named || long_secret
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proposable_addresses() {
        assert!(check_shareable("rss", "https://exemple.org/flux.xml").is_ok());
        assert!(check_shareable("rss", "https://exemple.org/rss?cat=films").is_ok());
        assert!(check_shareable("archive", "silent_films").is_ok());
        assert!(check_shareable("rss", "http://exemple.org/flux.xml").is_err());
        assert!(check_shareable("rss", "https://192.168.1.1/flux").is_err());
        assert!(check_shareable("rss", "https://nas.local/flux").is_err());
        assert!(check_shareable("rss", "https://alice@exemple.org/flux").is_err());
        assert!(check_shareable("rss", "https://t.exemple.org/rss?passkey=abc").is_err());
        assert!(check_shareable("rss", "https://t.exemple.org/rss?cat=1&torrent_pass=x").is_err());
        assert!(check_shareable(
            "rss",
            "https://t.exemple.org/rss/0123456789abcdef0123456789abcdef"
        )
        .is_err());
    }

    #[test]
    fn signature_verified() {
        let id = Identity::generate();
        let p = ProposalBody {
            kind: "archive".into(),
            name: "Films muets".into(),
            value: "silent_films".into(),
            category: "film".into(),
            publisher: id.public_key_hex(),
            publisher_name: "alice".into(),
            published_at: 1,
            adult: false,
        }
        .sign(&id)
        .unwrap();
        assert!(p.verify());
        let mut forged = p.clone();
        forged.body.value = "autre_collection".into();
        assert!(!forged.verify());
    }
}
