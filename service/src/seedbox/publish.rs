//! Publier au catalogue un torrent déjà présent sur la seedbox : la fiche est
//! signée par la clé de partage de ce PC (comme Mes partages), transmise aux
//! autres utilisateurs, et c'est la seedbox qui envoie les données. Rien
//! n'est téléchargé sur ce PC : le nom, la taille, les fichiers et les
//! trackers viennent de l'API de la seedbox.
//!
//! Un torrent privé est refusé, comme partout dans Veldra Mesh. Le lien
//! magnet ne garde que les trackers ouverts ; les autres trouvent la seedbox
//! par ces trackers ou par le DHT.
//!
//! La fiche se retire depuis l'onglet Seedbox, et d'elle-même quand le
//! torrent quitte la seedbox ou que la seedbox est oubliée.

use std::collections::BTreeMap;

use veldra_core::listing::{Category, ListingBody, FORMAT_VERSION};

use super::Details;
use crate::import::classify::{self, Contents};
use crate::import::text::{clip, encode, now};

/// Nom de l'identifiant externe et de l'étiquette des fiches publiées d'ici.
pub const ID: &str = "seedbox";
/// Trackers gardés au plus dans le lien magnet.
const MAX_TRACKERS: usize = 8;

/// Erreur affichée pour un torrent privé.
pub const PRIVATE: &str = "Torrent privé : Veldra Mesh ne publie pas les torrents \
                           des trackers privés (leurs règles l'interdisent).";

/// Erreur affichée quand la seedbox ne dit pas si le torrent est privé et
/// qu'un de ses trackers pourrait l'être.
pub const UNKNOWN: &str = "La seedbox ne dit pas si ce torrent est privé et un de \
                           ses trackers pourrait l'être : par prudence, Veldra Mesh \
                           ne le publie pas.";

/// Source (au catalogue) de la fiche du torrent `hash`.
pub fn source_key(publisher: &str, hash: &str) -> String {
    format!("{publisher}:{ID}:{hash}")
}

/// Début des sources de toutes les fiches de seedbox de `publisher`.
pub fn source_prefix(publisher: &str) -> String {
    format!("{publisher}:{ID}:")
}

