//! Veille des disques d'un relais (Réglages › Serveur), pour un NAS ou un
//! petit serveur dont les disques devraient pouvoir s'endormir.
//!
//! Activée, elle découpe le temps en « séances » et en « repos » :
//! - pendant une séance (quelques minutes toutes les N heures, et au
//!   démarrage), le relais fait tout son travail sur le disque : relevé des
//!   fiches des pairs, sources, enrichissement, courrier relayé, vidage du
//!   journal du catalogue, mises à jour ;
//! - pendant le repos, ces travaux attendent (`pause`, `pause_blocking`), le
//!   courrier reçu est refusé poliment (l'expéditeur le garde et réessaie),
//!   et, si l'utilisateur l'a choisi, les torrents sont en pause.
//!
//! Le DHT, les recherches, le Maillage et la lecture des fiches pour les
//! autres continuent depuis la mémoire. Un téléchargement d'un fichier
//! partagé réveille forcément le disque : d'où le choix « continuer à
//! partager entre deux séances ».
//!
//! Hors relais (application de bureau), la veille n'existe pas : `resting`
//! est toujours faux.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::Notify;
use veldra_core::disk_sleep::DiskSleep;

/// Durée minimale d'une séance : le temps que chaque travail en attente
/// se réveille et commence.
const MIN_SESSION: Duration = Duration::from_secs(3 * 60);
/// Une séance ne dure jamais plus : le reste attendra la suivante.
const MAX_SESSION: Duration = Duration::from_secs(30 * 60);
/// Première séance : le démarrage lui-même (ouverture du catalogue, index…).
const STARTUP_SESSION: Duration = Duration::from_secs(5 * 60);
const POLL: Duration = Duration::from_secs(5);

static ACTIVE: AtomicBool = AtomicBool::new(false);
static EVERY_HOURS: AtomicU8 = AtomicU8::new(3);
static SEED_BETWEEN: AtomicBool = AtomicBool::new(true);
static WORKING: AtomicBool = AtomicBool::new(true);
static NOW_ASKED: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicUsize = AtomicUsize::new(0);
static NEXT_AT: AtomicU64 = AtomicU64::new(0);
static LAST_AT: AtomicU64 = AtomicU64::new(0);
static LAST_SECS: AtomicU64 = AtomicU64::new(0);
static LAST_LISTINGS: AtomicU64 = AtomicU64::new(0);

/// Réveil des travaux en attente quand une séance commence.
struct Signal {
    generation: Mutex<u64>,
    cv: Condvar,
    notify: Notify,
}

fn signal() -> &'static Signal {
    static S: OnceLock<Signal> = OnceLock::new();
    S.get_or_init(|| Signal {
        generation: Mutex::new(0),
        cv: Condvar::new(),
        notify: Notify::new(),
    })
}

fn changed() {
    let s = signal();
    if let Ok(mut g) = s.generation.lock() {
        *g += 1;
    }
    s.cv.notify_all();
    s.notify.notify_waiters();
}

/// Lit le réglage au démarrage (le relais redémarre quand on l'applique).
pub fn configure(v: &DiskSleep) {
    let on = v.active && crate::relay::active();
    ACTIVE.store(on, Ordering::SeqCst);
    EVERY_HOURS.store(v.every_hours.max(1), Ordering::SeqCst);
    SEED_BETWEEN.store(v.seed_between, Ordering::SeqCst);
}

/// Vrai pendant le repos : rien ne doit écrire sur le disque.
pub fn resting() -> bool {
    ACTIVE.load(Ordering::SeqCst) && !WORKING.load(Ordering::SeqCst)
}

/// Vrai pendant le repos quand le partage doit aussi s'arrêter.
pub fn seed_paused() -> bool {
    resting() && !SEED_BETWEEN.load(Ordering::SeqCst)
}

/// Demande une séance tout de suite (bouton de l'application).
pub fn run_now() -> bool {
    if !ACTIVE.load(Ordering::SeqCst) {
        return false;
    }
    // Déjà en séance : rien à faire.
    if !WORKING.load(Ordering::SeqCst) {
        NOW_ASKED.store(true, Ordering::SeqCst);
        changed();
    }
    true
}

/// Travail en cours : la séance attend qu'il finisse (dans la limite de
/// `MAX_SESSION`).
pub struct Busy(());

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn busy() -> Busy {
    BUSY.fetch_add(1, Ordering::SeqCst);
    Busy(())
}

/// Remplace `tokio::time::sleep(d)` dans les travaux périodiques : attend
/// `d` (ou le début d'une séance), puis, au repos, la prochaine séance.
pub async fn pause(d: Duration) {
    let s = signal();
    tokio::select! {
        () = tokio::time::sleep(d) => {}
        () = s.notify.notified(), if resting() => {}
    }
    wait_session().await;
}

