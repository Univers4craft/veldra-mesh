//! Routing: for each category, the sources to query, in
//! order. The result for a same name (a newspaper, software in several
//! versions) is kept for the duration of the pass: "L'Équipe" is only searched
//! once for all its issues.

use std::collections::HashMap;

use veldra_core::listing::Category;

use super::chain::Chain;
use super::games::Igdb;
use super::{books, game_name, google_books, music, press, series, software, steam, Client, Info};

/// What was found, and the category where to file the listing if it was
/// misfiled (a PS4 game published as software).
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

/// Similarity required to file among games a "software" that
/// only the Steam shop recognizes.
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
        // Console game or repack published as software.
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
        // No software with this name: a Steam game with the same name? Only
        // for a name without software marks ("x64", "Crack"...), so as not to
        // use up the Steam quota.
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

    /// Press first, then, for a PDF book, the book sources.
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
                // The year is that of this issue.
                return Ok(press::with_issue_year(infos, raw));
            }
        }
        books::lookup(self.client, self.google_key.as_deref(), raw).await
    }
}
