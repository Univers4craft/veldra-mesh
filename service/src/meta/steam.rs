//! Jeux : la boutique Steam (sans clé), en français. Elle complète IGDB
//! (ou le remplace pour qui n'a pas de clés Twitch) : jaquette, résumé,
//! studio, genres et année. Steam limite à environ 200 requêtes par 5
//! minutes, d'où l'écart de 1,6 s entre deux requêtes.

use serde_json::Value;

use super::game_name::{candidates, normalized};
use super::pace::Pace;
use super::{similarity, Client, Info};

const SEARCH: &str = "https://store.steampowered.com/api/storesearch/";
const DETAILS: &str = "https://store.steampowered.com/api/appdetails";
pub static PACE: Pace = Pace::new(1600);

/// Genres Steam des logiciels (Steam vend aussi des outils).
const SOFTWARE_GENRES: &[&str] = &[
    "utilitaires",
    "utilities",
    "conception et illustration",
    "design & illustration",
    "production vidéo",
    "video production",
    "production audio",
    "audio production",
    "retouche photo",
    "photo editing",
    "animation et modélisation",
    "animation & modeling",
    "formation logicielle",
    "software training",
    "développement web",
    "web publishing",
    "comptabilité",
    "accounting",
];

/// Mots des contenus annexes vendus à côté d'un jeu.
const EXTRAS: &[&str] = &[
    "ost",
    "soundtrack",
    "artbook",
    "bonus",
    "dlc",
    "season",
    "pass",
    "comic",
    "content",
    "expansion",
    "pack",
];

/// Jeu trouvé, avec la ressemblance de son nom (1.0 : identique).
pub async fn lookup(client: &Client, raw: &str) -> anyhow::Result<Option<(Info, f64)>> {
    for title in candidates(raw).into_iter().take(2) {
        if !PACE.open() {
            return Ok(None);
        }
        PACE.wait().await;
        let json = PACE.record(
            client
                .json(client.http.get(SEARCH).query(&[
                    ("term", title.as_str()),
                    ("l", "french"),
                    ("cc", "FR"),
                ]))
                .await,
        )?;
        let Some((id, score)) = best(&json, &title) else {
            continue;
        };
        PACE.wait().await;
        let details = PACE.record(
            client
                .json(client.http.get(DETAILS).query(&[
                    ("appids", id.as_str()),
                    ("l", "french"),
                    ("cc", "FR"),
                ]))
                .await,
        )?;
        return Ok(describe(&details[id.as_str()], &id).map(|i| (i, score)));
    }
    Ok(None)
}

fn best(json: &Value, title: &str) -> Option<(String, f64)> {
    let wanted = normalized(title);
    json["items"]
        .as_array()?
        .iter()
        .filter(|i| i["type"].as_str().map_or(true, |t| t == "app"))
        .filter_map(|i| {
            let name = i["name"].as_str()?;
            // Bande originale, artbook, contenu bonus : pas le jeu lui-même.
            let extra = normalized(name)
                .split_whitespace()
                .any(|w| EXTRAS.contains(&w) && !wanted.split_whitespace().any(|x| x == w));
            if extra {
                return None;
            }
            let score = similarity(&wanted, &normalized(name));
            Some((i["id"].as_u64()?.to_string(), score))
        })
        .filter(|(_, s)| *s >= 0.7)
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

fn describe(entry: &Value, id: &str) -> Option<Info> {
    if entry["success"].as_bool() != Some(true) {
        return None;
    }
    let d = &entry["data"];
    let genres: Vec<String> = d["genres"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| g["description"].as_str().map(str::to_owned))
        .collect();
    let lower: Vec<String> = genres.iter().map(|g| g.to_lowercase()).collect();
    // Un outil vendu sur Steam n'est pas un jeu.
    if d["type"].as_str().is_some_and(|t| t != "game")
        || lower.iter().any(|g| SOFTWARE_GENRES.contains(&g.as_str()))
    {
        return None;
    }
    Some(Info {
        id: ("steam", id.to_owned()),
        title: d["name"].as_str()?.to_owned(),
        overview: d["short_description"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        year: d["release_date"]["date"].as_str().and_then(year_in),
        genres: genres.into_iter().take(4).collect(),
        creator: d["developers"][0]
            .as_str()
            .map(|s| ("studio", s.to_owned())),
        image_url: d["header_image"].as_str().map(str::to_owned),
    })
}

/// « 25 janv. 2024 » → 2024.
fn year_in(date: &str) -> Option<u16> {
    date.split(|c: char| !c.is_ascii_digit())
        .find(|w| w.len() == 4)
        .and_then(|y| y.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_game() {
        let search: Value = serde_json::from_str(
            r#"{"total":2,"items":[
                {"type":"app","name":"Blasphemous 2","id":2},
                {"type":"app","name":"Blasphemous","id":774361}]}"#,
        )
        .unwrap();
        assert_eq!(best(&search, "Blasphemous").unwrap().0, "774361");
        let mgs: Value = serde_json::from_str(
            r#"{"items":[{"type":"app","name":"METAL GEAR SOLID: MASTER COLLECTION Vol.1 BONUS CONTENT","id":1}]}"#,
        )
        .unwrap();
        assert!(best(&mgs, "Metal Gear Solid Master Collection Vol 1").is_none());
        let details: Value = serde_json::from_str(
            r#"{"success":true,"data":{"type":"game","name":"Blasphemous",
                "short_description":"Un jeu d'action","header_image":"https://cdn/x.jpg",
                "release_date":{"date":"10 sept. 2019"},"developers":["The Game Kitchen"],
                "genres":[{"description":"Action"},{"description":"Indépendant"}]}}"#,
        )
        .unwrap();
        let info = describe(&details, "774361").unwrap();
        assert_eq!(info.year, Some(2019));
        assert_eq!(info.creator, Some(("studio", "The Game Kitchen".into())));
        let tool: Value = serde_json::from_str(
            r#"{"success":true,"data":{"type":"game","name":"Wallpaper Engine",
                "genres":[{"description":"Utilitaires"}]}}"#,
        )
        .unwrap();
        assert!(describe(&tool, "1").is_none());
    }
}
