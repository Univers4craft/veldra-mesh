//! État d'ensemble du moteur pour l'interface : écoute des pairs, place
//! sur le disque, file d'attente et place prise par le moteur lui-même.

use serde::Serialize;
use veldra_core::settings::Settings;

use super::supervisor::Limits;
use super::{disk, Engine};

#[derive(Debug, Serialize)]
pub struct Health {
    /// Le port des torrents est ouvert sur ce PC (pas pris par un autre logiciel).
    pub listening: bool,
    pub port: u16,
    pub free_bytes: Option<u64>,
    pub reserve_bytes: u64,
    /// Moins que la réserve : de nouveaux téléchargements attendront.
    pub disk_low: bool,
    pub max_active: u8,
    pub active: usize,
    pub queued: usize,
    pub waiting_disk: usize,
    /// Données reçues des téléchargements pas encore finis.
    pub partial_bytes: u64,
    /// État du moteur (liste, fichiers .torrent, reprise, DHT).
    pub engine_bytes: u64,
}

impl Engine {
    pub fn health(&self, settings: &Settings) -> Health {
        let limits = Limits::from(settings);
        let items = self.list();
        let count = |state: &str| items.iter().filter(|t| t.state == state).count();
        Health {
            listening: self.is_listening(),
            port: crate::vpn::natpmp::torrent_port(&settings.network),
            free_bytes: limits.free_bytes,
            reserve_bytes: limits.reserve_bytes,
            disk_low: limits.free_bytes.is_some_and(|f| f < limits.reserve_bytes),
            max_active: u8::try_from(crate::ressources::max_active(settings)).unwrap_or(u8::MAX),
            active: count("actif") + count("demarrage") + count("metadonnees"),
            queued: count("file"),
            waiting_disk: count("disque"),
            partial_bytes: items
                .iter()
                .filter(|t| t.state != "termine")
                .map(|t| t.downloaded_bytes)
                .sum(),
            engine_bytes: disk::dir_size(self.torrents_dir()),
        }
    }
}
