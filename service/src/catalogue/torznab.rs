//! Ce que l'API Torznab (voir `crate::torznab`) donne de chaque fiche
//! trouvée : lu en une seule requête pour toute la page de résultats.

use rusqlite::params_from_iter;

use super::Catalogue;

/// Une fiche telle que la décrit un résultat Torznab.
#[derive(Debug, Clone, PartialEq)]
pub struct TorznabRow {
    pub id: String,
    pub category: String,
    pub title: String,
    pub year: Option<u16>,
    /// Nom du torrent (« Show.S01E02.1080p… »), celui que lisent Sonarr et
    /// Radarr ; à défaut, le titre de la fiche.
    pub torrent: Option<String>,
    pub size_bytes: u64,
    pub published_at: u64,
    pub magnet: String,
    /// Empreinte du torrent (40 caractères hexadécimaux).
    pub hash: String,
    /// Sources vues sur le DHT au dernier relevé (le nôtre ou celui d'un
    /// pair, voir `health`) ; rien si le torrent n'a jamais été relevé.
    pub peers: Option<u32>,
    /// Identifiant TMDB inscrit par l'éditeur de la fiche.
    pub tmdb: Option<u64>,
}

impl Catalogue {
    /// Fiches `ids` qui ont un lien magnet, dans l'ordre demandé. Une fiche
    /// sans lien magnet ne peut pas être téléchargée par un autre logiciel :
    /// elle n'est pas rendue.
    pub fn torznab_rows(&self, ids: &[String]) -> rusqlite::Result<Vec<TorznabRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let marks = vec!["?"; ids.len()].join(",");
        let sql = format!(
            "SELECT f.id, f.category, f.title, f.year,
                    json_extract(f.json, '$.details.torrent'), f.size_bytes, f.published_at,
                    json_extract(f.json, '$.magnet'), h.hash, t.peers,
                    json_extract(f.json, '$.external_ids.tmdb')
             FROM fiches f
             JOIN fiche_hashes h ON h.id = f.id
             LEFT JOIN torrent_health t ON t.hash = h.hash AND t.checked_at > 0
             WHERE f.id IN ({marks})"
        );
        let mut stmt = self.db.prepare(&sql)?;
        let mut rows: Vec<TorznabRow> = stmt
            .query_map(params_from_iter(ids.iter()), |r| {
                let tmdb: Option<String> = r.get(10)?;
                Ok(TorznabRow {
                    id: r.get(0)?,
                    category: r.get(1)?,
                    title: r.get(2)?,
                    year: r.get(3)?,
                    torrent: r.get(4)?,
                    size_bytes: r.get::<_, i64>(5)?.max(0) as u64,
                    published_at: r.get::<_, i64>(6)?.max(0) as u64,
                    magnet: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
                    hash: r.get(8)?,
                    peers: r.get::<_, Option<i64>>(9)?.map(|n| n.max(0) as u32),
                    tmdb: tmdb.and_then(|t| t.parse().ok()),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        rows.retain(|r| r.magnet.starts_with("magnet:"));
        // Une même fiche peut porter deux empreintes : une seule ligne.
        let mut seen = std::collections::HashSet::new();
        rows.retain(|r| seen.insert(r.id.clone()));
        rows.sort_by_key(|r| ids.iter().position(|id| *id == r.id));
        Ok(rows)
    }
}

/// Ajoute une fiche signée avec un lien magnet (tests seulement). Le
/// catalogue doit déjà contenir une fiche (`testdata::seed`).
#[cfg(test)]
pub(crate) fn add_for_tests(
    c: &Catalogue,
    category: Option<veldra_core::listing::Category>,
    title: &str,
    torrent: Option<&str>,
    hash: char,
    at: u64,
) -> String {
    let (_, sample) = c.since(0, 1).unwrap().remove(0);
    let id = veldra_core::Identity::generate();
    let mut body = sample.body.clone();
    if let Some(category) = category {
        body.category = category;
        body.details.clear();
    }
    if let Some(torrent) = torrent {
        body.details.insert("torrent".into(), torrent.into());
    }
    body.title = title.into();
    body.tags.clear();
    body.publisher = id.public_key_hex();
    body.published_at = at;
    body.magnet = Some(format!(
        "magnet:?xt=urn:btih:{}&dn=x",
        hash.to_string().repeat(40)
    ));
    let listing = body.sign(&id).unwrap();
    c.insert(&listing, "pair").unwrap();
    listing.id()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(c: &Catalogue, title: &str, hash: char, at: u64) -> String {
        add_for_tests(c, None, title, None, hash, at)
    }

    #[test]
    fn lines_in_order_with_the_probe() {
        let c = Catalogue::in_memory().unwrap();
        crate::testdata::seed(&c).unwrap();
        let a = add(&c, "Premier", 'a', 1_000);
        let b = add(&c, "Second", 'b', 2_000);
        let (_, without_magnet) = c.since(0, 1).unwrap().remove(0);
        let asked = vec![b.clone(), a.clone(), without_magnet.id(), "inconnue".into()];
        let rows = c.torznab_rows(&asked).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, b);
        assert_eq!(rows[0].title, "Second");
        assert_eq!(rows[0].hash, "b".repeat(40));
        assert_eq!(rows[0].peers, None);
        c.record_check(&"a".repeat(40), 9, 1_000).unwrap();
        let rows = c.torznab_rows(&[a]).unwrap();
        assert_eq!(rows[0].peers, Some(9));
        assert!(c.torznab_rows(&[]).unwrap().is_empty());
    }
}
