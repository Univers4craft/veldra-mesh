//! Sous-catégories du catalogue : genres des films et séries, styles de
//! musique, types de livres, de documents, de jeux et de logiciels.
//!
//! Les fiches n'ont pas de champ « genre » imposé : on le déduit de leurs
//! étiquettes et de leur champ `genres`, en français comme en anglais. Une
//! fiche peut avoir plusieurs genres.

use crate::listing::{Category, ListingBody};

type Rule = (&'static str, &'static [&'static str]);

const SCREEN: &[Rule] = &[
    ("action", &["action", "martial arts", "arts martiaux"]),
    ("aventure", &["adventure", "aventure", "swashbuckl"]),
    (
        "animation",
        &["animation", "animated", "cartoon", "anime", "dessin animé"],
    ),
    (
        "comedie",
        &[
            "comedy",
            "comédie",
            "comedie",
            "humor",
            "humour",
            "slapstick",
        ],
    ),
    ("drame", &["drama", "drame"]),
    (
        "horreur",
        &["horror", "horreur", "zombie", "vampire", "monster"],
    ),
    (
        "science_fiction",
        &["science fiction", "science-fiction", "sci-fi", "scifi"],
    ),
    (
        "fantastique",
        &["fantasy", "fantastique", "fairy tale", "conte"],
    ),
    (
        "policier",
        &[
            "crime",
            "policier",
            "detective",
            "film noir",
            "mystery",
            "mystère",
            "gangster",
        ],
    ),
    ("thriller", &["thriller", "suspense"]),
    ("western", &["western", "cowboy"]),
    ("guerre", &["war", "guerre", "world war", "military"]),
    ("romance", &["romance", "romantic", "love story"]),
    (
        "documentaire",
        &["documentar", "newsreel", "educational", "ephemeral"],
    ),
    ("musical", &["musical", "comédie musicale"]),
    (
        "famille",
        &[
            "family", "famille", "familial", "children", "enfants", "kids",
        ],
    ),
    (
        "historique",
        &["historical", "historique", "history", "histoire", "period"],
    ),
    ("muet", &["silent", "muet"]),
    // Visible seulement quand le contenu X est affiché (Réglages ou filtres).
    ("xxx", &["xxx", "adulte", "adult", "nsfw", "18+"]),
];

const MUSIC: &[Rule] = &[
    ("rock", &["rock", "punk", "grunge", "indie"]),
    ("pop", &["pop"]),
    ("jazz", &["jazz", "swing", "big band", "bebop"]),
    ("blues", &["blues"]),
    (
        "classique",
        &[
            "classical",
            "classique",
            "baroque",
            "symphon",
            "opera",
            "opéra",
            "orchestr",
        ],
    ),
    (
        "electronique",
        &[
            "electronic",
            "électro",
            "electro",
            "techno",
            "house",
            "ambient",
            "edm",
        ],
    ),
    ("hip_hop", &["hip hop", "hip-hop", "rap"]),
    ("folk", &["folk", "acoustic", "bluegrass"]),
    ("country", &["country"]),
    ("metal", &["metal"]),
    ("reggae", &["reggae", "ska", "dub"]),
    (
        "soul_funk",
        &["soul", "funk", "r&b", "rhythm and blues", "disco", "gospel"],
    ),
    (
        "monde",
        &[
            "world",
            "latin",
            "african",
            "celtic",
            "traditional",
            "traditionnel",
        ],
    ),
    ("live", &["concert", "live"]),
];

const BOOKS: &[Rule] = &[
    ("roman", &["fiction", "novel", "roman"]),
    ("poesie", &["poetry", "poésie", "poesie", "poems", "poèmes"]),
    (
        "theatre",
        &["drama", "theatre", "théâtre", "plays", "pièce"],
    ),
    ("policier", &["detective", "mystery", "crime", "policier"]),
    (
        "science_fiction",
        &["science fiction", "science-fiction", "sci-fi"],
    ),
    (
        "fantastique",
        &["fantasy", "fantastique", "fairy tales", "contes", "ghost"],
    ),
    ("aventure", &["adventure", "aventure"]),
    ("histoire", &["history", "histoire", "historical"]),
    ("philosophie", &["philosoph"]),
    (
        "sciences",
        &[
            "science",
            "mathemat",
            "physics",
            "biology",
            "chemistry",
            "astronom",
        ],
    ),
    ("jeunesse", &["children", "juvenile", "jeunesse", "enfants"]),
    (
        "biographie",
        &["biograph", "memoir", "autobiograph", "mémoires"],
    ),
    ("religion", &["religion", "bible", "theolog", "spiritual"]),
    ("livre_audio", &["livre audio", "audiobook", "librivox"]),
];

const DOCUMENTS: &[Rule] = &[
    ("histoire", &["history", "histoire"]),
    ("sciences", &["science", "research", "recherche"]),
    ("politique", &["politic", "government", "gouvernement"]),
    ("droit", &["law", "droit", "legal", "juridique"]),
    (
        "education",
        &[
            "education",
            "éducation",
            "course",
            "cours",
            "manual",
            "manuel",
        ],
    ),
    (
        "technique",
        &[
            "technical",
            "technique",
            "engineering",
            "computer",
            "informatique",
        ],
    ),
    ("art", &["art", "design", "architecture"]),
    ("sante", &["health", "santé", "medic", "médec"]),
];

const GAMES: &[Rule] = &[
    (
        "action",
        &["action", "shooter", "fps", "platform", "plateforme"],
    ),
    ("aventure", &["adventure", "aventure"]),
    (
        "strategie",
        &["strategy", "stratégie", "rts", "4x", "tactic"],
    ),
    ("rpg", &["rpg", "role-playing", "jeu de rôle"]),
    ("course", &["racing", "course", "kart"]),
    ("sport", &["sport", "football", "soccer"]),
    ("reflexion", &["puzzle", "réflexion", "logic"]),
    ("simulation", &["simulation", "sandbox", "management"]),
];

const SOFTWARE: &[Rule] = &[
    (
        "bureautique",
        &["office", "bureautique", "productivity", "text editor"],
    ),
    (
        "multimedia",
        &["multimedia", "multimédia", "video", "audio", "media player"],
    ),
    (
        "graphisme",
        &["graphics", "graphisme", "3d", "image", "photo", "design"],
    ),
    (
        "developpement",
        &[
            "development",
            "développement",
            "programming",
            "ide",
            "compiler",
        ],
    ),
    (
        "systeme",
        &["system", "système", "utility", "utilitaire", "driver"],
    ),
    (
        "internet",
        &[
            "internet",
            "browser",
            "navigateur",
            "network",
            "réseau",
            "email",
        ],
    ),
    (
        "securite",
        &[
            "security",
            "sécurité",
            "antivirus",
            "encryption",
            "chiffrement",
        ],
    ),
];

/// Les genres connus d'une catégorie, dans l'ordre d'affichage.
pub fn rules(category: Category) -> &'static [Rule] {
    match category {
        Category::Film | Category::Series => SCREEN,
        Category::Music => MUSIC,
        Category::Book => BOOKS,
        Category::Document => DOCUMENTS,
        Category::Game => GAMES,
        Category::Software => SOFTWARE,
        Category::Image | Category::Other => &[],
    }
}

pub fn is_known(category: Category, genre: &str) -> bool {
    rules(category).iter().any(|(slug, _)| *slug == genre)
}

/// Genres d'une fiche, d'après ses étiquettes et son champ `genres`.
pub fn genres_of(body: &ListingBody) -> Vec<&'static str> {
    let mut hay: Vec<String> = body.tags.iter().map(|t| t.to_lowercase()).collect();
    if let Some(g) = body.details.get("genres") {
        hay.extend(g.split([',', ';', '/']).map(|p| p.trim().to_lowercase()));
    }
    rules(body.category)
        .iter()
        .filter(|(_, words)| hay.iter().any(|h| words.iter().any(|w| matches(h, w))))
        .map(|(slug, _)| *slug)
        .collect()
}

