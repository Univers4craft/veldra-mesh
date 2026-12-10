//! Availability and problems of a download, as stable codes that
//! the interface translates into clear messages, each with a possible action.
//!
//! The DHT and trackers can announce peers that will never send
//! anything (gone, behind a NAT, or without the wanted pieces). We therefore
//! distinguish peers *seen*, peers *connected* and data *received and
//! verified* (pieces whose SHA-1 fingerprint was checked).

use std::time::Duration;

use super::watch::Hold;

/// Delay before concluding that nobody is there: the DHT search and the
/// first connections often take a minute or two.
pub const GRACE: Duration = Duration::from_secs(5 * 60);
/// Without any verified data since this delay, connected peers are no longer
/// enough to say that the download is progressing.
pub const STALL: Duration = Duration::from_secs(15 * 60);
/// Metadata search of a magnet link considered long.
pub const METADATA: Duration = Duration::from_secs(10 * 60);
/// Recent verified data: the download is really alive.
pub const FRESH: Duration = Duration::from_secs(10 * 60);

/// What is known about a download at a given moment.
#[derive(Debug, Default, Clone)]
pub struct Facts<'a> {
    pub error: Option<&'a str>,
    pub hold: Option<Hold>,
    /// Magnet link whose metadata we are still waiting for, since...
    pub pending_for: Option<Duration>,
    /// Torrent active since... (`None`: paused or being checked).
    pub live_for: Option<Duration>,
    pub seen: u32,
    pub connected: u32,
    /// Time elapsed since the last verified data (or since the
    /// start if nothing has arrived yet).
    pub unverified_for: Option<Duration>,
    /// Time elapsed since the last data received and verified;
    /// `None` as long as nothing has arrived.
    pub received_for: Option<Duration>,
    pub private: bool,
    pub finished: bool,
    /// The engine listens for incoming connections.
    pub listening: bool,
    /// Pieces not found at the web sources (files modified on the
    /// site since the torrent was created).
    pub web_stale: u32,
}

/// Availability shown: from most certain to least certain.
pub fn availability(f: &Facts) -> &'static str {
    if f.finished {
        "complet"
    } else if f.connected > 0 && f.received_for.is_some_and(|d| d < FRESH) {
        // Only if pieces really arrived: at startup,
        // `unverified_for` is short without anything having been received.
        "verifie"
    } else if f.connected > 0 {
        "connectes"
    } else if f.seen > 0 {
        "vus"
    } else {
        "aucun"
    }
}

/// The most useful problem to show, if there is one.
pub fn problem(f: &Facts) -> Option<&'static str> {
    if let Some(e) = f.error {
        return Some(classify_error(e));
    }
    match f.hold {
        Some(Hold::Disk) => return Some("espace_disque"),
        Some(Hold::File) | Some(Hold::Web) => return None,
        None => {}
    }
    if f.finished {
        return None;
    }
    if f.web_stale > 0 {
        return Some("source_web_perimee");
    }
    if f.pending_for.is_some_and(|d| d >= METADATA) {
        return Some("metadonnees_introuvables");
    }
    let live_for = f.live_for?;
    if live_for < GRACE {
        return None;
    }
    if f.connected == 0 {
        return Some(if f.private {
            "torrent_prive"
        } else if f.seen == 0 {
            "aucun_pair"
        } else if !f.listening {
            "port_ferme"
        } else {
            "pairs_injoignables"
        });
    }
    if live_for >= STALL && f.unverified_for.is_some_and(|d| d >= STALL) {
        return Some("pairs_sans_donnees");
    }
    None
}

/// Sorts an engine or system error message into a family.
/// The error numbers cover Linux (28, 13, 30) and Windows (112, 39, 5).
pub fn classify_error(error: &str) -> &'static str {
    let e = error.to_ascii_lowercase();
    let any = |needles: &[&str]| needles.iter().any(|n| e.contains(n));
    if any(&[
        "no space left",
        "os error 28",
        "os error 112",
        "os error 39",
        "not enough space",
        "disk full",
        "quota exceeded",
        "os error 122",
    ]) {
        "espace_disque"
    } else if any(&[
        "permission denied",
        "access is denied",
        "os error 13",
        "os error 5)",
        "read-only file system",
        "os error 30",
    ]) {
        "dossier_inaccessible"
    } else if any(&[
        "error fetching torrent",
        "error downloading torrent",
        "http",
        "dns error",
        "status code",
    ]) {
        "fichier_torrent_introuvable"
    } else if any(&["timed out", "timeout"]) {
        "delai_depasse"
    } else {
        "erreur"
    }
}

