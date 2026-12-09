//! Jeu de fiches pour les tests du catalogue (œuvres libres, signées par une
//! clé jetable). Jamais compilé dans le service livré.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use veldra_core::listing::{Category, ListingBody, FORMAT_VERSION};
use veldra_core::Identity;

use crate::catalogue::Catalogue;

struct Item {
    category: Category,
    title: &'static str,
    year: Option<u16>,
    description: &'static str,
    tags: &'static [&'static str],
    details: &'static [(&'static str, &'static str)],
    size_mb: u64,
    licence: &'static str,
}

const ITEMS: &[Item] = &[
    Item { category: Category::Film, title: "Nosferatu", year: Some(1922), description: "Le comte Orlok, vampire des Carpates, quitte son château pour la ville de Wisborg. Chef-d'œuvre de l'expressionnisme allemand.", tags: &["horreur", "muet", "expressionnisme"], details: &[("realisation", "F. W. Murnau"), ("duree", "94 min"), ("genres", "Horreur, fantastique"), ("resolution", "1080p"), ("langues", "Muet"), ("sous_titres", "Français, anglais")], size_mb: 2_100, licence: "Domaine public" },
    Item { category: Category::Film, title: "Le Voyage dans la Lune", year: Some(1902), description: "Des savants embarquent dans un obus tiré par un canon géant vers la Lune. L'un des premiers films de science-fiction.", tags: &["science-fiction", "muet", "méliès"], details: &[("realisation", "Georges Méliès"), ("duree", "14 min"), ("genres", "Science-fiction"), ("resolution", "1080p"), ("langues", "Muet")], size_mb: 450, licence: "Domaine public" },
    Item { category: Category::Film, title: "Le Mécano de la General", year: Some(1926), description: "Pendant la guerre de Sécession, un mécanicien poursuit seul les espions qui lui ont volé sa locomotive.", tags: &["comédie", "muet", "aventure"], details: &[("realisation", "Buster Keaton, Clyde Bruckman"), ("duree", "67 min"), ("genres", "Comédie, aventure"), ("resolution", "1080p"), ("langues", "Muet")], size_mb: 1_600, licence: "Domaine public" },
    Item { category: Category::Film, title: "La Nuit des morts-vivants", year: Some(1968), description: "Sept personnes se barricadent dans une ferme de Pennsylvanie, assiégées par des morts revenus à la vie.", tags: &["horreur", "zombies"], details: &[("realisation", "George A. Romero"), ("duree", "96 min"), ("genres", "Horreur"), ("resolution", "1080p"), ("langues", "Anglais"), ("sous_titres", "Français")], size_mb: 2_400, licence: "Domaine public" },
    Item { category: Category::Film, title: "Big Buck Bunny", year: Some(2008), description: "Un gros lapin paisible se venge de trois rongeurs qui le harcèlent. Court métrage d'animation de la Blender Foundation.", tags: &["animation", "court métrage", "blender"], details: &[("realisation", "Sacha Goedegebure"), ("duree", "10 min"), ("genres", "Animation, comédie"), ("resolution", "2160p"), ("codec", "H.264")], size_mb: 680, licence: "CC BY 3.0" },
    Item { category: Category::Film, title: "Sintel", year: Some(2010), description: "Une jeune femme part à la recherche du bébé dragon qu'elle a recueilli. Court métrage de la Blender Foundation.", tags: &["animation", "fantasy", "blender"], details: &[("realisation", "Colin Levy"), ("duree", "15 min"), ("genres", "Animation, fantasy"), ("resolution", "1080p"), ("codec", "H.264")], size_mb: 520, licence: "CC BY 3.0" },
    Item { category: Category::Film, title: "Tears of Steel", year: Some(2012), description: "À Amsterdam, des scientifiques tentent de sauver le monde d'une invasion de robots. Effets visuels réalisés avec Blender.", tags: &["science-fiction", "court métrage", "blender"], details: &[("realisation", "Ian Hubert"), ("duree", "12 min"), ("genres", "Science-fiction"), ("resolution", "2160p"), ("langues", "Anglais")], size_mb: 740, licence: "CC BY 3.0" },
    Item { category: Category::Music, title: "Ghosts I–IV", year: Some(2008), description: "Album instrumental de 36 pistes, publié sous licence Creative Commons.", tags: &["instrumental", "ambient", "industriel"], details: &[("artiste", "Nine Inch Nails"), ("album", "Ghosts I–IV"), ("pistes", "36"), ("duree", "1 h 50"), ("genres", "Ambient, instrumental"), ("format", "FLAC")], size_mb: 780, licence: "CC BY-NC-SA 3.0" },
    Item { category: Category::Music, title: "Open Goldberg Variations", year: Some(2012), description: "Les Variations Goldberg de Bach au piano, enregistrées et partitions publiées dans le domaine public.", tags: &["classique", "piano", "bach"], details: &[("artiste", "Kimiko Ishizaka"), ("album", "Open Goldberg Variations"), ("pistes", "32"), ("genres", "Classique"), ("format", "FLAC")], size_mb: 510, licence: "CC0 (domaine public)" },
    Item { category: Category::Book, title: "Les Misérables", year: Some(1862), description: "Jean Valjean, ancien forçat, cherche la rédemption dans la France du XIXe siècle.", tags: &["roman", "classique", "hugo"], details: &[("auteur", "Victor Hugo"), ("format", "EPUB"), ("langues", "Français")], size_mb: 3, licence: "Domaine public" },
    Item { category: Category::Book, title: "Vingt mille lieues sous les mers", year: Some(1870), description: "Le professeur Aronnax embarque malgré lui à bord du Nautilus, le sous-marin du capitaine Nemo.", tags: &["aventure", "classique", "verne"], details: &[("auteur", "Jules Verne"), ("format", "EPUB"), ("langues", "Français")], size_mb: 2, licence: "Domaine public" },
    Item { category: Category::Book, title: "Free Culture", year: Some(2004), description: "Essai sur le droit d'auteur, la création et la culture à l'ère d'Internet.", tags: &["essai", "droit d'auteur"], details: &[("auteur", "Lawrence Lessig"), ("format", "PDF"), ("langues", "Anglais")], size_mb: 2, licence: "CC BY-NC 1.0" },
    Item { category: Category::Document, title: "Déclaration des droits de l'homme et du citoyen", year: Some(1789), description: "Texte fondamental de la Révolution française, en 17 articles.", tags: &["histoire", "droit"], details: &[("format", "PDF"), ("pages", "2"), ("langues", "Français")], size_mb: 1, licence: "Domaine public" },
    Item { category: Category::Software, title: "Blender", year: Some(2024), description: "Suite libre de création 3D : modélisation, animation, rendu, montage vidéo.", tags: &["3d", "animation", "libre"], details: &[("version", "4.2 LTS"), ("systemes", "Windows, Linux, macOS"), ("licence_logiciel", "GPL"), ("editeur", "Blender Foundation")], size_mb: 330, licence: "GPL" },
    Item { category: Category::Software, title: "VLC media player", year: Some(2024), description: "Lecteur multimédia libre qui lit presque tous les formats audio et vidéo.", tags: &["vidéo", "lecteur", "libre"], details: &[("version", "3.0.21"), ("systemes", "Windows, Linux, macOS"), ("licence_logiciel", "GPL"), ("editeur", "VideoLAN")], size_mb: 45, licence: "GPL" },
    Item { category: Category::Game, title: "SuperTuxKart", year: Some(2022), description: "Jeu de course de karts libre, avec mode en ligne et histoire.", tags: &["course", "multijoueur", "libre"], details: &[("studio", "Communauté SuperTuxKart"), ("plateformes", "Windows, Linux, macOS"), ("genres", "Course"), ("version", "1.4")], size_mb: 650, licence: "GPL" },
    Item { category: Category::Game, title: "0 A.D.", year: Some(2023), description: "Jeu de stratégie en temps réel historique, entièrement libre.", tags: &["stratégie", "histoire", "libre"], details: &[("studio", "Wildfire Games"), ("plateformes", "Windows, Linux, macOS"), ("genres", "Stratégie"), ("version", "Alpha 26")], size_mb: 1_900, licence: "GPL, CC BY-SA" },
    Item { category: Category::Image, title: "Apollo 11 : photos de la mission", year: Some(1969), description: "Sélection de photographies de la NASA prises pendant la mission Apollo 11.", tags: &["espace", "nasa", "photographie"], details: &[("auteur", "NASA"), ("format", "JPEG")], size_mb: 900, licence: "Domaine public" },
];

/// Remplit un catalogue de test et renvoie le nombre de fiches.
pub fn seed(catalogue: &Catalogue) -> Result<usize, String> {
    let key = Identity::generate();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    for (i, item) in ITEMS.iter().enumerate() {
        let body = ListingBody {
            version: FORMAT_VERSION,
            category: item.category,
            title: item.title.into(),
            year: item.year,
            description: item.description.into(),
            tags: item.tags.iter().map(|t| (*t).into()).collect(),
            details: item
                .details
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect::<BTreeMap<_, _>>(),
            external_ids: BTreeMap::new(),
            size_bytes: item.size_mb * 1024 * 1024,
            magnet: None,
            image_hex: None,
            licence: item.licence.into(),
            publisher: key.public_key_hex(),
            publisher_name: "Test".into(),
            // Écart d'une heure entre fiches pour un tri « récents » lisible.
            published_at: now - (i as u64) * 3_600,
        };
        let listing = body.sign(&key).map_err(|e| e.to_string())?;
        catalogue.insert(&listing, "archive")?;
    }
    Ok(ITEMS.len())
}