/// Mot court (« rap », « war ») : mot entier ; mot long : début de mot suffit.
fn matches(hay: &str, word: &str) -> bool {
    hay.match_indices(word).any(|(i, _)| {
        let before = hay[..i]
            .chars()
            .next_back()
            .map_or(true, |c| !c.is_alphanumeric());
        let after = hay[i + word.len()..]
            .chars()
            .next()
            .map_or(true, |c| !c.is_alphanumeric());
        before && (after || word.chars().count() >= 5)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn body(category: Category, tags: &[&str], genres: Option<&str>) -> ListingBody {
        ListingBody {
            version: crate::listing::FORMAT_VERSION,
            category,
            title: "x".into(),
            year: None,
            description: String::new(),
            tags: tags.iter().map(|t| (*t).into()).collect(),
            details: genres
                .map(|g| BTreeMap::from([("genres".into(), g.into())]))
                .unwrap_or_default(),
            external_ids: BTreeMap::new(),
            size_bytes: 0,
            magnet: None,
            image_hex: None,
            licence: String::new(),
            publisher: String::new(),
            publisher_name: String::new(),
            published_at: 0,
        }
    }

    #[test]
    fn genres_d_un_film() {
        let b = body(
            Category::Film,
            &["animation", "Horror"],
            Some("Sci-Fi, Comedy"),
        );
        assert_eq!(
            genres_of(&b),
            ["animation", "comedie", "horreur", "science_fiction"]
        );
    }

    #[test]
    fn whole_short_words() {
        assert_eq!(
            genres_of(&body(Category::Music, &["rap"], None)),
            ["hip_hop"]
        );
        assert!(genres_of(&body(Category::Music, &["trapeze"], None)).is_empty());
        assert!(genres_of(&body(Category::Film, &["software"], None)).is_empty());
        assert_eq!(
            genres_of(&body(Category::Film, &["documentaries"], None)),
            ["documentaire"]
        );
    }
}
