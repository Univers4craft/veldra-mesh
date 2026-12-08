//! Mises à jour du logiciel : chaque version est compilée et signée (Ed25519)
//! sur GitHub, après validation manuelle du créateur ; la fiche de version
//! signée circule ensuite par GitHub ou de pair à pair, et chacun vérifie
//! avant d'installer.
//!
//! - Les clés publiques de publication sont écrites dans le code
//!   (`signature-maj.pub`, une par ligne). Leurs clés privées n'existent que
//!   dans un secret GitHub : aucun PC ne peut publier une version.
//! - La clé du créateur (`createur.pub`) ne sert plus aux mises à jour que
//!   pour la transition : les versions d'avant ne connaissent qu'elle et
//!   lisent le champ `signature` ; les nouvelles l'ignorent.
//! - Chaque fichier est désigné par son empreinte SHA-256, inscrite dans la
//!   fiche signée : un pair ne peut pas glisser un autre contenu.
//! - Une version n'est acceptée que si elle est plus récente (numéro de
//!   compilation) : impossible de faire revenir quelqu'un en arrière.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::identity::{verify_hex, Identity};
use crate::secrets::{SecretError, SecretStore};

/// Clé publique du créateur, en hexadécimal (lettres « Un mot au créateur »,
/// et signature de transition pour les anciennes versions).
const CREATOR_FILE: &str = include_str!("../createur.pub");
/// Clés publiques de publication des mises à jour, une par ligne (`#` :
/// commentaire). Aucune : mises à jour coupées.
const RELEASE_KEYS_FILE: &str = include_str!("../signature-maj.pub");
/// Version publiée affichée (« 0.3.2 »), voir `build.rs`.
pub const VERSION: &str = env!("VELDRA_VERSION");
/// Version du serveur (« 1.4.0 », étiquettes `serveur-vX.Y.Z`), vide tant
/// qu'aucune version du serveur n'a été publiée. Le serveur (relais Docker,
/// NAS ou Linux) a ses propres versions, publiées sans toucher à
/// l'application ; il prend aussi les versions de l'application.
pub const SERVEUR_VERSION: &str = env!("VELDRA_SERVEUR_VERSION");
/// Numéro de cette compilation (date du commit), 0 sans git.
pub const BUILD: &str = env!("VELDRA_BUILD");
pub const COMMIT: &str = env!("VELDRA_COMMIT");
/// Titre du dernier commit : ce que la version apporte.
pub const NOTES: &str = env!("VELDRA_NOTES");

pub const MAX_FILES: usize = 8;
pub const MAX_FILE_BYTES: u64 = 300 * 1024 * 1024;
/// Taille des « Nouveautés » d'une version, en octets.
pub const MAX_NOTES: usize = 2000;
const SECRET_ENTRY: &str = "createur";

pub fn creator_key() -> Option<&'static str> {
    let key = CREATOR_FILE.trim();
    (key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())).then_some(key)
}

/// Clés qui peuvent signer une mise à jour.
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

/// Plateforme de cette compilation (« linux-x86_64 », « windows-x86_64 »…).
pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseFile {
    /// Nom dans le dossier d'installation (« veldrad », « veldra.exe »…).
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
    /// Signature par l'ancienne clé du créateur, lue seulement par les
    /// versions d'avant la signature sur GitHub (vide sinon).
    #[serde(default)]
    pub signature: String,
    /// Signatures par les clés de publication (`signature-maj.pub`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signatures: Vec<KeySignature>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeySignature {
    /// Clé publique, en hexadécimal.
    pub cle: String,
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
    /// Octets signés : la fiche en JSON compact, champs dans l'ordre de la
    /// structure (le script de signature de GitHub, `outils/github/signer-maj.mjs`,
    /// produit exactement les mêmes).
    pub fn signed_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("une fiche de version se sérialise toujours")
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

    /// Signe avec une clé de publication (tests ; en vrai, c'est GitHub qui signe).
    pub fn sign(self, key: &Identity) -> Result<Release, ReleaseError> {
        self.validate()?;
        let sig = hex::encode(key.sign(&self.signed_bytes()).to_bytes());
        Ok(Release {
            body: self,
            signature: String::new(),
            signatures: vec![KeySignature {
                cle: key.public_key_hex(),
                sig,
            }],
        })
    }
}