/// Attend la fin du repos (rend aussitôt hors veille).
pub async fn wait_session() {
    let s = signal();
    loop {
        let notified = s.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if !resting() {
            return;
        }
        notified.await;
    }
}

/// Comme `pause`, pour un fil ordinaire.
pub fn pause_blocking(d: Duration) {
    let s = signal();
    let Ok(g) = s.generation.lock() else {
        std::thread::sleep(d);
        return;
    };
    let start = *g;
    let Ok((g, _)) =
        s.cv.wait_timeout_while(g, d, |gen| *gen == start || resting())
    else {
        return;
    };
    drop(s.cv.wait_while(g, |_| resting()));
}

/// État montré dans Réglages › Serveur.
#[derive(Debug, Clone, Serialize)]
pub struct State {
    pub working: bool,
    pub next_at: u64,
    pub last_at: u64,
    pub last_secs: u64,
    #[serde(rename = "last_fiches")]
    pub last_listings: u64,
}

pub fn state() -> Option<State> {
    ACTIVE.load(Ordering::SeqCst).then(|| State {
        working: WORKING.load(Ordering::SeqCst),
        next_at: NEXT_AT.load(Ordering::SeqCst),
        last_at: LAST_AT.load(Ordering::SeqCst),
        last_secs: LAST_SECS.load(Ordering::SeqCst),
        last_listings: LAST_LISTINGS.load(Ordering::SeqCst),
    })
}

/// Ce que la veille demande au reste du service.
pub struct Hooks {
    /// Nombre de fiches du catalogue (pour « N nouvelles fiches »).
    pub count: Box<dyn Fn() -> u64 + Send>,
    /// Fin de séance : vider le journal du catalogue sur le disque.
    pub flush: Box<dyn Fn() + Send>,
    pub engine: crate::torrent::Engine,
}

/// Lance le métronome des séances (rien hors veille).
pub fn start(hooks: Hooks) {
    if !ACTIVE.load(Ordering::SeqCst) {
        WORKING.store(false, Ordering::SeqCst);
        return;
    }
    let _ = std::thread::Builder::new()
        .name("veille-disques".into())
        .spawn(move || run(hooks));
}

fn run(hooks: Hooks) {
    let mut paused: Vec<String> = Vec::new();
    // Le démarrage compte comme une séance.
    let mut started = Instant::now();
    let mut started_at = now();
    let mut before = (hooks.count)();
    let mut min = STARTUP_SESSION;
    loop {
        // Fin de séance : minimum écoulé, travaux finis (ou trop longs).
        while started.elapsed() < min
            || (BUSY.load(Ordering::SeqCst) > 0 && started.elapsed() < MAX_SESSION)
        {
            std::thread::sleep(POLL);
        }
        (hooks.flush)();
        if !SEED_BETWEEN.load(Ordering::SeqCst) {
            paused = hooks.engine.disk_sleep_pause();
        }
        LAST_AT.store(started_at, Ordering::SeqCst);
        LAST_SECS.store(started.elapsed().as_secs(), Ordering::SeqCst);
        LAST_LISTINGS.store((hooks.count)().saturating_sub(before), Ordering::SeqCst);
        let every = Duration::from_secs(u64::from(EVERY_HOURS.load(Ordering::SeqCst)) * 3600);
        NEXT_AT.store(now() + every.as_secs(), Ordering::SeqCst);
        WORKING.store(false, Ordering::SeqCst);
        changed();
        eprintln!(
            "veille des disques : repos jusqu'à la prochaine séance (dans {} h)",
            every.as_secs() / 3600
        );

        // Repos.
        let rest = Instant::now();
        while rest.elapsed() < every && !NOW_ASKED.swap(false, Ordering::SeqCst) {
            let s = signal();
            if let Ok(g) = s.generation.lock() {
                let left = every.saturating_sub(rest.elapsed());
                let _ = s.cv.wait_timeout(g, left.min(Duration::from_secs(60)));
            }
        }

        // Séance.
        started = Instant::now();
        started_at = now();
        before = (hooks.count)();
        min = MIN_SESSION;
        WORKING.store(true, Ordering::SeqCst);
        changed();
        hooks.engine.disk_sleep_resume(&paused);
        paused.clear();
        eprintln!("veille des disques : séance de travail");
    }
}

fn now() -> u64 {
    crate::import::text::now()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outside_relay_never_at_rest() {
        // Sans VELDRA_RELAIS, le réglage est ignoré.
        configure(&DiskSleep {
            active: true,
            ..DiskSleep::default()
        });
        WORKING.store(false, Ordering::SeqCst);
        assert!(!resting());
        assert!(!run_now());
        assert!(state().is_none());
    }

    #[test]
    fn busy_count() {
        let before = BUSY.load(Ordering::SeqCst);
        {
            let _b = busy();
            assert_eq!(BUSY.load(Ordering::SeqCst), before + 1);
        }
        assert_eq!(BUSY.load(Ordering::SeqCst), before);
    }
}
