//! Backup of the profile: the account moves from one PC to another.
use veldra_core::backup::{self, Contents};
use veldra_core::vault::KdfParams;
use veldra_core::{OfflineRegistry, ProfileError, ProfileStore};

const FAST: KdfParams = KdfParams {
    memory_kib: 64,
    iterations: 1,
    parallelism: 1,
};

fn store(dir: &tempfile::TempDir) -> ProfileStore {
    ProfileStore::new(dir.path().join("profiles")).with_kdf(FAST)
}

#[test]
fn account_moves_to_another_pc() {
    let (old_pc, new_pc) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let session = store(&old_pc)
        .register("Alice", "motdepasse-solide", &OfflineRegistry)
        .unwrap();
    let key = session.identity.public_key_hex();

    assert!(matches!(
        store(&old_pc).export(&key, "mauvais-mot-de-passe"),
        Err(ProfileError::WrongPassword)
    ));
    let contents = Contents {
        profile: Some(store(&old_pc).export(&key, "motdepasse-solide").unwrap()),
        ..Contents::default()
    };
    let raw = backup::seal(&contents, "sauvegarde-secrete", FAST).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("Alice"));

    let back = backup::open(&raw, "sauvegarde-secrete").unwrap();
    let profile = back.profile.unwrap();
    assert_eq!(profile.pseudo(), "Alice");
    let summary = store(&new_pc).import(&profile).unwrap();
    assert_eq!(summary.fingerprint, session.identity.fingerprint());
    // Same password, same key, on the new PC.
    let again = store(&new_pc).login("alice", "motdepasse-solide").unwrap();
    assert_eq!(again.identity.public_key_hex(), key);
    // Restoring twice replaces the account, with no duplicate.
    store(&new_pc).import(&profile).unwrap();
    assert_eq!(store(&new_pc).list().unwrap().len(), 1);
}

#[test]
fn another_account_with_same_pseudo_blocked() {
    let (old_pc, new_pc) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let session = store(&old_pc)
        .register("Alice", "motdepasse-solide", &OfflineRegistry)
        .unwrap();
    store(&new_pc)
        .register("alice", "autre-motdepasse", &OfflineRegistry)
        .unwrap();
    let profile = store(&old_pc)
        .export(&session.identity.public_key_hex(), "motdepasse-solide")
        .unwrap();
    assert!(matches!(
        store(&new_pc).import(&profile),
        Err(ProfileError::PseudoTaken)
    ));
}
