//! Planning de vitesse (Réglages > Téléchargements) : chaque minute, le
//! moteur reprend les limites en vigueur à l'heure locale du PC. Les
//! torrents ne sont ni arrêtés ni relancés : seules les limites changent.
//!
//! Sur un relais (serveur), le planning est ignoré : l'application n'y
//! règle que la limite d'envoi, toujours appliquée telle quelle.

use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

use chrono::{Datelike, Local, Timelike};
use veldra_core::settings::Settings;
use veldra_core::speed_schedule::ActiveLimits;

use super::Engine;

/// Limites en vigueur maintenant, heure locale.
pub fn limits_now(settings: &Settings) -> ActiveLimits {
    if crate::relais::active() {
        return ActiveLimits {
            download_limit_kib: settings.download_limit_kib,
            upload_limit_kib: settings.upload_limit_kib,
            scheduled: false,
        };
    }
    let now = Local::now();
    settings.limits_at(now.weekday().num_days_from_monday(), now.hour())
}

/// Réévalue la limite au début de chaque minute.
pub fn start(engine: Engine, settings: Arc<RwLock<Settings>>) {
    let _ = thread::Builder::new()
        .name("planning-vitesse".into())
        .spawn(move || loop {
            let wait = 60 - u64::from(Local::now().second().min(59));
            thread::sleep(Duration::from_secs(wait));
            if let Ok(s) = settings.read() {
                engine.apply(&s);
            }
        });
}
