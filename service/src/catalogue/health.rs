//! Santé des torrents du catalogue : vivant ou mort, d'après le DHT.
//!
//! Chaque PC relève lui-même quelques torrents à la fois (voir
//! `crate::sante`) et partage ses relevés avec les autres Veldra. Un relevé
//! « vivant » venu d'un pair suffit à garder une fiche affichée ; un relevé
//! « mort » venu d'un pair ne cache jamais rien : il fait seulement passer
//! ce torrent en tête de nos propres relevés. Une fiche est cachée (pas
//! supprimée) quand le dernier relevé de ce PC n'a trouvé aucune source et
//! que personne ne l'a vue vivante depuis `GRACE` : soit après deux relevés
//! vides, soit `GRACE` après un seul. Elle réapparaît dès qu'on la revoit
//! vivante.
//!
//! Les fiches d'Archive.org (toujours servies par leurs serveurs) et celles
//! de l'utilisateur ne sont jamais cachées.

use rusqlite::{params, OptionalExtension};

use super::Catalogue;

/// Délai sans aucune source vue avant de cacher une fiche : une heure, pour
/// que le catalogue ne montre pas longtemps des torrents vides (elle revient
/// dès qu'une source réapparaît).
pub const GRACE: u64 = 3600;
/// Relevés de ce PC sans aucune source avant de cacher (un relevé DHT peut
/// rater les pairs une fois).
const MISSES: u32 = 2;
/// Vivant vu il y a moins de ça (par nous ou un pair) : pas besoin de relever.
pub const FRESH: u64 = 24 * 3600;
/// Nombre de sources annoncé par un pair au-delà duquel on le ramène (un
/// pair malveillant ne fait pas afficher « 4 milliards de sources »).
const MAX_REPORTED: u32 = 10_000;
/// Après un premier relevé vide, on revérifie au bout d'une heure.
const CONFIRM_AFTER: u64 = 3600;
/// Une fiche cachée est relevée de nouveau deux fois par jour.
const RECHECK_HIDDEN: u64 = 12 * 3600;

/// Relevé partagé avec les autres Veldra.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Observation {
    /// Empreinte du torrent (40 caractères hexadécimaux, minuscules).
    pub h: String,
    /// Sources vues sur le DHT.
    pub n: u32,
    /// Date du relevé (secondes).
    pub t: u64,
}

/// Santé d'un torrent telle que la fiche l'affiche.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FicheHealth {
    /// Sources vues sur le DHT au dernier relevé, le nôtre ou celui d'un
    /// pair s'il est plus récent.
    pub peers: u32,
    /// Date du dernier relevé (0 : jamais relevé, seulement signalé).
    pub checked_at: u64,
    /// Dernière fois qu'on l'a vu vivant (ce PC ou un pair), 0 si jamais.
    pub alive_at: u64,
    /// `peers` et `checked_at` viennent du relevé d'un autre Veldra.
    pub by_peer: bool,
}

