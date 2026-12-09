//! Empreinte du torrent de chaque fiche, dans une petite table à part :
//! retrouver la fiche d'un téléchargement ou d'un partage ne relit plus le
//! lien magnet de toutes les fiches.

use rusqlite::{Connection, OptionalExtension};

use super::Catalogue;

/// Empreinte (40 caractères hexadécimaux, minuscules) d'un lien magnet
/// BitTorrent v1, qu'il l'écrive en hexadécimal ou en base 32.
pub fn btih(magnet: &str) -> Option<String> {
    let parsed = librqbit::Magnet::parse(magnet).ok()?;
    Some(parsed.as_id20()?.as_string().to_lowercase())
}

/// Fonction SQL `btih(magnet)`, nulle si le lien n'en a pas.
pub fn register(db: &Connection) -> rusqlite::Result<()> {
    use rusqlite::functions::FunctionFlags;
    db.create_scalar_function(
        "btih",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| Ok(ctx.get::<Option<String>>(0)?.as_deref().and_then(btih)),
    )
}

/// Range l'empreinte de la fiche `id` (rien si elle n'a pas de magnet).
pub fn set(db: &Connection, id: &str, magnet: Option<&str>) -> rusqlite::Result<()> {
    db.execute("DELETE FROM fiche_hashes WHERE id = ?1", [id])?;
    if let Some(hash) = magnet.and_then(btih) {
        db.execute(
            "INSERT OR IGNORE INTO fiche_hashes (hash, id) VALUES (?1, ?2)",
            [hash.as_str(), id],
        )?;
    }
    Ok(())
}

impl Catalogue {
    pub(super) fn init_hashes(&self) -> rusqlite::Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS fiche_hashes (
                 hash TEXT NOT NULL,
                 id TEXT NOT NULL,
                 PRIMARY KEY (hash, id)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS fiche_hashes_id ON fiche_hashes(id);
             CREATE TRIGGER IF NOT EXISTS fiche_hashes_delete AFTER DELETE ON fiches
             BEGIN DELETE FROM fiche_hashes WHERE id = old.id; END;",
        )
    }

    /// Remplissage unique, à la mise à jour.
    pub(super) fn index_all_hashes(&self) -> rusqlite::Result<()> {
        self.db.execute_batch(
            "INSERT OR IGNORE INTO fiche_hashes (hash, id)
             SELECT h, id FROM (SELECT btih(json_extract(json, '$.magnet')) AS h, id FROM fiches)
             WHERE h IS NOT NULL;",
        )
    }

    /// Salon de discussion de la fiche `id` : l'empreinte de son torrent,
    /// ou à défaut son identifiant (même cible que les notes et avis).
    /// `None` si la fiche n'existe pas.
    pub fn discussion_room(&self, id: &str) -> rusqlite::Result<Option<String>> {
        let hash: Option<String> = self
            .db
            .query_row(
                "SELECT hash FROM fiche_hashes WHERE id = ?1 ORDER BY hash LIMIT 1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        if hash.is_some() {
            return Ok(hash);
        }
        let exists: bool = self.db.query_row(
            "SELECT EXISTS (SELECT 1 FROM fiches WHERE id = ?1)",
            [id],
            |r| r.get(0),
        )?;
        Ok(exists.then(|| id.to_lowercase()))
    }

    /// Fiche dont le lien magnet porte cette empreinte (40 caractères hexa).
    /// Les fiches de l'utilisateur, puis celles reçues, passent avant les autres.
    pub fn by_hash(&self, hash: &str) -> rusqlite::Result<Option<String>> {
        self.db
            .query_row(
                "SELECT f.id FROM fiche_hashes h JOIN fiches f ON f.id = h.id
                 WHERE h.hash = ?1
                 ORDER BY CASE f.origin WHEN 'moi' THEN 0 WHEN 'pair' THEN 1 ELSE 2 END
                 LIMIT 1",
                [hash.to_lowercase()],
                |r| r.get(0),
            )
            .optional()
    }

    /// Catégorie d'un torrent pour la garde des exécutables. Plusieurs
    /// fiches peuvent annoncer la même empreinte, et n'importe quel pair peut
    /// en publier une : on garde la plus stricte. Dès qu'une fiche n'est ni
    /// « Logiciel » ni « Jeu », c'est sa catégorie qui compte, pour qu'une
    /// fausse fiche « Logiciel » ne fasse pas taire l'alerte.
    pub fn category_of_hash(&self, hash: &str) -> rusqlite::Result<Option<String>> {
        self.db
            .query_row(
                "SELECT f.category FROM fiche_hashes h JOIN fiches f ON f.id = h.id
                 WHERE h.hash = ?1
                 ORDER BY CASE WHEN f.category IN ('logiciel', 'jeu') THEN 1 ELSE 0 END,
                          CASE f.origin WHEN 'moi' THEN 0 WHEN 'pair' THEN 1 ELSE 2 END
                 LIMIT 1",
                [hash.to_lowercase()],
                |r| r.get(0),
            )
            .optional()
    }

    /// Lien magnet d'une fiche.
    pub fn magnet_of(&self, id: &str) -> rusqlite::Result<Option<String>> {
        self.db
            .query_row(
                "SELECT json_extract(json, '$.magnet') FROM fiches WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map(Option::flatten)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_or_base32_fingerprint() {
        let hex = "c12fe1c06bba254a9dc9f519b335aa7c1367a88a";
        assert_eq!(
            btih(&format!("magnet:?xt=urn:btih:{}", hex.to_uppercase())).as_deref(),
            Some(hex)
        );
        assert_eq!(
            btih("magnet:?xt=urn:btih:YEX6DQDLXISUVHOJ6UM3GNNKPQJWPKEK").as_deref(),
            Some(hex)
        );
        assert_eq!(btih("pas un magnet"), None);
    }
}
