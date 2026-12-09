//! Tri de la catégorie « Autre » : pour les fiches publiées par ce PC, le
//! nom du torrent est relu, puis, s'il ne suffit pas, les sources d'infos
//! sont interrogées (Wikidata pour un logiciel, IGDB pour un jeu, TMDB pour
//! un film ou une série). Une fiche reconnue change de catégorie, et reçoit
//! au passage l'image et le résumé trouvés.

use std::sync::{Arc, Mutex};

use veldra_core::listing::Category;
use veldra_core::Identity;

use super::{apply, games::Igdb, lock, software, Client, Info};
use crate::catalogue::{source_key, Catalogue};
use crate::import::classify;
use crate::import::text::now;

/// Préfixe des essais de tri dans `enrich_tried`.
pub const TRIED_PREFIX: &str = "classe:";
/// Version 2 : noms de jeux mieux nettoyés, « REPACK » plus pris pour un jeu.
const VERSION: u32 = 2;
/// Jeux qui sont en fait des films ou des séries (« Deadpool REPACK 1080p »).
const GAMES_PREFIX: &str = "classe-jeu:";
const GAMES_VERSION: u32 = 1;
const BATCH: u32 = 40;

/// Range les fiches « Autre » de ce PC ; rend le nombre de fiches rangées.
pub async fn pass(
    catalogue: &Arc<Mutex<Catalogue>>,
    key: &Identity,
    client: &Client,
    igdb: Option<&Igdb>,
) -> anyhow::Result<usize> {
    let tmdb = tokio::task::spawn_blocking(crate::tmdb::Tmdb::from_keychain).await?;
    let mine = key.public_key_hex();
    let mut moved = videos_out_of_games(catalogue, key, &mine)?;
    loop {
        let list = lock(catalogue)?.unsorted("autre", &mine, TRIED_PREFIX, VERSION, BATCH)?;
        if list.is_empty() {
            break;
        }
        let (total, mut failed) = (list.len(), 0);
        for (listing, origin) in list {
            let Some(source) = source_key(&listing) else {
                continue;
            };
            let raw = listing
                .body
                .details
                .get("torrent")
                .unwrap_or(&listing.body.title)
                .clone();
            // Source injoignable : on réessaiera au prochain passage.
            let Ok(found) = sort(&raw, client, igdb, tmdb.as_ref()).await else {
                failed += 1;
                continue;
            };
            let image = match found
                .as_ref()
                .and_then(|(_, i)| i.as_ref()?.image_url.clone())
            {
                Some(url) if listing.body.image_hex.is_none() => client.image(&url).await,
                _ => None,
            };
            let cat = lock(catalogue)?;
            if let Some((category, info)) = found {
                let mut body = listing.body.clone();
                body.category = category;
                if let Some(info) = &info {
                    apply(&mut body, info, image);
                }
                if let Ok(signed) = body.sign(key) {
                    moved += usize::from(cat.insert(&signed, &origin).is_ok());
                }
            }
            cat.mark_tried(&format!("{TRIED_PREFIX}{source}"), now(), VERSION)?;
        }
        // Rien n'a répondu : on ne reboucle pas sur les mêmes fiches.
        if failed == total {
            break;
        }
    }
    Ok(moved)
}

/// Rend à « Film » ou « Série » les fiches « Jeu » de ce PC dont le nom est
/// celui d'une vidéo ; TMDB les complète ensuite.
fn videos_out_of_games(
    catalogue: &Arc<Mutex<Catalogue>>,
    key: &Identity,
    mine: &str,
) -> anyhow::Result<usize> {
    let mut moved = 0;
    loop {
        let cat = lock(catalogue)?;
        let list = cat.unsorted("jeu", mine, GAMES_PREFIX, GAMES_VERSION, BATCH)?;
        if list.is_empty() {
            return Ok(moved);
        }
        for (listing, origin) in list {
            let Some(source) = source_key(&listing) else {
                continue;
            };
            let raw = listing
                .body
                .details
                .get("torrent")
                .unwrap_or(&listing.body.title);
            if let Some(category @ (Category::Film | Category::Series)) =
                classify::by_name(&uncamel(raw))
            {
                let mut body = listing.body.clone();
                body.category = category;
                if let Ok(signed) = body.sign(key) {
                    moved += usize::from(cat.insert(&signed, &origin).is_ok());
                }
            }
            cat.mark_tried(&format!("{GAMES_PREFIX}{source}"), now(), GAMES_VERSION)?;
        }
    }
}

/// La bonne catégorie d'un nom, et ce qu'une source en a dit.
async fn sort(
    raw: &str,
    client: &Client,
    igdb: Option<&Igdb>,
    tmdb: Option<&crate::tmdb::Tmdb>,
) -> anyhow::Result<Option<(Category, Option<Info>)>> {
    let spaced = uncamel(raw);
    let raw = spaced.as_str();
    let named = classify::by_name(raw);
    if let Some(category) = named {
        if !matches!(category, Category::Software | Category::Game) {
            return Ok(Some((category, None)));
        }
    }
    // Le nom désigne un logiciel ou un jeu, ou ne dit rien : les sources.
    if named != Some(Category::Game) {
        if let Some(info) = software::wikidata_only(client, raw).await? {
            return Ok(Some((Category::Software, Some(info))));
        }
    }
    if named != Some(Category::Software) {
        if let Some(igdb) = igdb {
            if let Some(info) = igdb.lookup(client, raw).await? {
                return Ok(Some((Category::Game, Some(info))));
            }
        }
    }
    if let Some(category) = named {
        return Ok(Some((category, None)));
    }
    if let Some(tmdb) = tmdb {
        if let Some(found) = tmdb.lookup(Category::Film, raw, None).await? {
            let category = if found.kind == "tv" {
                Category::Series
            } else {
                Category::Film
            };
            // TMDB complète ensuite la fiche par son propre passage.
            return Ok(Some((category, None)));
        }
    }
    Ok(None)
}

/// Noms collés d'Archive.org : « LeGorille1939 » → « Le Gorille 1939 ».
fn uncamel(raw: &str) -> String {
    if raw.contains([' ', '.', '_', '-']) {
        return raw.to_owned();
    }
    let mut out = String::with_capacity(raw.len() + 8);
    let mut prev: Option<char> = None;
    for c in raw.chars() {
        if let Some(p) = prev {
            let new_word = (p.is_lowercase() && c.is_uppercase())
                || (p.is_alphabetic() && c.is_ascii_digit())
                || (p.is_ascii_digit() && c.is_alphabetic());
            if new_word {
                out.push(' ');
            }
        }
        out.push(c);
        prev = Some(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glued_names() {
        assert_eq!(uncamel("LeGorille1939"), "Le Gorille 1939");
        assert_eq!(
            uncamel("DombeyAndSonEpisode10"),
            "Dombey And Son Episode 10"
        );
        assert_eq!(uncamel("Adobe Photoshop 2026"), "Adobe Photoshop 2026");
    }

    #[test]
    fn game_and_software_names() {
        assert_eq!(
            classify::by_name("[ Torrent911.io ] Days.Gone.v1.07.FRENCH-Mephisto"),
            Some(Category::Game)
        );
        assert_eq!(
            classify::by_name("msoffice-2021x-64-pre-activated"),
            Some(Category::Software)
        );
    }
}
