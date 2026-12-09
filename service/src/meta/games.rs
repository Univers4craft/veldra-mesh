//! Jeux : IGDB, avec les clés Twitch de l'utilisateur (Réglages › Clés
//! d'API). Sans elles, les jeux ne sont pas complétés.

use serde_json::Value;
use veldra_core::keychain::Keychain;
use veldra_core::secrets::ApiKey;

use super::game_name::{candidates, normalized};
use super::{similarity, Client, Info};

const TOKEN: &str = "https://id.twitch.tv/oauth2/token";
const GAMES: &str = "https://api.igdb.com/v4/games";
const RELEASE_DATES: &str = "https://api.igdb.com/v4/release_dates";
const COVER: &str = "https://images.igdb.com/igdb/image/upload/t_cover_big";

pub struct Igdb {
    client_id: String,
    token: String,
    /// Moment de la dernière requête : IGDB en accepte 4 par seconde.
    last: tokio::sync::Mutex<Option<std::time::Instant>>,
}

/// Écart entre deux requêtes IGDB (4 par seconde au plus).
const GAP: std::time::Duration = std::time::Duration::from_millis(260);

impl Igdb {
    /// Jeton d'accès obtenu avec les clés du trousseau ; `None` sans clés.
    pub async fn from_keychain(client: &Client) -> Option<Self> {
        let (id, secret) = tokio::task::spawn_blocking(|| {
            Some((
                ApiKey::IgdbClientId.get(&Keychain).ok()??,
                ApiKey::IgdbClientSecret.get(&Keychain).ok()??,
            ))
        })
        .await
        .ok()??;
        let json = client
            .json(client.http.post(TOKEN).form(&[
                ("client_id", id.as_str()),
                ("client_secret", secret.as_str()),
                ("grant_type", "client_credentials"),
            ]))
            .await
            .ok()?;
        Some(Self {
            client_id: id,
            token: json["access_token"].as_str()?.to_owned(),
            last: Default::default(),
        })
    }

    /// Attend juste ce qu'il faut depuis la requête précédente : le temps de
    /// réponse compte déjà dans l'écart.
    async fn pace(&self) {
        let mut last = self.last.lock().await;
        if let Some(t) = *last {
            let since = t.elapsed();
            if since < GAP {
                tokio::time::sleep(GAP - since).await;
            }
        }
        *last = Some(std::time::Instant::now());
    }

    /// Sorties de jeux attendus entre deux horodatages (calendrier).
    pub async fn release_dates(
        &self,
        client: &Client,
        from: i64,
        to: i64,
    ) -> anyhow::Result<Value> {
        client
            .json(
                client
                    .http
                    .post(RELEASE_DATES)
                    .header("Client-ID", &self.client_id)
                    .bearer_auth(&self.token)
                    .body(format!(
                        "fields date,game.name,platform.abbreviation; \
                         where date >= {from} & date < {to} & game.hypes >= 3; \
                         sort date asc; limit 300;"
                    )),
            )
            .await
    }

    /// Cherche le jeu sous son titre nettoyé, puis sans « Deluxe
    /// Edition »… ou sans sous-titre ; s'arrête au premier trouvé.
    pub async fn lookup(&self, client: &Client, raw: &str) -> anyhow::Result<Option<Info>> {
        for title in candidates(raw).into_iter().take(3) {
            let search: String = title.chars().filter(|c| *c != '"' && *c != '\\').collect();
            self.pace().await;
            let json = client
                .json(
                    client
                        .http
                        .post(GAMES)
                        .header("Client-ID", &self.client_id)
                        .bearer_auth(&self.token)
                        .body(format!(
                            "search \"{search}\"; fields name,alternative_names.name,\
                             first_release_date,summary,genres.name,cover.image_id,\
                             involved_companies.company.name; limit 10;"
                        )),
                )
                .await?;
            if let Some(info) = best(&json, &title) {
                return Ok(Some(info));
            }
        }
        Ok(None)
    }
}

/// Ressemblance entre le titre cherché et un jeu, sous son nom ou l'un de
/// ses autres noms (titres traduits, abréviations).
fn score(title: &str, game: &Value) -> f64 {
    let wanted = normalized(title);
    let alternatives = game["alternative_names"].as_array().into_iter().flatten();
    std::iter::once(&game["name"])
        .chain(alternatives.map(|a| &a["name"]))
        .filter_map(Value::as_str)
        .map(|name| similarity(&wanted, &normalized(name)))
        .fold(0.0, f64::max)
}

/// Le jeu qui ressemble le plus au titre, s'il ressemble assez.
fn best(json: &Value, title: &str) -> Option<Info> {
    let g = json
        .as_array()?
        .iter()
        .map(|g| (score(title, g), g))
        .filter(|(s, _)| *s >= 0.7)
        .max_by(|a, b| a.0.total_cmp(&b.0))?
        .1;
    let name = g["name"].as_str()?;
    Some(Info {
        id: ("igdb", g["id"].as_u64()?.to_string()),
        title: name.to_owned(),
        overview: g["summary"].as_str().unwrap_or_default().to_owned(),
        year: g["first_release_date"]
            .as_i64()
            .and_then(|t| u16::try_from(1970 + t / 31_556_952).ok()),
        genres: g["genres"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x["name"].as_str().map(str::to_owned))
                    .take(4)
                    .collect()
            })
            .unwrap_or_default(),
        creator: g["involved_companies"][0]["company"]["name"]
            .as_str()
            .map(|c| ("studio", c.to_owned())),
        image_url: g["cover"]["image_id"]
            .as_str()
            .map(|i| format!("{COVER}/{i}.jpg")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_game() {
        let json: Value = serde_json::from_str(
            r#"[{"id":1,"name":"Hades II","first_release_date":1715212800,
                 "summary":"Suite","genres":[{"name":"Role-playing (RPG)"}],
                 "cover":{"image_id":"co1"},
                 "involved_companies":[{"company":{"name":"Supergiant Games"}}]}]"#,
        )
        .unwrap();
        let info = best(&json, "Hades II").unwrap();
        assert_eq!(info.year, Some(2024));
        assert_eq!(info.creator, Some(("studio", "Supergiant Games".into())));
        assert!(best(&json, "Hades").is_none());
    }

    #[test]
    fn other_names_and_roman_numerals() {
        let json: Value = serde_json::from_str(
            r#"[{"id":2,"name":"Star Trek: Armada II"},
                {"id":3,"name":"Naruto Shippuden: Ultimate Ninja Storm 4",
                 "alternative_names":[{"name":"NSUNS4"}]}]"#,
        )
        .unwrap();
        assert_eq!(best(&json, "Star Trek Armada 2").unwrap().id.1, "2");
        assert_eq!(best(&json, "NSUNS4").unwrap().id.1, "3");
        assert_eq!(
            best(&json, "Naruto Shippuden Ultimate Ninja Storm 4")
                .unwrap()
                .id
                .1,
            "3"
        );
    }
}