impl Release {
    /// Vérifie la forme et la signature d'une clé de publication. À appeler
    /// sur toute fiche reçue, de GitHub comme d'un pair.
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
                keys.iter().any(|k| k.eq_ignore_ascii_case(&s.cle))
                    && verify_hex(&s.cle, &bytes, &s.sig)
            })
            .then_some(())
            .ok_or(ReleaseError::Signature)
    }

    /// Transition : ajoute la signature de l'ancienne clé du créateur, pour
    /// que les versions d'avant acceptent cette fiche. Refusé si la fiche
    /// n'est pas déjà signée par GitHub : le PC du créateur ne peut que
    /// relayer une version validée, jamais en fabriquer une.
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

    /// Plus récente que `build` (et donc à installer ou à transmettre).
    pub fn newer_than(&self, build: u64) -> bool {
        self.body.build > build
    }
}

/// Nom de fichier simple, sans dossier ni chemin relatif.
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

// --- Clé du créateur -----------------------------------------------------

/// Lit une clé privée de créateur (64 caractères hexadécimaux) et vérifie
/// qu'elle correspond bien à la clé publique écrite dans le logiciel.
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

/// Clé du créateur rangée dans le trousseau de ce PC, si elle y est.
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
    fn signee_par_une_cle_de_publication_seulement() {
        let signer = Identity::generate();
        let key = signer.public_key_hex();
        let release = body().sign(&signer).unwrap();
        assert!(release.verify_with(&[&key]).is_ok());
        let other = body().sign(&Identity::generate()).unwrap();
        assert_eq!(other.verify_with(&[&key]), Err(ReleaseError::Signature));
        let mut changed = release.clone();
        changed.body.build += 1;
        assert_eq!(changed.verify_with(&[&key]), Err(ReleaseError::Signature));
        // L'ancienne signature seule (champ `signature`) ne suffit plus.
        let mut legacy = release.clone();
        legacy.signature = legacy.signatures[0].sig.clone();
        legacy.signatures.clear();
        assert_eq!(legacy.verify_with(&[&key]), Err(ReleaseError::Signature));
    }

    #[test]
    fn anciennes_versions_lisent_toujours_la_fiche() {
        // Format d'avant : { body, signature } sans `signatures`.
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

    /// Fiche signée par `outils/github/signer-maj.mjs` (Node) avec une clé
    /// de test : les octets signés doivent être identiques des deux côtés.
    #[test]
    fn signature_du_script_github() {
        let raw = include_str!("../tests/maj-signee-test.json");
        let r: Release = serde_json::from_str(raw).unwrap();
        let key = r.signatures[0].cle.clone();
        assert!(r.verify_with(&[&key]).is_ok());
    }

    #[test]
    fn cles_de_publication_lues_ligne_par_ligne() {
        let a = "a".repeat(64);
        let text = format!("# commentaire\n{a}  # clé GitHub\n\ncourte\n");
        assert_eq!(parse_keys(&text), [a.as_str()]);
        assert!(parse_keys("").is_empty());
    }

    #[test]
    fn refuse_les_noms_dangereux() {
        let mut b = body();
        b.packages[0].files[0].name = "../../.bashrc".into();
        assert!(b.sign(&Identity::generate()).is_err());
        assert!(safe_name("Veldra Mesh.exe"));
        assert!(!safe_name("a/b"));
    }

    #[test]
    fn plus_recente_seulement() {
        let r = body().sign(&Identity::generate()).unwrap();
        assert!(r.newer_than(1));
        assert!(!r.newer_than(r.body.build));
    }
}