/// Fiche du torrent `d`. `category` : `None` pour la deviner d'après le nom
/// et les fichiers (TMDB confirme ensuite films et séries).
pub fn body(
    d: &Details,
    category: Option<Category>,
    pseudo: &str,
    publisher: &str,
) -> Result<ListingBody, String> {
    if d.private == Some(true) {
        return Err(PRIVATE.into());
    }
    if d.progress < 1.0 {
        return Err(
            "Ce torrent n'est pas encore complet sur la seedbox : publiez-le une fois \
             téléchargé en entier."
                .into(),
        );
    }
    let name = d.name.trim();
    if name.is_empty() {
        return Err("La seedbox ne donne pas le nom de ce torrent.".into());
    }
    let mut magnet = format!(
        "magnet:?xt=urn:btih:{}&dn={}&xl={}",
        d.hash,
        encode(name),
        d.size
    );
    for t in d.trackers.iter().take(MAX_TRACKERS) {
        magnet.push_str(&format!("&tr={}", encode(t.trim())));
    }
    // Un tracker avec une clé personnelle trahit un tracker privé, même si
    // le logiciel ne dit rien.
    let (magnet, had_secret) = crate::import::public_magnet(&magnet);
    if had_secret {
        return Err(PRIVATE.into());
    }
    // Logiciel muet sur le drapeau privé (ancien qBittorrent, réponse en
    // échec) : refus par défaut dès qu'un tracker n'est pas sûrement ouvert.
    if d.private.is_none()
        && d.trackers
            .iter()
            .any(|t| !crate::import::is_open_tracker(t.trim()))
    {
        return Err(UNKNOWN.into());
    }
    let mut contents = Contents::default();
    for (path, size) in &d.files {
        let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
        contents.add(file, *size);
    }
    if d.files.is_empty() {
        contents.add(name, d.size);
    }
    let files = d.files.len().max(1);
    let (title, year) = crate::tmdb::guess(name);
    let mut details: BTreeMap<String, String> = crate::mediainfo::from_release(name);
    let plural = if files > 1 { "s" } else { "" };
    details.insert("fichiers".into(), format!("{files} fichier{plural}"));
    details.insert("torrent".into(), clip(name, 200));
    let pseudo = pseudo.trim();
    Ok(ListingBody {
        version: FORMAT_VERSION,
        category: category.unwrap_or_else(|| classify::guess(name, &contents)),
        title: clip(if title.is_empty() { name } else { &title }, 200),
        year,
        // Vide : le résumé de TMDB viendra s'y mettre (voir `enrich`).
        description: String::new(),
        tags: vec![ID.into()],
        details,
        external_ids: BTreeMap::from([(ID.to_owned(), d.hash.clone())]),
        size_bytes: d.size,
        magnet: Some(magnet),
        image_hex: None,
        licence: "Non précisée".into(),
        publisher: publisher.to_owned(),
        publisher_name: clip(if pseudo.is_empty() { "Anonyme" } else { pseudo }, 60),
        published_at: now(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn film() -> Details {
        Details {
            hash: "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c".into(),
            name: "Big.Buck.Bunny.2008.1080p.BluRay.x264".into(),
            size: 900_000_000,
            progress: 1.0,
            private: None,
            trackers: vec![
                "udp://tracker.opentrackr.org:1337/announce".into(),
                "https://tracker.example/announce".into(),
            ],
            files: vec![(
                "Big.Buck.Bunny.2008.1080p.BluRay.x264/bbb.mkv".into(),
                900_000_000,
            )],
        }
    }

    #[test]
    fn movie_listing() {
        let b = body(&film(), None, " Damien ", &"a".repeat(64)).unwrap();
        assert_eq!(b.category, Category::Film);
        assert_eq!(b.title, "Big Buck Bunny");
        assert_eq!(b.year, Some(2008));
        assert_eq!(b.publisher_name, "Damien");
        assert_eq!(b.external_ids.get("seedbox").unwrap(), &film().hash);
        let magnet = b.magnet.clone().unwrap();
        assert!(magnet.starts_with("magnet:?xt=urn:btih:dd8255ec"));
        assert!(magnet.contains("tracker.opentrackr.org"));
        assert!(magnet.contains("xl=900000000"));
        assert!(b.validate().is_ok());
    }

    #[test]
    fn private_or_incomplete_torrents_refused() {
        let publisher = "a".repeat(64);
        let private = Details {
            private: Some(true),
            ..film()
        };
        assert_eq!(body(&private, None, "", &publisher).err().unwrap(), PRIVATE);
        let passkey = Details {
            trackers: vec!["https://tracker.example/announce?passkey=0123456789abcdef".into()],
            ..film()
        };
        assert_eq!(body(&passkey, None, "", &publisher).err().unwrap(), PRIVATE);
        let partial = Details {
            progress: 0.5,
            ..film()
        };
        assert!(body(&partial, None, "", &publisher).is_err());
        // Drapeau privé inconnu et tracker HTTP qui n'est pas un simple
        // « /announce » : refus par défaut.
        let unknown = Details {
            trackers: vec!["https://tracker.example/a1b2/announce.php".into()],
            ..film()
        };
        assert_eq!(body(&unknown, None, "", &publisher).err().unwrap(), UNKNOWN);
        // Le même tracker passe si la seedbox dit le torrent public.
        let public = Details {
            private: Some(false),
            ..unknown
        };
        assert!(body(&public, None, "", &publisher).is_ok());
    }

    #[test]
    fn chosen_category_and_empty_pseudo() {
        let b = body(&film(), Some(Category::Document), "", &"a".repeat(64)).unwrap();
        assert_eq!(b.category, Category::Document);
        assert_eq!(b.publisher_name, "Anonyme");
    }
}
