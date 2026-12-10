//! Speed schedule (Settings > Downloads): every minute, the
//! engine picks up the limits in force at the PC's local time. The
//! torrents are neither stopped nor restarted: only the limits change.
//!
//! On a relay (server), the schedule is ignored: the application only
//! sets the upload limit there, always applied as is.

use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

use chrono::{Datelike, Local, Timelike};
use veldra_core::settings::Settings;
use veldra_core::speed_schedule::ActiveLimits;

use super::Engine;

/// Limits in force now, local time.
pub fn limits_now(settings: &Settings) -> ActiveLimits {
    if crate::relay::active() {
        return ActiveLimits {
            download_limit_kib: settings.download_limit_kib,
            upload_limit_kib: settings.upload_limit_kib,
            scheduled: false,
        };
    }
    let now = Local::now();
    settings.limits_at(now.weekday().num_days_from_monday(), now.hour())
}

/// Re-evaluates the limit at the start of each minute.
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