/// Can we retry by ourselves? A full disk is handled separately (resumed
/// when space comes back); a missing .torrent file will not come back.
pub fn retryable(code: &str) -> bool {
    !matches!(code, "espace_disque" | "fichier_torrent_introuvable")
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Duration = Duration::from_secs(60);

    fn live(minutes: u64) -> Facts<'static> {
        Facts {
            live_for: Some(MIN * minutes as u32),
            unverified_for: Some(MIN * minutes as u32),
            listening: true,
            ..Facts::default()
        }
    }

    #[test]
    fn system_errors_recognized() {
        assert_eq!(
            classify_error("error writing: No space left on device (os error 28)"),
            "espace_disque"
        );
        assert_eq!(
            classify_error("There is not enough space on the disk. (os error 112)"),
            "espace_disque"
        );
        assert_eq!(
            classify_error("error opening \"/x\": Permission denied (os error 13)"),
            "dossier_inaccessible"
        );
        assert_eq!(
            classify_error("Access is denied. (os error 5)"),
            "dossier_inaccessible"
        );
        assert_eq!(
            classify_error("error fetching torrent: http status 404"),
            "fichier_torrent_introuvable"
        );
        assert_eq!(classify_error("bug: weird"), "erreur");
        // "os error 5" must not catch "os error 52".
        assert_eq!(classify_error("x (os error 52)"), "erreur");
    }

    #[test]
    fn nothing_before_the_grace_period() {
        assert_eq!(problem(&live(2)), None);
        assert_eq!(problem(&live(6)), Some("aucun_pair"));
    }

    #[test]
    fn peers_seen_but_unreachable() {
        let mut f = live(6);
        f.seen = 4;
        assert_eq!(problem(&f), Some("pairs_injoignables"));
        f.listening = false;
        assert_eq!(problem(&f), Some("port_ferme"));
        f.private = true;
        assert_eq!(problem(&f), Some("torrent_prive"));
    }

    #[test]
    fn connected_peers_without_verified_data() {
        let mut f = live(20);
        f.seen = 3;
        f.connected = 2;
        assert_eq!(availability(&f), "connectes");
        assert_eq!(problem(&f), Some("pairs_sans_donnees"));
        f.unverified_for = Some(MIN);
        f.received_for = Some(MIN);
        assert_eq!(availability(&f), "verifie");
        assert_eq!(problem(&f), None);
    }

    /// At startup, nothing has been received yet: neither "verified data" with
    /// zero peers, nor with connected peers that have sent nothing.
    #[test]
    fn nothing_received_at_startup_is_not_verified() {
        let f = live(1);
        assert_eq!(availability(&f), "aucun");
        let mut f = live(1);
        f.seen = 5;
        assert_eq!(availability(&f), "vus");
        f.connected = 2;
        assert_eq!(availability(&f), "connectes");
        // Data received a short while ago, but no connected peer anymore.
        let mut f = live(30);
        f.seen = 1;
        f.received_for = Some(MIN);
        assert_eq!(availability(&f), "vus");
    }

    #[test]
    fn waiting_and_metadata() {
        let f = Facts {
            hold: Some(Hold::Disk),
            ..Facts::default()
        };
        assert_eq!(problem(&f), Some("espace_disque"));
        let f = Facts {
            pending_for: Some(MIN * 11),
            ..Facts::default()
        };
        assert_eq!(problem(&f), Some("metadonnees_introuvables"));
        assert_eq!(availability(&f), "aucun");
        let f = Facts {
            hold: Some(Hold::Web),
            ..Facts::default()
        };
        assert_eq!(problem(&f), None, "in progress from the web sources");
        let mut f = live(1);
        f.web_stale = 2;
        assert_eq!(problem(&f), Some("source_web_perimee"));
    }

    #[test]
    fn finishes_without_problem() {
        let mut f = live(60);
        f.finished = true;
        assert_eq!(problem(&f), None);
        assert_eq!(availability(&f), "complet");
    }
}
