//! State shared between commands: profiles, session, keychain and link
//! with the service.

use std::sync::{Arc, Mutex};

use veldra_core::secrets::{Remembered, SecretStore};
use veldra_core::{paths, NetworkRegistry, ProfileStore, PseudoRegistry, Session};

use crate::service::ServiceLink;
use veldra_core::keychain::Keychain;

pub struct AppState {
    pub store: Arc<ProfileStore>,
    pub registry: Arc<dyn PseudoRegistry>,
    pub secrets: Arc<dyn SecretStore>,
    pub remembered: Arc<Remembered>,
    pub session: Mutex<Option<Session>>,
    pub service: ServiceLink,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            store: Arc::new(ProfileStore::new(paths::profiles_dir())),
            // Reservation of usernames on the network, via the service.
            registry: Arc::new(NetworkRegistry),
            secrets: Arc::new(Keychain),
            remembered: Arc::new(Remembered::new(paths::remembered_file())),
            session: Mutex::new(None),
            service: ServiceLink::new(),
        }
    }
}
