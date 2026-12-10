//! Software updates: each version is built and signed (Ed25519)
//! on GitHub, after manual validation by the creator; the signed
//! version listing then circulates via GitHub or peer to peer, and everyone verifies
//! before installing.
//!
//! - The public publishing keys are written in the code
//!   (`signature-maj.pub`, one per line). Their private keys exist only
//!   in a GitHub secret: no PC can publish a version.
//! - The creator's key (`createur.pub`) is now only used for updates
//!   for the transition: older versions only know it and
//!   read the `signature` field; new ones ignore it.
//! - Each file is designated by its SHA-256 fingerprint, written in the
//!   signed listing: a peer cannot slip in other content.
//! - A version is accepted only if it is more recent (build
//!   number): it is impossible to roll someone back.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::identity::{verify_hex, Identity};
use crate::secrets::{SecretError, SecretStore};

/// Public key of the creator, in hexadecimal ("A note to the creator" letters,
/// and transition signature for old versions).
const CREATOR_FILE: &str = include_str!("../createur.pub");
/// Public publishing keys of updates, one per line (`#`:
/// comment). None: updates disabled.
const RELEASE_KEYS_FILE: &str = include_str!("../signature-maj.pub");
/// Displayed published version ("0.3.2"), see `build.rs`.
pub const VERSION: &str = env!("VELDRA_VERSION");
/// Server version ("1.4.0", tags `serveur-vX.Y.Z`), empty as long
/// as no server version has been published. The server (Docker, NAS
/// or Linux relay) has its own versions, published without touching
/// the app; it also takes the app versions.
pub const SERVER_VERSION: &str = env!("VELDRA_SERVEUR_VERSION");
/// Number of this build (commit date), 0 without git.
pub const BUILD: &str = env!("VELDRA_BUILD");
pub const COMMIT: &str = env!("VELDRA_COMMIT");
/// Title of the last commit: what the version brings.
pub const NOTES: &str = env!("VELDRA_NOTES");

pub const MAX_FILES: usize = 8;
pub const MAX_FILE_BYTES: u64 = 300 * 1024 * 1024;
/// Size of the "What's new" of a version, in bytes.
pub const MAX_NOTES: usize = 2000;
const SECRET_ENTRY: &str = "createur";

pub fn creator_key() -> Option<&'static str> {
    let key = CREATOR_FILE.trim();
    (key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())).then_some(key)
}

/// Keys that can sign an update.
pub fn release_keys() -> Vec<&'static str> {
    parse_keys(RELEASE_KEYS_FILE)
}

fn parse_keys(text: &str) -> Vec<&str> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|k| k.len() == 64 && k.bytes().all(|b| b.is_ascii_hexdigit()))
        .collect()
}

pub fn current_build() -> u64 {
    BUILD.parse().unwrap_or(0)
}

