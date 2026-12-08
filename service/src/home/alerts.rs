//! Alertes par mot-clé (onglet « Alertes » de Demandes) : prévenir dès
//! qu'une fiche dont le titre contient ces mots arrive dans le catalogue de
//! ce PC, pour n'importe quelle catégorie (jeu, livre, logiciel…), avec en
//! option une catégorie, une qualité et un niveau de confiance dans le
//! partageur. Contrairement à une Demande, rien ne part sur le réseau :
//! tout reste dans `alertes.json`.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use veldra_core::fiche::Category;
use veldra_core::fsutil;

use crate::catalogue::alerts::AlertHit;
use crate::catalogue::Catalogue;

/// Alertes au plus.
pub const MAX: usize = 50;
/// Fiches lues au plus par alerte et par tour.
const SCAN: u32 = 60;
const QUALITIES: [&str; 4] = ["2160p", "1080p", "720p", "sd"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Alert {
    pub id: u32,
    /// Mots tels que saisis (tous doivent être dans le titre).
    pub words: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub quality: Option<String>,
    /// « tous », « sans_douteux » ou « fiables ».
    #[serde(default = "everyone")]
    pub publishers: String,
    pub at: u64,
    #[serde(default)]
    pub seen_at: u64,
    #[serde(default)]
    pub notified_at: u64,
    /// Arrivée de la dernière fiche trouvée.
    #[serde(default)]
    pub last_hit: Option<u64>,
}

fn everyone() -> String {
    "tous".into()
}

/// Ce que l'interface envoie pour créer ou modifier une alerte.
#[derive(Debug, Deserialize)]
pub struct AlertInput {
    pub words: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub quality: Option<String>,
    #[serde(default = "everyone")]
    pub publishers: String,
}

#[derive(Debug, Serialize)]
pub struct AlertView {
    #[serde(flatten)]
    pub alert: Alert,
    /// Fiches arrivées depuis la dernière visite (99 au plus).
    pub fresh: u32,
}

pub struct Alerts {
    list: Mutex<Vec<Alert>>,
    file: Option<PathBuf>,
}

/// Mots à chercher : 1 à 8 mots d'au moins 2 caractères.
fn words_of(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| "«»\"'".contains(c)).to_lowercase())
        .filter(|w| w.chars().count() >= 2)
        .take(8)
        .collect()
}

fn clean(input: AlertInput) -> Result<AlertInput, String> {
    let words: String = input
        .words
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    if words_of(&words).is_empty() {
        return Err("Indiquez au moins un mot de deux lettres.".into());
    }
    let category = match input.category.filter(|c| !c.is_empty()) {
        Some(c) if Category::parse(&c).is_some() => Some(c),
        Some(_) => return Err("Catégorie inconnue.".into()),
        None => None,
    };
    let quality = match input.quality.filter(|q| !q.is_empty()) {
        Some(q) if QUALITIES.contains(&q.as_str()) => Some(q),
        Some(_) => return Err("Qualité inconnue.".into()),
        None => None,
    };
    let publishers = match input.publishers.as_str() {
        "tous" | "sans_douteux" | "fiables" => input.publishers,
        _ => return Err("Choix de partageurs inconnu.".into()),
    };
    Ok(AlertInput {
        words: words.trim().to_owned(),
        category,
        quality,
        publishers,
    })
}

impl Alerts {
    pub fn open(file: PathBuf) -> Self {
        let list = std::fs::read(&file)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            list: Mutex::new(list),
            file: Some(file),
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            list: Mutex::default(),
            file: None,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Alert>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, list: &[Alert]) {
        let Some(file) = &self.file else { return };
        match serde_json::to_vec(list) {
            Ok(json) => {
                if let Err(e) = fsutil::write_private(file, &json) {
                    eprintln!("alertes non enregistrées : {e}");
                }
            }
            Err(e) => eprintln!("alertes non enregistrées : {e}"),
        }
    }

    /// Nouvelle alerte : seules les fiches arrivées ensuite comptent.
    pub fn add(&self, input: AlertInput, now: u64) -> Result<Alert, String> {
        let input = clean(input)?;
        let mut list = self.lock();
        if list.len() >= MAX {
            return Err(format!("{MAX} alertes au plus."));
        }
        let alert = Alert {
            id: list.iter().map(|a| a.id).max().unwrap_or(0) + 1,
            words: input.words,
            category: input.category,
            quality: input.quality,
            publishers: input.publishers,
            at: now,
            seen_at: now,
            notified_at: now,
            last_hit: None,
        };
        list.push(alert.clone());
        self.save(&list);
        Ok(alert)
    }

