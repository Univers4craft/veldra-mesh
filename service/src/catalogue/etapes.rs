//! Avancement d'une recherche du catalogue, étape par étape : pendant
//! « Charger plus », l'interface montre ce que le service est en train de
//! faire (voir `Catalogue::search`). L'interface donne un numéro de suivi
//! avec sa recherche, puis lit `GET /v1/catalogue/etape/<numéro>` (file
//! rapide de l'API : répond même quand les lectures longues sont occupées).

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

/// Étapes de `Catalogue::search`, dans l'ordre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Etape {
    /// Compteurs par catégorie : la première lecture qui écarte les
    /// torrents morts et les doublons.
    Filtres = 0,
    /// Compteurs par genre et nombre total de fiches.
    Compteurs = 1,
    /// Partageurs douteux mis après tous les autres.
    Partageurs = 2,
    /// Lecture des fiches de la page.
    Page = 3,
}

/// Nombre d'étapes côté service (l'interface ajoute les affiches).
pub const ETAPES: usize = 4;
/// Suivis gardés au plus (une recherche à la fois en pratique).
const MAX_SUIVIS: usize = 32;
/// Un suivi fini reste lisible un moment, puis il est oublié.
const GARDE: Duration = Duration::from_secs(60);

struct Suivi {
    etape: Etape,
    debut: Instant,
    durees_ms: Vec<u64>,
    fini: Option<Instant>,
}

static SUIVIS: Mutex<Option<HashMap<String, Suivi>>> = Mutex::new(None);

/// Ménage du catalogue en arrière-plan (voir `Catalogue::tidy_plan`) :
/// copies vérifiées et copies à vérifier. L'interface l'affiche pendant
/// une recherche lente, qui en est souvent la cause.
static MENAGE_FAIT: AtomicUsize = AtomicUsize::new(0);
static MENAGE_TOTAL: AtomicUsize = AtomicUsize::new(0);

/// Début du ménage : `total` copies à vérifier.
pub fn menage_debut(total: usize) {
    MENAGE_FAIT.store(0, Ordering::Relaxed);
    MENAGE_TOTAL.store(total, Ordering::Relaxed);
}

/// `n` copies de plus vérifiées.
pub fn menage_avance(n: usize) {
    MENAGE_FAIT.fetch_add(n, Ordering::Relaxed);
}

/// Fin du ménage (fini ou arrêté).
pub fn menage_fin() {
    MENAGE_TOTAL.store(0, Ordering::Relaxed);
}

/// Ménage en cours : (copies vérifiées, copies à vérifier).
pub fn menage() -> Option<(usize, usize)> {
    let total = MENAGE_TOTAL.load(Ordering::Relaxed);
    let fait = MENAGE_FAIT.load(Ordering::Relaxed).min(total);
    (total > 0 && fait < total).then_some((fait, total))
}

/// Ce que l'interface lit.
#[derive(Debug, Serialize, PartialEq)]
pub struct Avancement {
    /// Étape en cours (0 à 3), ou 4 quand la recherche est finie.
    pub etape: usize,
    /// Durée de chaque étape finie, en millisecondes.
    pub durees_ms: Vec<u64>,
    pub fini: bool,
}

/// Numéro de suivi accepté : court, lettres et chiffres seulement.
pub fn valide(id: &str) -> bool {
    (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Suivi d'une recherche : chaque `passe` termine l'étape en cours. Sans
/// numéro (ou numéro invalide), rien n'est noté.
pub struct Suiveur(Option<String>);

impl Suiveur {
    pub fn new(id: Option<&str>) -> Self {
        let id = id.filter(|id| valide(id)).map(str::to_owned);
        if let Some(id) = &id {
            let mut guard = SUIVIS.lock().unwrap_or_else(|e| e.into_inner());
            let map = guard.get_or_insert_with(HashMap::new);
            map.retain(|_, s| s.fini.is_none_or(|at| at.elapsed() < GARDE));
            if map.len() >= MAX_SUIVIS {
                // Le plus ancien laisse sa place.
                if let Some(old) = map
                    .iter()
                    .min_by_key(|(_, s)| s.debut)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&old);
                }
            }
            let now = Instant::now();
            map.insert(
                id.clone(),
                Suivi {
                    etape: Etape::Filtres,
                    debut: now,
                    durees_ms: Vec::new(),
                    fini: None,
                },
            );
        }
        Self(id)
    }

    /// L'étape en cours est finie, `suivante` commence.
    pub fn passe(&self, suivante: Etape) {
        self.with(|s| {
            while s.durees_ms.len() < suivante as usize {
                s.durees_ms.push(ms(s.debut.elapsed()));
                s.debut = Instant::now();
            }
            s.etape = suivante;
        });
    }

    fn with(&self, f: impl FnOnce(&mut Suivi)) {
        let Some(id) = &self.0 else { return };
        let mut guard = SUIVIS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = guard.as_mut().and_then(|m| m.get_mut(id)) {
            f(s);
        }
    }
}

impl Drop for Suiveur {
    /// Recherche finie (ou en erreur) : la dernière étape est close.
    fn drop(&mut self) {
        self.with(|s| {
            if s.fini.is_none() {
                s.durees_ms.push(ms(s.debut.elapsed()));
                s.fini = Some(Instant::now());
            }
        });
    }
}

fn ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// Avancement d'un suivi, `None` s'il est inconnu (pas encore arrivé, ou oublié).
pub fn lire(id: &str) -> Option<Avancement> {
    let guard = SUIVIS.lock().unwrap_or_else(|e| e.into_inner());
    let s = guard.as_ref()?.get(id)?;
    let fini = s.fini.is_some();
    Some(Avancement {
        etape: if fini { ETAPES } else { s.etape as usize },
        durees_ms: s.durees_ms.clone(),
        fini,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn etapes_dans_l_ordre() {
        let suiveur = Suiveur::new(Some("essai1"));
        assert_eq!(lire("essai1").unwrap().etape, 0);
        suiveur.passe(Etape::Compteurs);
        suiveur.passe(Etape::Page); // Partageurs sautée (aucun douteux)
        let a = lire("essai1").unwrap();
        assert_eq!(a.etape, 3);
        assert_eq!(a.durees_ms.len(), 3);
        assert!(!a.fini);
        drop(suiveur);
        let a = lire("essai1").unwrap();
        assert!(a.fini);
        assert_eq!(a.etape, ETAPES);
        assert_eq!(a.durees_ms.len(), ETAPES);
    }

    #[test]
    fn sans_numero_rien_n_est_note() {
        let suiveur = Suiveur::new(Some("../pas bon"));
        suiveur.passe(Etape::Page);
        assert!(lire("../pas bon").is_none());
        assert!(!valide(""));
        assert!(!valide(&"a".repeat(33)));
        assert!(valide("abc123"));
    }
}
