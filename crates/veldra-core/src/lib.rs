//! Cœur de Veldra : tout ce qui ne dépend pas de l'interface graphique.
//!
//! Ce crate est testable sans fenêtre ni réseau. Le service d'arrière-plan et
//! le client graphique s'appuient dessus.

pub mod account;
pub mod attachment;
pub mod backup;
pub mod boutique;
pub mod catalogue_sql;
pub mod cle_serveur;
pub mod complement;
pub mod compte_web;
pub mod creator_mail;
pub mod fiche;
pub mod fsutil;
pub mod genres;
pub mod identity;
pub mod interface;
pub mod key_work;
#[cfg(feature = "keychain")]
pub mod keychain;
pub mod local_api;
pub mod messaging;
pub mod network;
pub mod paths;
pub mod process;
pub mod profile;
pub mod proposal;
pub mod pseudo;
pub mod registry;
pub mod relais_reglages;
pub mod release;
pub mod review;
pub mod seal;
pub mod secrets;
pub mod settings;
pub mod sources;
pub mod speed_schedule;
pub mod vault;
pub mod veille;
pub mod wish;
pub mod work;

pub use identity::Identity;
pub use profile::{ProfileError, ProfileStore, ProfileSummary, Session};
pub use registry::{Claim, NetworkRegistry, OfflineRegistry, PseudoRegistry};