    pub fn update(&self, id: u32, input: AlertInput) -> Result<(), String> {
        let input = clean(input)?;
        let mut list = self.lock();
        let a = list
            .iter_mut()
            .find(|a| a.id == id)
            .ok_or("Alerte introuvable.")?;
        a.words = input.words;
        a.category = input.category;
        a.quality = input.quality;
        a.publishers = input.publishers;
        self.save(&list);
        Ok(())
    }

    pub fn remove(&self, id: u32) -> bool {
        let mut list = self.lock();
        let before = list.len();
        list.retain(|a| a.id != id);
        let removed = list.len() != before;
        if removed {
            self.save(&list);
        }
        removed
    }

    pub fn mark_seen(&self, id: Option<u32>, now: u64) {
        let mut list = self.lock();
        for a in list.iter_mut().filter(|a| id.is_none_or(|i| i == a.id)) {
            a.seen_at = now;
        }
        self.save(&list);
    }

    fn hits(cat: &Catalogue, a: &Alert, since: u64) -> Vec<AlertHit> {
        let hits = cat
            .alert_hits(
                &words_of(&a.words),
                a.category.as_deref(),
                a.quality.as_deref(),
                since,
                SCAN,
            )
            .unwrap_or_default();
        if a.publishers == "tous" {
            return hits;
        }
        hits.into_iter()
            .filter(|h| {
                let rank = cat
                    .reputation_of(&h.publisher)
                    .map_or("nouveau", |r| r.rank);
                match a.publishers.as_str() {
                    "fiables" => rank == "fiable",
                    _ => !matches!(rank, "douteux" | "pieges"),
                }
            })
            .collect()
    }

    pub fn view(&self, cat: &Catalogue) -> Vec<AlertView> {
        let list = self.lock().clone();
        list.into_iter()
            .map(|alert| AlertView {
                fresh: Self::hits(cat, &alert, alert.seen_at).len().min(99) as u32,
                alert,
            })
            .collect()
    }

    /// Tour de l'accueil : pour chaque alerte qui a trouvé du nouveau depuis
    /// la dernière notification, (mots, nombre, fiche la plus récente).
    pub fn check(&self, cat: &Catalogue, now: u64) -> Vec<(String, u32, String)> {
        let mut list = self.lock();
        let mut found = Vec::new();
        for a in list.iter_mut() {
            let hits = Self::hits(cat, a, a.notified_at);
            let Some(first) = hits.first() else { continue };
            a.notified_at = now;
            a.last_hit = Some(now);
            found.push((a.words.clone(), hits.len() as u32, first.id.clone()));
        }
        if !found.is_empty() {
            self.save(&list);
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(words: &str) -> AlertInput {
        AlertInput {
            words: words.into(),
            category: Some("film".into()),
            quality: None,
            publishers: "tous".into(),
        }
    }

    #[test]
    fn refuse_les_valeurs_inconnues() {
        let alerts = Alerts::in_memory();
        assert!(alerts.add(input("a"), 0).is_err());
        let mut bad = input("dune");
        bad.quality = Some("'; DROP".into());
        assert!(alerts.add(bad, 0).is_err());
        let mut bad = input("dune");
        bad.category = Some("x".into());
        assert!(alerts.add(bad, 0).is_err());
        assert_eq!(
            alerts.add(input("  « Dune »  4k "), 0).unwrap().words,
            "« Dune »  4k"
        );
    }

    #[test]
    fn previent_une_fois_par_arrivee() {
        let cat = Catalogue::in_memory().unwrap();
        let alerts = Alerts::in_memory();
        let a = alerts.add(input("dune"), 100).unwrap();
        cat.insert_bare_for_test("old", "Dune 1984", "k", "x", 50);
        assert!(alerts.check(&cat, 150).is_empty());
        cat.insert_bare_for_test("new", "Dune Part Two", "k", "x", 200);
        let found = alerts.check(&cat, 210);
        assert_eq!(found, [("dune".to_owned(), 1, "new".to_owned())]);
        assert!(alerts.check(&cat, 220).is_empty());
        assert_eq!(alerts.view(&cat)[0].fresh, 1);
        alerts.mark_seen(Some(a.id), 230);
        assert_eq!(alerts.view(&cat)[0].fresh, 0);
    }
}