impl Catalogue {
    /// Dernier relevé connu du torrent d'une fiche, s'il y en a un.
    pub fn health_of(&self, id: &str) -> Option<FicheHealth> {
        self.db
            .query_row(
                "SELECT t.peers, t.checked_at, t.alive_at, t.reported_peers, t.reported_at
                 FROM fiche_hashes h
                 JOIN torrent_health t ON t.hash = h.hash
                 WHERE h.id = ?1
                 ORDER BY max(t.checked_at, t.reported_at) DESC LIMIT 1",
                [id],
                |r| {
                    let peers: u32 = r.get(0)?;
                    let checked_at = r.get::<_, i64>(1)?.max(0) as u64;
                    let reported: u32 = r.get(3)?;
                    let reported_at = r.get::<_, i64>(4)?.max(0) as u64;
                    // Fiche d'un autre partageur : ce PC ne la relève pas
                    // tant qu'un pair l'a vue vivante récemment (`FRESH`).
                    // On montre alors le nombre de sources de ce pair.
                    // Un pair peut annoncer n'importe quel nombre : notre
                    // propre relevé passe toujours avant, sauf s'il date de
                    // plus de `FRESH` par rapport à celui du pair.
                    let by_peer = reported > 0
                        && reported_at > checked_at
                        && (checked_at == 0 || reported_at > checked_at + FRESH);
                    let (peers, checked_at) = if by_peer {
                        (reported, reported_at)
                    } else {
                        (peers, checked_at)
                    };
                    Ok(FicheHealth {
                        peers,
                        checked_at,
                        alive_at: r.get::<_, i64>(2)?.max(0) as u64,
                        by_peer,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
            .filter(|h| h.checked_at > 0 || h.alive_at > 0)
    }

    pub(super) fn init_health(&self) -> rusqlite::Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS torrent_health (
                 hash TEXT PRIMARY KEY,
                 alive_at INTEGER NOT NULL DEFAULT 0,
                 checked_at INTEGER NOT NULL DEFAULT 0,
                 peers INTEGER NOT NULL DEFAULT 0,
                 misses INTEGER NOT NULL DEFAULT 0,
                 reported_dead_at INTEGER NOT NULL DEFAULT 0,
                 hidden INTEGER NOT NULL DEFAULT 0,
                 reported_peers INTEGER NOT NULL DEFAULT 0,
                 reported_at INTEGER NOT NULL DEFAULT 0
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS torrent_health_checked ON torrent_health(checked_at);
             CREATE INDEX IF NOT EXISTS torrent_health_hidden ON torrent_health(hidden);
             CREATE VIEW IF NOT EXISTS hidden_fiches AS
                 SELECT h.id FROM torrent_health t
                 JOIN fiche_hashes h ON h.hash = t.hash
                 JOIN fiches f ON f.id = h.id
                 WHERE t.hidden = 1 AND f.origin NOT IN ('archive', 'moi');",
        )?;
        // Bases créées avant le nombre de sources des pairs.
        let _ = self.db.execute(
            "ALTER TABLE torrent_health ADD COLUMN reported_peers INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = self.db.execute(
            "ALTER TABLE torrent_health ADD COLUMN reported_at INTEGER NOT NULL DEFAULT 0",
            [],
        );
        Ok(())
    }

    /// Résultat d'un relevé DHT fait par ce PC.
    pub fn record_check(&self, hash: &str, peers: u32, now: u64) -> rusqlite::Result<()> {
        let alive = peers > 0;
        self.db.execute(
            "INSERT INTO torrent_health (hash, alive_at, checked_at, peers, misses)
             VALUES (?1, CASE WHEN ?3 THEN ?4 ELSE 0 END, ?4, ?2, CASE WHEN ?3 THEN 0 ELSE 1 END)
             ON CONFLICT(hash) DO UPDATE SET
                 alive_at = CASE WHEN ?3 THEN max(alive_at, ?4) ELSE alive_at END,
                 checked_at = ?4,
                 peers = ?2,
                 misses = CASE WHEN ?3 THEN 0 ELSE misses + 1 END",
            params![hash.to_lowercase(), peers, alive, now as i64],
        )?;
        self.refresh_hidden_of(hash, now)
    }

    /// Relevé demandé depuis la fiche (bouton « Vérifier ») : la personne
    /// a regardé elle-même, un relevé vide vaut donc confirmation. La fiche
    /// est cachée aussitôt, sauf si quelqu'un l'a vue vivante depuis `GRACE`.
    pub fn record_manual_check(&self, hash: &str, peers: u32, now: u64) -> rusqlite::Result<()> {
        self.record_check(hash, peers, now)?;
        if peers == 0 {
            self.db.execute(
                "UPDATE torrent_health SET misses = max(misses, ?2) WHERE hash = ?1",
                params![hash.to_lowercase(), MISSES],
            )?;
            self.refresh_hidden_of(hash, now)?;
        }
        Ok(())
    }

    /// Torrents d'une fiche (empreintes en minuscules).
    pub fn fiche_torrents(&self, id: &str) -> rusqlite::Result<Vec<String>> {
        let mut stmt = self
            .db
            .prepare_cached("SELECT hash FROM fiche_hashes WHERE id = ?1 ORDER BY hash")?;
        let rows = stmt.query_map([id], |r| r.get(0))?;
        rows.collect()
    }

    /// Peut-on chercher le torrent de cette fiche sur le DHT ? Pas pour les
    /// fiches de l'utilisateur, les fiches de démonstration ni celles taguées
    /// « prive » : les chercher dirait au DHT qu'on s'intéresse à ce torrent
    /// (même règle que `health_todo`, qui ne les relève jamais).
    pub fn health_checkable(&self, id: &str) -> rusqlite::Result<bool> {
        self.db.query_row(
            "SELECT EXISTS (SELECT 1 FROM fiches f
                 WHERE f.id = ?1 AND f.origin != 'moi' AND f.demo = 0
                   AND NOT EXISTS (SELECT 1 FROM json_each(f.json, '$.tags')
                                   WHERE value = 'prive'))",
            [id],
            |r| r.get(0),
        )
    }

    /// La fiche est-elle cachée du catalogue parce que son torrent est mort ?
    pub fn is_hidden(&self, id: &str) -> rusqlite::Result<bool> {
        self.db.query_row(
            "SELECT EXISTS (SELECT 1 FROM hidden_fiches WHERE id = ?1)",
            [id],
            |r| r.get(0),
        )
    }

    /// Relevés reçus d'un pair. Seuls ceux des torrents du catalogue sont
    /// gardés, et une date dans le futur est ramenée à maintenant. Renvoie
    /// le nombre de fiches qui réapparaissent.
    pub fn record_reports(&self, list: &[Observation], now: u64) -> rusqlite::Result<usize> {
        let tx = self.db.unchecked_transaction()?;
        let mut back = 0;
        {
            let mut known = tx.prepare_cached("SELECT 1 FROM fiche_hashes WHERE hash = ?1")?;
            let mut alive = tx.prepare_cached(
                "INSERT INTO torrent_health (hash, alive_at, reported_peers, reported_at)
                 VALUES (?1, ?2, ?3, ?2)
                 ON CONFLICT(hash) DO UPDATE SET
                     alive_at = max(alive_at, ?2),
                     reported_peers = CASE WHEN ?2 >= reported_at THEN ?3 ELSE reported_peers END,
                     reported_at = max(reported_at, ?2)",
            )?;
            let mut dead = tx.prepare_cached(
                "INSERT INTO torrent_health (hash, reported_dead_at) VALUES (?1, ?2)
                 ON CONFLICT(hash) DO UPDATE SET reported_dead_at = max(reported_dead_at, ?2)",
            )?;
            let mut unhide = tx.prepare_cached(
                "UPDATE torrent_health SET hidden = 0 WHERE hash = ?1 AND hidden = 1",
            )?;
            for o in list {
                let hash = o.h.to_lowercase();
                if hash.len() != 40 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                    continue;
                }
                if !known.exists([&hash])? {
                    continue;
                }
                let at = o.t.min(now) as i64;
                if o.n > 0 {
                    alive.execute(params![hash, at, o.n.min(MAX_REPORTED)])?;
                    back += unhide.execute([&hash])?;
                } else {
                    dead.execute(params![hash, at])?;
                }
            }
        }
        tx.commit()?;
        Ok(back)
    }

    fn refresh_hidden_of(&self, hash: &str, now: u64) -> rusqlite::Result<()> {
        self.db.execute(
            &format!("UPDATE torrent_health SET hidden = {HIDDEN} WHERE hash = ?1"),
            params![
                hash.to_lowercase(),
                now.saturating_sub(GRACE) as i64,
                MISSES
            ],
        )?;
        Ok(())
    }

    /// Recalcule toutes les fiches cachées (le délai de grâce passe aussi
    /// sans nouveau relevé). Renvoie le nombre de changements.
    pub fn refresh_hidden(&self, now: u64) -> rusqlite::Result<usize> {
        self.db.execute(
            &format!("UPDATE torrent_health SET hidden = {HIDDEN} WHERE hidden != {HIDDEN}"),
            params![
                rusqlite::types::Null,
                now.saturating_sub(GRACE) as i64,
                MISSES
            ],
        )
    }

    /// Torrents à relever par ce PC, les plus utiles d'abord : ceux qu'un pair
    /// dit morts, ceux à confirmer après un relevé vide, les fiches cachées
    /// (pour les faire revenir), puis ceux dont personne n'a de nouvelles.
    pub fn health_todo(&self, now: u64, limit: u32) -> rusqlite::Result<Vec<String>> {
        let now = now as i64;
        let mut stmt = self.db.prepare_cached(
            "SELECT hash FROM (
                 SELECT h.hash AS hash, coalesce(t.checked_at, 0) AS checked,
                   CASE
                     WHEN t.hash IS NULL THEN 3
                     WHEN t.reported_dead_at > max(t.alive_at, t.checked_at)
                          AND t.alive_at < ?1 - ?2 THEN 0
                     WHEN t.misses > 0 AND t.hidden = 0 AND t.checked_at < ?1 - ?3 THEN 1
                     WHEN t.hidden = 1 AND t.checked_at < ?1 - ?4 THEN 2
                     WHEN t.alive_at < ?1 - ?5 AND t.checked_at < ?1 - ?5 THEN 3
                   END AS rank
                 FROM fiche_hashes h
                 JOIN fiches f ON f.id = h.id
                 LEFT JOIN torrent_health t ON t.hash = h.hash
                 WHERE f.origin NOT IN ('archive', 'moi') AND f.demo = 0
                   AND NOT EXISTS (SELECT 1 FROM json_each(f.json, '$.tags')
                                   WHERE value = 'prive')
             )
             WHERE rank IS NOT NULL
             GROUP BY hash
             ORDER BY min(rank), min(checked)
             LIMIT ?6",
        )?;
        let rows = stmt.query_map(
            params![
                now,
                GRACE as i64,
                CONFIRM_AFTER as i64,
                RECHECK_HIDDEN as i64,
                FRESH as i64,
                limit
            ],
            |r| r.get(0),
        )?;
        rows.collect()
    }

