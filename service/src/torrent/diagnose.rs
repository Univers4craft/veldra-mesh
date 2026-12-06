//! Disponibilité et problèmes d'un téléchargement, en codes stables que
//! l'interface traduit en messages clairs, chacun avec une action possible.
//!
//! Le DHT et les trackers peuvent annoncer des pairs qui n'enverront jamais
//! rien (partis, derrière un NAT, ou sans les morceaux voulus). On distingue
//! donc les pairs *vus*, les pairs *connectés* et les données *reçues et
//! vérifiées* (morceaux dont l'empreinte SHA-1 a été contrôlée).

use std::time::Duration;

use super::watch::Hold;

/// Délai avant de conclure qu'il n'y a personne : la recherche DHT et les
/// premières connexions prennent souvent une à deux minutes.
pub const GRACE: Duration = Duration::from_secs(5 * 60);
/// Sans aucune donnée vérifiée depuis ce délai, des pairs connectés ne
/// suffisent plus à dire que le téléchargement avance.
pub const STALL: Duration = Duration::from_secs(15 * 60);
/// Recherche des métadonnées d'un lien magnet jugée longue.
pub const METADATA: Duration = Duration::from_secs(10 * 60);
/// Des données vérifiées récentes : le téléchargement est réellement vivant.
pub const FRESH: Duration = Duration::from_secs(10 * 60);

/// Ce que l'on sait d'un téléchargement à un instant donné.
#[derive(Debug, Default, Clone)]
pub struct Facts<'a> {
    pub error: Option<&'a str>,
    pub hold: Option<Hold>,
    /// Lien magnet dont on attend encore les métadonnées, depuis…
    pub pending_for: Option<Duration>,
    /// Torrent actif depuis… (`None` : en pause ou en vérification).
    pub live_for: Option<Duration>,
    pub seen: u32,
    pub connected: u32,
    /// Temps écoulé depuis les dernières données vérifiées (ou depuis le
    /// début si rien n'est encore arrivé).
    pub unverified_for: Option<Duration>,
    /// Temps écoulé depuis les dernières données reçues et vérifiées ;
    /// `None` tant que rien n'est arrivé.
    pub received_for: Option<Duration>,
    pub private: bool,
    pub finished: bool,
    /// Le moteur écoute les connexions entrantes.
    pub listening: bool,
    /// Morceaux introuvables chez les sources web (fichiers modifiés sur le
    /// site depuis la création du torrent).
    pub web_stale: u32,
}

/// Disponibilité affichée : du plus sûr au moins sûr.
pub fn availability(f: &Facts) -> &'static str {
    if f.finished {
        "complet"
    } else if f.connected > 0 && f.received_for.is_some_and(|d| d < FRESH) {
        // Seulement si des morceaux sont réellement arrivés : au démarrage,
        // `unverified_for` est court sans que rien n'ait été reçu.
        "verifie"
    } else if f.connected > 0 {
        "connectes"
    } else if f.seen > 0 {
        "vus"
    } else {
        "aucun"
    }
}

/// Le problème le plus utile à montrer, s'il y en a un.
pub fn problem(f: &Facts) -> Option<&'static str> {
    if let Some(e) = f.error {
        return Some(classify_error(e));
    }
    match f.hold {
        Some(Hold::Disque) => return Some("espace_disque"),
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

/// Range un message d'erreur du moteur ou du système dans une famille.
/// Les numéros d'erreur couvrent Linux (28, 13, 30) et Windows (112, 39, 5).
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

/// Peut-on retenter tout seul ? Le disque plein est géré à part (reprise
/// quand la place revient) ; un fichier .torrent absent ne reviendra pas.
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
    fn erreurs_systeme_reconnues() {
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
        // « os error 5 » ne doit pas attraper « os error 52 ».
        assert_eq!(classify_error("x (os error 52)"), "erreur");
    }

    #[test]
    fn rien_avant_le_delai_de_grace() {
        assert_eq!(problem(&live(2)), None);
        assert_eq!(problem(&live(6)), Some("aucun_pair"));
    }

    #[test]
    fn pairs_vus_mais_injoignables() {
        let mut f = live(6);
        f.seen = 4;
        assert_eq!(problem(&f), Some("pairs_injoignables"));
        f.listening = false;
        assert_eq!(problem(&f), Some("port_ferme"));
        f.private = true;
        assert_eq!(problem(&f), Some("torrent_prive"));
    }

    #[test]
    fn pairs_connectes_sans_donnees_verifiees() {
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

    /// Au démarrage, rien n'est encore reçu : ni « données vérifiées » avec
    /// zéro pair, ni avec des pairs connectés qui n'ont rien envoyé.
    #[test]
    fn rien_recu_au_demarrage_n_est_pas_verifie() {
        let f = live(1);
        assert_eq!(availability(&f), "aucun");
        let mut f = live(1);
        f.seen = 5;
        assert_eq!(availability(&f), "vus");
        f.connected = 2;
        assert_eq!(availability(&f), "connectes");
        // Données reçues il y a peu, mais plus aucun pair connecté.
        let mut f = live(30);
        f.seen = 1;
        f.received_for = Some(MIN);
        assert_eq!(availability(&f), "vus");
    }

    #[test]
    fn attente_et_metadonnees() {
        let f = Facts {
            hold: Some(Hold::Disque),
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
        assert_eq!(problem(&f), None, "en cours depuis les sources web");
        let mut f = live(1);
        f.web_stale = 2;
        assert_eq!(problem(&f), Some("source_web_perimee"));
    }

    #[test]
    fn termine_sans_probleme() {
        let mut f = live(60);
        f.finished = true;
        assert_eq!(problem(&f), None);
        assert_eq!(availability(&f), "complet");
    }
}
