//! Aiguillage : pour chaque catégorie, les sources à interroger, dans
//! l'ordre. Le résultat d'un même nom (un journal, un logiciel en plusieurs
//! versions) est gardé le temps du passage : « L'Équipe » n'est cherché
//! qu'une fois pour tous ses numéros.

use std::collections::HashMap;

use veldra_core::listing::Category;

use super::chain::Chain;
use super::games::Igdb;
use super::{books, game_name, google_books, music, press, series, software, steam, Client, Info};

/// Ce qu'on a trouvé, et la catégorie où ranger la fiche si elle était
/// mal rangée (un jeu PS4 publié comme logiciel).
#[derive(Default)]
pub struct Lookup {
    pub infos: Vec<Info>,
    pub move_to: Option<Category>,
}

pub struct Sources<'a> {
    client: &'a Client,
    igdb: Option<&'a Igdb>,
    google_key: Option<String>,
    cache: HashMap<String, Vec<Info>>,
}

/// Ressemblance exigée pour ranger parmi les jeux un « logiciel » que
/// seule la boutique Steam reconnaît.
const SURE_GAME: f64 = 0.95;

impl<'a> Sources<'a> {
    pub async fn new(client: &'a Client, igdb: Option<&'a Igdb>) -> Self {
        Self {
            client,
            igdb,
            google_key: google_books::key().await,
            cache: HashMap::new(),
        }
    }

    pub async fn lookup(&mut self, category: Category, raw: &str) -> anyhow::Result<Lookup> {
        let infos = match category {
            Category::Music => music::lookup(self.client, raw).await?,
            Category::Book => books::lookup(self.client, self.google_key.as_deref(), raw).await?,
            Category::Game => self.games(raw).await?,
            Category::Series | Category::Film => series::lookup(self.client, raw)
                .await?
                .into_iter()
                .collect(),
            Category::Software => return self.software(raw).await,
            Category::Document => self.document(raw).await?,
            _ => Vec::new(),
        };
        Ok(Lookup {
            infos,
            move_to: None,
        })
    }

    async fn games(&self, raw: &str) -> anyhow::Result<Vec<Info>> {
        let mut chain = Chain::new(true);
        let primary_steam = match self.igdb {
            Some(igdb) => {
                chain.add(igdb.lookup(self.client, raw).await, true);
                false
            }
            None => true,
        };
        if !chain.done() {
            let found = steam::lookup(self.client, raw).await;
            chain.add(found.map(|f| f.map(|(info, _)| info)), primary_steam);
        }
        chain.finish()
    }

    async fn software(&mut self, raw: &str) -> anyhow::Result<Lookup> {
        // Jeu de console ou repack publié comme logiciel.
        if game_name::looks_like_game(raw) {
            let infos = self.games(raw).await?;
            let move_to = (!infos.is_empty()).then_some(Category::Game);
            return Ok(Lookup { infos, move_to });
        }
        let key = format!("logiciel:{}", software::clean_name(raw).to_lowercase());
        let infos = match self.cache.get(&key) {
            Some(infos) => infos.clone(),
            None => {
                let infos = software::lookup(self.client, raw).await?;
                self.cache.insert(key, infos.clone());
                infos
            }
        };
        if !infos.is_empty() {
            return Ok(Lookup {
                infos,
                move_to: None,
            });
        }
        // Aucun logiciel de ce nom : un jeu Steam au nom identique ? Seulement
        // pour un nom sans marque de logiciel (« x64 », « Crack »…), pour ne
        // pas user le quota de Steam.
        if !software::plain(raw) {
            return Ok(Lookup::default());
        }
        match steam::lookup(self.client, raw).await {
            Ok(Some((info, score))) if score >= SURE_GAME => Ok(Lookup {
                infos: vec![info],
                move_to: Some(Category::Game),
            }),
            _ => Ok(Lookup::default()),
        }
    }

    /// Presse d'abord, puis, pour un livre en PDF, les sources des livres.
    async fn document(&mut self, raw: &str) -> anyhow::Result<Vec<Info>> {
        if let Some(name) = press::publication(raw) {
            let key = format!("presse:{}", name.to_lowercase());
            let infos = match self.cache.get(&key) {
                Some(infos) => infos.clone(),
                None => {
                    let infos = press::lookup(self.client, raw).await?;
                    self.cache.insert(key, infos.clone());
                    infos
                }
            };
            if !infos.is_empty() {
                // L'année est celle de ce numéro-ci.
                return Ok(press::with_issue_year(infos, raw));
            }
        }
        books::lookup(self.client, self.google_key.as_deref(), raw).await
    }
}
