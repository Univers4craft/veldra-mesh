//! Cœur de Veldra : tout ce qui ne dépend pas de l'interface graphique.
//!
//! Ce crate est testable sans fenêtre ni réseau. Le service d'arrière-plan et
//! le client graphique s'appuient dessus.

pub mod account;
pub mod attachment;
pub mod backup;
pub mod catalogue_sql;
pub mod complement;
pub mod creator_mail;
pub mod disk_sleep;
pub mod fsutil;
pub mod genres;
pub mod identity;
pub mod interface;
pub mod key_work;
#[cfg(feature = "keychain")]
pub mod keychain;
pub mod listing;
pub mod local_api;
pub mod messaging;
pub mod network;
pub mod paths;
pub mod process;
pub mod profile;
pub mod proposal;
pub mod pseudo;
pub mod registry;
pub mod relay_settings;
pub mod release;
pub mod review;
pub mod seal;
pub mod secrets;
pub mod server_key;
pub mod settings;
pub mod shop;
pub mod sources;
pub mod speed_schedule;
pub mod vault;
pub mod web_account;
pub mod wish;
pub mod work;

pub use identity::Identity;
pub use profile::{ProfileError, ProfileStore, ProfileSummary, Session};
pub use registry::{Claim, NetworkRegistry, OfflineRegistry, PseudoRegistry};
