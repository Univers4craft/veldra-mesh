//! Veldra core: everything that does not depend on the graphical interface.
//!
//! This crate is testable without a window or network. The background service and
//! the graphical client build on it.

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