/// Platform of this build ("linux-x86_64", "windows-x86_64"...).
pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseFile {
    /// Name in the install folder ("veldrad", "veldra.exe"...).
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub platform: String,
    pub files: Vec<ReleaseFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseBody {
    pub build: u64,
    pub commit: String,
    pub published_at: u64,
    pub notes: String,
    pub packages: Vec<Package>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub body: ReleaseBody,
    /// Signature by the creator's old key, read only by
    /// versions from before signing on GitHub (empty otherwise).
    #[serde(default)]
    pub signature: String,
    /// Signatures by the publishing keys (`signature-maj.pub`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signatures: Vec<KeySignature>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeySignature {
    /// Public key, in hexadecimal.
    #[serde(rename = "cle")]
    pub key: String,
    pub sig: String,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ReleaseError {
    #[error("aucune clé de créateur dans cette version du logiciel")]
    NoCreator,
    #[error("signature du créateur invalide")]
    Signature,
    #[error("fiche de version mal formée : {0}")]
    Invalid(&'static str),
    #[error("cette clé n'est pas celle du créateur")]
    NotCreator,
    #[error("aucune clé de publication dans cette version du logiciel")]
    NoReleaseKey,
}

impl ReleaseBody {
    /// Signed bytes: the listing as compact JSON, fields in the order of the
    /// structure (the GitHub signing script, `outils/github/signer-maj.mjs`,
    /// produces exactly the same).
    pub fn signed_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("a version listing always serializes")
    }

    fn validate(&self) -> Result<(), ReleaseError> {
        if self.notes.len() > MAX_NOTES || self.commit.len() > 40 || self.packages.len() > 8 {
            return Err(ReleaseError::Invalid("trop longue"));
        }
        for p in &self.packages {
            if p.platform.is_empty()
                || p.platform.len() > 40
                || p.files.is_empty()
                || p.files.len() > MAX_FILES
            {
                return Err(ReleaseError::Invalid("paquet"));
            }
            for f in &p.files {
                if !safe_name(&f.name)
                    || !is_sha256(&f.sha256)
                    || f.size == 0
                    || f.size > MAX_FILE_BYTES
                {
                    return Err(ReleaseError::Invalid("fichier"));
                }
            }
        }
        Ok(())
    }

    /// Signs with a publishing key (tests; in real life, GitHub signs).
    pub fn sign(self, key: &Identity) -> Result<Release, ReleaseError> {
        self.validate()?;
        let sig = hex::encode(key.sign(&self.signed_bytes()).to_bytes());
        Ok(Release {
            body: self,
            signature: String::new(),
            signatures: vec![KeySignature {
                key: key.public_key_hex(),
                sig,
            }],
        })
    }
}

impl Release {
    /// Checks the form and signature of a publishing key. To be called
    /// on every received listing, from GitHub as well as from a peer.
    pub fn verify(&self) -> Result<(), ReleaseError> {
        let keys = release_keys();
        if keys.is_empty() {
            return Err(ReleaseError::NoReleaseKey);
        }
        self.verify_with(&keys)
    }

    fn verify_with(&self, keys: &[&str]) -> Result<(), ReleaseError> {
        self.body.validate()?;
        let bytes = self.body.signed_bytes();
        self.signatures
            .iter()
            .any(|s| {
                keys.iter().any(|k| k.eq_ignore_ascii_case(&s.key))
                    && verify_hex(&s.key, &bytes, &s.sig)
            })
            .then_some(())
            .ok_or(ReleaseError::Signature)
    }

    /// Transition: adds the signature of the creator's old key, so
    /// that older versions accept this listing. Refused if the listing
    /// is not already signed by GitHub: the creator's PC can only
    /// relay a validated version, never fabricate one.
    pub fn countersign_legacy(&mut self, creator: &Identity) -> Result<(), ReleaseError> {
        self.verify()?;
        if creator_key() != Some(creator.public_key_hex().as_str()) {
            return Err(ReleaseError::NotCreator);
        }
        self.signature = hex::encode(creator.sign(&self.body.signed_bytes()).to_bytes());
        Ok(())
    }

    pub fn package(&self, platform: &str) -> Option<&Package> {
        self.body.packages.iter().find(|p| p.platform == platform)
    }

    /// More recent than `build` (and therefore to install or to pass on).
    pub fn newer_than(&self, build: u64) -> bool {
        self.body.build > build
    }
}

/// Simple file name, without folder or relative path.
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_. ".contains(&b))
}

pub fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

// --- Creator key --------------------------------------------------------

/// Reads a creator private key (64 hexadecimal characters) and checks
/// that it matches the public key written in the software.
pub fn parse_creator_secret(text: &str) -> Result<Identity, ReleaseError> {
    let key = creator_key().ok_or(ReleaseError::NoCreator)?;
    let identity = identity_from_hex(text).ok_or(ReleaseError::NotCreator)?;
    (identity.public_key_hex() == key)
        .then_some(identity)
        .ok_or(ReleaseError::NotCreator)
}

fn identity_from_hex(text: &str) -> Option<Identity> {
    let bytes: [u8; 32] = hex::decode(text.trim()).ok()?.try_into().ok()?;
    Some(Identity::from_secret(&bytes))
}

/// Creator key stored in this PC's keychain, if present.
pub fn stored_creator(store: &dyn SecretStore) -> Option<Identity> {
    let text = store.get(SECRET_ENTRY).ok()??;
    parse_creator_secret(&text).ok()
}

pub fn store_creator(store: &dyn SecretStore, text: &str) -> Result<(), ReleaseError> {
    let identity = parse_creator_secret(text)?;
    store
        .set(SECRET_ENTRY, &hex::encode(identity.secret_bytes()))
        .map_err(|SecretError(_)| ReleaseError::Invalid("trousseau indisponible"))
}

pub fn forget_creator(store: &dyn SecretStore) -> Result<(), SecretError> {
    store.delete(SECRET_ENTRY)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body() -> ReleaseBody {
        ReleaseBody {
            build: 1_765_000_000,
            commit: "abc123".into(),
            published_at: 1,
            notes: String::new(),
            packages: vec![Package {
                platform: "linux-x86_64".into(),
                files: vec![ReleaseFile {
                    name: "veldrad".into(),
                    sha256: sha256_hex(b"x"),
                    size: 1,
                }],
            }],
        }
    }

    #[test]
    fn signed_by_a_publishing_key_only() {
        let signer = Identity::generate();
        let key = signer.public_key_hex();
        let release = body().sign(&signer).unwrap();
        assert!(release.verify_with(&[&key]).is_ok());
        let other = body().sign(&Identity::generate()).unwrap();
        assert_eq!(other.verify_with(&[&key]), Err(ReleaseError::Signature));
        let mut changed = release.clone();
        changed.body.build += 1;
        assert_eq!(changed.verify_with(&[&key]), Err(ReleaseError::Signature));
        // The old signature alone (`signature` field) is no longer enough.
        let mut legacy = release.clone();
        legacy.signature = legacy.signatures[0].sig.clone();
        legacy.signatures.clear();
        assert_eq!(legacy.verify_with(&[&key]), Err(ReleaseError::Signature));
    }

    #[test]
    fn old_versions_still_read_the_listing() {
        // Format from before: { body, signature } without `signatures`.
        #[derive(Deserialize)]
        struct Old {
            body: ReleaseBody,
            signature: String,
        }
        let mut r = body().sign(&Identity::generate()).unwrap();
        r.signature = "ab".repeat(64);
        let old: Old = serde_json::from_slice(&serde_json::to_vec(&r).unwrap()).unwrap();
        assert_eq!(old.body, r.body);
        assert_eq!(old.signature, r.signature);
        let back: Release = serde_json::from_str(r#"{"body":{"build":1,"commit":"a","published_at":1,"notes":"","packages":[]},"signature":"x"}"#).unwrap();
        assert!(back.signatures.is_empty());
    }

    /// Listing signed by `outils/github/signer-maj.mjs` (Node) with a test
    /// key: the signed bytes must be identical on both sides.
    #[test]
    fn github_script_signature() {
        let raw = include_str!("../tests/maj-signee-test.json");
        let r: Release = serde_json::from_str(raw).unwrap();
        let key = r.signatures[0].key.clone();
        assert!(r.verify_with(&[&key]).is_ok());
    }

    #[test]
    fn publishing_keys_read_line_by_line() {
        let a = "a".repeat(64);
        let text = format!("# commentaire\n{a}  # clé GitHub\n\ncourte\n");
        assert_eq!(parse_keys(&text), [a.as_str()]);
        assert!(parse_keys("").is_empty());
    }

    #[test]
    fn refuses_dangerous_names() {
        let mut b = body();
        b.packages[0].files[0].name = "../../.bashrc".into();
        assert!(b.sign(&Identity::generate()).is_err());
        assert!(safe_name("Veldra Mesh.exe"));
        assert!(!safe_name("a/b"));
    }

    #[test]
    fn most_recent_only() {
        let r = body().sign(&Identity::generate()).unwrap();
        assert!(r.newer_than(1));
        assert!(!r.newer_than(r.body.build));
    }
}
