//! Overall engine state for the UI: peer listening, disk space,
//! queue, and the space used by the engine itself.

use serde::Serialize;
use veldra_core::settings::Settings;

use super::supervisor::Limits;
use super::{disk, Engine};

#[derive(Debug, Serialize)]
pub struct Health {
    /// The torrent port is open on this PC (not taken by other software).
    pub listening: bool,
    pub port: u16,
    pub free_bytes: Option<u64>,
    pub reserve_bytes: u64,
    /// Less than the reserve: new downloads will wait.
    pub disk_low: bool,
    pub max_active: u8,
    pub active: usize,
    pub queued: usize,
    pub waiting_disk: usize,
    /// Data received by downloads that are not finished yet.
    pub partial_bytes: u64,
    /// Engine state (list, .torrent files, resume data, DHT).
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
            max_active: u8::try_from(crate::resources::max_active(settings)).unwrap_or(u8::MAX),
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