    /// Relevés faits par ce PC après `after`, pour les autres Veldra.
    /// Seulement ceux des torrents de fiches transmissibles (même règle que
    /// la recherche publique : pas de démo, pas de tag « prive ») : un hash lu
    /// dans un dossier de .torrent sans fiche publique ne sort jamais d'ici.
    pub fn own_checks_since(&self, after: u64, limit: u32) -> rusqlite::Result<Vec<Observation>> {
        let mut stmt = self.db.prepare_cached(
            "SELECT t.hash, t.peers, t.checked_at FROM torrent_health t
             WHERE t.checked_at > ?1
               AND EXISTS (
                 SELECT 1 FROM fiche_hashes h JOIN fiches f ON f.id = h.id
                 WHERE h.hash = t.hash AND f.demo = 0
                   AND NOT EXISTS (SELECT 1 FROM json_each(f.json, '$.tags')
                                   WHERE value = 'prive'))
             ORDER BY t.checked_at ASC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![after as i64, limit], |r| {
            Ok(Observation {
                h: r.get(0)?,
                n: r.get(1)?,
                t: r.get::<_, i64>(2)?.max(0) as u64,
            })
        })?;
        rows.collect()
    }

    /// Vrai si ce torrent a été vu vivant (par ce PC ou un pair) il y a
    /// moins de `max_age` secondes.
    pub fn seen_alive_within(&self, hash: &str, max_age: u64, now: u64) -> bool {
        self.db
            .query_row(
                "SELECT alive_at FROM torrent_health WHERE hash = ?1",
                [hash.to_lowercase()],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .ok()
            .flatten()
            .is_some_and(|at| at > 0 && (at as u64) + max_age >= now)
    }

    /// Nombre de fiches cachées parce que leur torrent est mort.
    pub fn hidden_count(&self) -> rusqlite::Result<u32> {
        self.db
            .query_row("SELECT COUNT(*) FROM hidden_fiches", [], |r| r.get(0))
    }
}

/// Condition « cachée » (paramètres : ?2 = maintenant moins la grâce,
/// ?3 = relevés vides exigés) : dernier relevé vide, personne ne l'a vue
/// vivante depuis la grâce, et le vide est confirmé ou dure depuis la grâce.
const HIDDEN: &str = "(misses > 0 AND checked_at >= alive_at AND alive_at < ?2
     AND (misses >= ?3 OR checked_at < ?2))";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::SearchQuery;

    const NOW: u64 = 2_000_000_000;

    /// Catalogue d'essai avec une fiche reçue d'un pair, qui a un torrent.
    fn setup() -> (Catalogue, String, String) {
        let c = Catalogue::in_memory().unwrap();
        crate::testdata::seed(&c).unwrap();
        let (_, sample) = c.since(0, 1).unwrap().remove(0);
        let key = veldra_core::Identity::generate();
        let hash = "0123456789abcdef0123456789abcdef01234567".to_owned();
        let mut body = sample.body.clone();
        body.title = "Zorglubesque essai".into();
        body.magnet = Some(format!("magnet:?xt=urn:btih:{hash}"));
        body.publisher = key.public_key_hex();
        let fiche = body.sign(&key).unwrap();
        c.insert(&fiche, "pair").unwrap();
        (c, hash, fiche.id())
    }

    fn visible(c: &Catalogue, id: &str) -> bool {
        let found = c
            .search(&SearchQuery {
                query: "zorglubesque".into(),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        found.items.iter().any(|f| f.id == id)
    }

    #[test]
    fn la_fiche_montre_le_dernier_releve() {
        let (c, hash, id) = setup();
        assert_eq!(c.get(&id).unwrap().unwrap().health, None);
        c.record_check(&hash, 7, NOW).unwrap();
        let h = c.get(&id).unwrap().unwrap().health.unwrap();
        assert_eq!((h.peers, h.checked_at, h.alive_at), (7, NOW, NOW));
    }

    #[test]
    fn la_fiche_d_un_autre_montre_les_sources_vues_par_un_pair() {
        let (c, hash, id) = setup();
        let obs = |n, t| Observation {
            h: hash.clone(),
            n,
            t,
        };
        c.record_reports(&[obs(12, NOW - 60)], NOW).unwrap();
        let h = c.get(&id).unwrap().unwrap().health.unwrap();
        assert_eq!(
            (h.peers, h.checked_at, h.alive_at),
            (12, NOW - 60, NOW - 60)
        );
        assert!(h.by_peer);
        // Un relevé plus ancien d'un autre pair ne remplace pas le nombre.
        c.record_reports(&[obs(3, NOW - 600)], NOW).unwrap();
        assert_eq!(c.get(&id).unwrap().unwrap().health.unwrap().peers, 12);
        // Notre propre relevé, plus récent, l'emporte.
        c.record_check(&hash, 5, NOW).unwrap();
        let h = c.get(&id).unwrap().unwrap().health.unwrap();
        assert_eq!((h.peers, h.checked_at, h.by_peer), (5, NOW, false));
        // Un pair juste après ne remplace pas notre relevé récent…
        c.record_reports(&[obs(9, NOW + 10)], NOW + 20).unwrap();
        assert_eq!(c.get(&id).unwrap().unwrap().health.unwrap().peers, 5);
        // … seulement quand le nôtre est trop vieux, et le nombre est borné.
        let later = NOW + FRESH + 10;
        c.record_reports(&[obs(u32::MAX, later)], later).unwrap();
        let h = c.get(&id).unwrap().unwrap().health.unwrap();
        assert_eq!((h.peers, h.by_peer), (MAX_REPORTED, true));
    }

    #[test]
    fn les_fiches_perso_ou_privees_ne_sont_jamais_cherchees_sur_le_dht() {
        let (c, _, id) = setup();
        assert!(c.health_checkable(&id).unwrap());
        let (_, sample) = c.since(0, 1).unwrap().remove(0);
        let key = veldra_core::Identity::generate();
        let mut body = sample.body.clone();
        body.title = "Ma fiche à moi".into();
        body.magnet = Some("magnet:?xt=urn:btih:89abcdef0123456789abcdef0123456789abcdef".into());
        body.publisher = key.public_key_hex();
        let mine = body.clone().sign(&key).unwrap();
        c.insert(&mine, "moi").unwrap();
        assert!(!c.health_checkable(&mine.id()).unwrap());
        body.title = "Fiche privée".into();
        body.tags = vec!["prive".into()];
        let private = body.sign(&key).unwrap();
        c.insert(&private, "pair").unwrap();
        assert!(!c.health_checkable(&private.id()).unwrap());
        assert!(!c.health_checkable("inconnue").unwrap());
    }

    #[test]
    fn deux_releves_vides_cachent_puis_un_pair_vivant_fait_revenir() {
        let (c, hash, id) = setup();
        assert!(visible(&c, &id));
        c.record_check(&hash, 0, NOW).unwrap();
        assert!(visible(&c, &id), "un seul relevé vide ne suffit pas");
        c.record_check(&hash, 0, NOW + 3600).unwrap();
        assert!(!visible(&c, &id));
        assert_eq!(c.hidden_count().unwrap(), 1);
        // La fiche reste ouvrable directement.
        assert!(c.get(&id).unwrap().is_some());
        let back = c
            .record_reports(
                &[Observation {
                    h: hash.clone(),
                    n: 3,
                    t: NOW + 7200,
                }],
                NOW + 7200,
            )
            .unwrap();
        assert_eq!(back, 1);
        assert!(visible(&c, &id));
    }

    #[test]
    fn une_verification_demandee_vide_cache_tout_de_suite() {
        let (c, hash, id) = setup();
        assert_eq!(c.fiche_torrents(&id).unwrap(), vec![hash.clone()]);
        c.record_manual_check(&hash, 0, NOW).unwrap();
        assert!(!visible(&c, &id));
        assert!(c.is_hidden(&id).unwrap());
        c.record_manual_check(&hash, 4, NOW + 60).unwrap();
        assert!(visible(&c, &id));
        assert!(!c.is_hidden(&id).unwrap());
    }

    #[test]
    fn une_verification_vide_garde_une_fiche_vue_vivante_pendant_la_grace() {
        let (c, hash, id) = setup();
        c.record_check(&hash, 3, NOW).unwrap();
        c.record_manual_check(&hash, 0, NOW + 1800).unwrap();
        assert!(visible(&c, &id));
        assert!(!c.is_hidden(&id).unwrap());
    }

    #[test]
    fn un_seul_releve_vide_cache_au_bout_d_une_heure() {
        let (c, hash, id) = setup();
        c.record_check(&hash, 0, NOW).unwrap();
        c.refresh_hidden(NOW + GRACE - 60).unwrap();
        assert!(visible(&c, &id), "moins d'une heure : encore affichée");
        c.refresh_hidden(NOW + GRACE + 60).unwrap();
        assert!(!visible(&c, &id), "une heure sans source : retirée");
        assert!(c.get(&id).unwrap().is_some(), "retirée, pas supprimée");
    }

    #[test]
    fn un_pair_qui_dit_mort_ne_cache_rien_mais_passe_en_tete() {
        let (c, hash, id) = setup();
        c.record_reports(
            &[Observation {
                h: hash.clone(),
                n: 0,
                t: NOW,
            }],
            NOW,
        )
        .unwrap();
        c.refresh_hidden(NOW).unwrap();
        assert!(visible(&c, &id));
        assert_eq!(c.health_todo(NOW, 1).unwrap(), vec![hash]);
    }

    #[test]
    fn un_torrent_vu_vivant_recemment_reste_affiche_pendant_la_grace() {
        let (c, hash, id) = setup();
        c.record_check(&hash, 4, NOW).unwrap();
        c.record_check(&hash, 0, NOW + 60).unwrap();
        c.record_check(&hash, 0, NOW + 1800).unwrap();
        assert!(visible(&c, &id));
        // La grâce passée, sans nouvelles : cachée.
        c.refresh_hidden(NOW + GRACE + 1).unwrap();
        assert!(!visible(&c, &id));
    }

    #[test]
    fn les_releves_inconnus_ou_mal_formes_sont_ignores() {
        let (c, _, _) = setup();
        let n = c
            .record_reports(
                &[
                    Observation {
                        h: "ab".repeat(20),
                        n: 1,
                        t: NOW,
                    },
                    Observation {
                        h: "pas une empreinte".into(),
                        n: 1,
                        t: NOW,
                    },
                ],
                NOW,
            )
            .unwrap();
        assert_eq!(n, 0);
        let rows: i64 =
            c.db.query_row("SELECT COUNT(*) FROM torrent_health", [], |r| r.get(0))
                .unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn une_date_future_est_ramenee_a_maintenant() {
        let (c, hash, _) = setup();
        c.record_reports(
            &[Observation {
                h: hash.clone(),
                n: 1,
                t: NOW * 2,
            }],
            NOW,
        )
        .unwrap();
        assert!(c.seen_alive_within(&hash, 0, NOW));
        assert!(!c.seen_alive_within(&hash, 10, NOW + 11));
    }

    #[test]
    fn on_partage_seulement_nos_releves() {
        let (c, hash, _) = setup();
        c.record_reports(
            &[Observation {
                h: hash.clone(),
                n: 1,
                t: NOW,
            }],
            NOW,
        )
        .unwrap();
        assert!(c.own_checks_since(0, 10).unwrap().is_empty());
        c.record_check(&hash, 2, NOW + 1).unwrap();
        assert_eq!(
            c.own_checks_since(0, 10).unwrap(),
            vec![Observation {
                h: hash,
                n: 2,
                t: NOW + 1
            }]
        );
    }

    #[test]
    fn les_torrents_prives_ou_sans_fiche_ne_sont_ni_partages_ni_releves() {
        let (c, _, _) = setup();
        // Un torrent lu dans un dossier, sans fiche au catalogue.
        let orphelin = "fedcba9876543210fedcba9876543210fedcba98".to_owned();
        c.record_check(&orphelin, 3, NOW).unwrap();
        // Une fiche privée reçue d'un pair.
        let (_, sample) = c.since(0, 1).unwrap().remove(0);
        let key = veldra_core::Identity::generate();
        let prive = "1111111111111111111111111111111111111111".to_owned();
        let mut body = sample.body.clone();
        body.title = "Fiche privée".into();
        body.magnet = Some(format!("magnet:?xt=urn:btih:{prive}"));
        body.publisher = key.public_key_hex();
        body.tags.push(crate::import::PRIVATE_TAG.into());
        c.insert(&body.sign(&key).unwrap(), "pair").unwrap();
        assert!(!c.health_todo(NOW, 100).unwrap().contains(&prive));
        c.record_check(&prive, 2, NOW + 1).unwrap();
        assert!(c.own_checks_since(0, 10).unwrap().is_empty());
    }
}
