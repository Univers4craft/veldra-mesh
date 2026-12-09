//! Collections d'Archive.org suggérées dans Réglages > Sources : des œuvres
//! du domaine public ou sous licence libre, choisies à la main. Les
//! catégories les moins fournies du catalogue passent en premier.

use std::collections::HashMap;

use veldra_core::settings::Settings;

use crate::proposals::Suggestion;

/// (identifiant, nom affiché, catégorie)
const COLLECTIONS: [(&str, &str, &str); 15] = [
    ("Film_Noir", "Films noirs", "film"),
    ("silent_films", "Films muets", "film"),
    ("SciFi_Horror", "Science-fiction et horreur", "film"),
    ("Comedy_Films", "Comédies", "film"),
    ("short_films", "Courts métrages", "film"),
    ("classic_cartoons", "Dessins animés anciens", "film"),
    ("classic_tv_1950s", "Séries des années 1950", "serie"),
    ("netlabels", "Netlabels (musique libre)", "musique"),
    ("78rpm", "Disques 78 tours", "musique"),
    (
        "georgeblood",
        "78 tours numérisés (George Blood)",
        "musique",
    ),
    ("audio_bookspoetry", "Livres audio et poésie", "livre"),
    (
        "sciencefiction",
        "Science-fiction et fantasy (revues)",
        "livre",
    ),
    ("nasa", "NASA", "document"),
    ("fedlink", "Documents fédéraux américains", "document"),
    (
        "computersandtechvideos",
        "Informatique et technologie",
        "document",
    ),
];

/// Collections pas encore suivies, les catégories les plus pauvres d'abord.
/// `per_category` : nombre de fiches par catégorie dans le catalogue.
pub fn collections(settings: &Settings, per_category: &HashMap<String, u32>) -> Vec<Suggestion> {
    let builtin: Vec<String> = super::archive::builtin()
        .into_iter()
        .map(|c| c.id)
        .collect();
    let mut list: Vec<Suggestion> = COLLECTIONS
        .iter()
        .filter(|(id, _, _)| {
            !builtin.iter().any(|b| b == id)
                && !settings.sources.custom.iter().any(|c| c.value == *id)
        })
        .map(|(id, name, category)| Suggestion {
            kind: "archive".into(),
            name: (*name).into(),
            value: (*id).into(),
            category: (*category).into(),
            by: Vec::new(),
            adult: false,
        })
        .collect();
    list.sort_by_key(|s| per_category.get(&s.category).copied().unwrap_or(0));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poor_categories_first() {
        let counts = HashMap::from([("film".to_owned(), 500), ("musique".to_owned(), 3)]);
        let list = collections(&Settings::default(), &counts);
        assert_eq!(list.first().map(|s| s.category.as_str()), Some("serie"));
        assert!(list.iter().all(|s| s.value != "feature_films"));
    }
}
