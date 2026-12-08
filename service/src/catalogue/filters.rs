//! Filtres avancés du catalogue (panneau « Filtres ») : taille, origine,
//! ancienneté, éditeur, mots exclus, et tout ce qui se lit dans le nom du
//! torrent (qualité, langue, codec, source, son, HDR, épisode ou saison).
//!
//! Les valeurs reçues du client ne vont jamais dans le SQL : chaque option
//! est une clé connue qui renvoie des motifs fixes, passés en paramètres.

use rusqlite::types::Value;
use serde::Deserialize;

/// Ce qui est lu dans le nom ou la licence passe par `fiche_search` (nom
/// du torrent en minuscules, résumé présent, licence et mots-clés), rempli
/// à l'ajout de chaque fiche : jamais la fiche entière, image comprise.
const IN_SEARCH: &str = "f.id IN (SELECT id FROM fiche_search WHERE";

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Advanced {
    pub size_min_mb: Option<u64>,
    pub size_max_mb: Option<u64>,
    /// « archive », « pair », « moi », « perso ».
    pub origins: Vec<String>,
    /// « moi » : seulement mes fiches (mes partages) ; « autres » : toutes
    /// sauf les miennes ; absent : tout.
    pub owner: Option<String>,
    pub with_image: bool,
    pub with_description: bool,
    /// Ajoutées depuis moins de N jours.
    pub added_days: Option<u32>,
    /// Une partie du pseudo de l'éditeur.
    pub publisher: String,
    /// Clés exactes de partageurs (Chaînes suivies), 200 au plus.
    pub publisher_keys: Vec<String>,
    /// Fiches précises (« À voir plus tard »), 500 au plus. Une fiche
    /// remplacée depuis par une nouvelle version est suivie jusqu'à elle.
    pub ids: Vec<String>,
    /// Mots à exclure du titre, séparés par des espaces.
    pub exclude: String,
    pub quality: Vec<String>,
    pub language: Vec<String>,
    pub codec: Vec<String>,
    pub source: Vec<String>,
    pub audio: Vec<String>,
    pub hdr: Vec<String>,
    /// « episode » ou « saison ».
    pub kind: Option<String>,
    pub licence: Vec<String>,
}

/// Motifs (LIKE, en minuscules) de chaque option lue dans le nom.
fn patterns(group: &str, key: &str) -> &'static [&'static str] {
    match (group, key) {
        ("quality", "2160p") => &["%2160p%", "%4k%", "%uhd%"],
        ("quality", "1080p") => &["%1080p%", "%1080i%"],
        ("quality", "720p") => &["%720p%"],
        ("quality", "sd") => &["%480p%", "%576p%", "%dvdrip%", "%xvid%"],
        ("language", "vf") => &[
            "%french%",
            "% vff%",
            "%.vff%",
            "%truefrench%",
            "% vf %",
            "%.vf.%",
        ],
        ("language", "vfq") => &["%vfq%", "%quebec%"],
        ("language", "multi") => &["%multi%"],
        ("language", "vostfr") => &["%vostfr%", "%subfrench%"],
        ("language", "vo") => &["%english%", "% vo %", "%.vo.%"],
        ("codec", "x265") => &["%x265%", "%hevc%", "%h265%", "%h.265%"],
        ("codec", "x264") => &["%x264%", "%h264%", "%h.264%", "%avc%"],
        ("codec", "av1") => &["%av1%"],
        ("source", "bluray") => &["%bluray%", "%blu-ray%", "%bdrip%", "%brrip%", "%remux%"],
        ("source", "web") => &["%web-dl%", "%webdl%", "%webrip%", "%.web.%", "% web %"],
        ("source", "hdtv") => &["%hdtv%", "%tvrip%"],
        ("source", "dvd") => &["%dvdrip%", "%dvd%"],
        ("audio", "atmos") => &["%atmos%"],
        ("audio", "dts") => &["%dts%"],
        ("audio", "51") => &["%5.1%", "%ddp5%", "%dd5%", "%ac3%"],
        ("audio", "aac") => &["%aac%"],
        ("audio", "flac") => &["%flac%"],
        ("audio", "mp3") => &["%mp3%"],
        ("hdr", "hdr") => &["%hdr%"],
        ("hdr", "dv") => &["%dolby vision%", "%.dv.%", "% dv %", "%dovi%"],
        ("hdr", "10bit") => &["%10bit%", "%10-bit%"],
        _ => &[],
    }
}

fn licence_patterns(key: &str) -> &'static [&'static str] {
    match key {
        "domaine" => &[
            "%domaine public%",
            "%public domain%",
            "%publicdomain%",
            "%pdm%",
        ],
        "cc" => &[
            "%creative commons%",
            "%cc-by%",
            "%cc by%",
            "%cc0%",
            "%creativecommons%",
        ],
        "libre" => &["%gpl%", "%mit%", "%apache%", "%libre%", "%free%"],
        _ => &[],
    }
}

/// Ajoute les conditions de `a` à la requête.
pub fn push(a: &Advanced, now: u64, filters: &mut Vec<String>, args: &mut Vec<Value>) {
    if let Some(min) = a.size_min_mb {
        filters.push("f.size_bytes >= ?".into());
        args.push((min.saturating_mul(1024 * 1024) as i64).into());
    }
    if let Some(max) = a.size_max_mb.filter(|m| *m > 0) {
        filters.push("f.size_bytes <= ?".into());
        args.push((max.saturating_mul(1024 * 1024) as i64).into());
    }
    let origins: Vec<String> = a
        .origins
        .iter()
        .filter_map(|o| match o.as_str() {
            "archive" | "pair" | "moi" => Some(format!("f.origin = '{o}'")),
            "perso" => Some("f.origin NOT IN ('archive', 'pair', 'moi')".into()),
            _ => None,
        })
        .collect();
    if !origins.is_empty() {
        filters.push(format!("({})", origins.join(" OR ")));
    }
    if a.with_image {
        filters.push(
            "(f.has_image OR EXISTS (SELECT 1 FROM complements c WHERE c.fiche_id = f.id
              AND json_extract(c.json, '$.image_hex') IS NOT NULL))"
                .into(),
        );
    }
    if a.with_description {
        filters.push(format!("{IN_SEARCH} has_desc)"));
    }
    if let Some(days) = a.added_days.filter(|d| *d > 0) {
        filters.push("f.added_at >= ?".into());
        args.push((now.saturating_sub(u64::from(days) * 86_400) as i64).into());
    }
    let publisher = a.publisher.trim();
    if !publisher.is_empty() {
        filters.push("f.publisher_name LIKE ? ESCAPE '\\'".into());
        args.push(format!("%{}%", escape_like(publisher)).into());
    }
    let keys: Vec<&String> = a
        .publisher_keys
        .iter()
        .filter(|k| super::masked::is_key(k))
        .take(200)
        .collect();
    if !a.publisher_keys.is_empty() {
        if keys.is_empty() {
            filters.push("0".into());
        } else {
            filters.push(format!(
                "f.publisher IN ({})",
                vec!["?"; keys.len()].join(", ")
            ));
            args.extend(keys.into_iter().map(|k| Value::from(k.clone())));
        }
    }
    let ids: Vec<&String> = a
        .ids
        .iter()
        .filter(|id| {
            (1..=128).contains(&id.len())
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
        .take(500)
        .collect();
    if !a.ids.is_empty() {
        if ids.is_empty() {
            filters.push("0".into());
        } else {
            let marks = vec!["?"; ids.len()].join(", ");
            filters.push(format!(
                "(f.id IN ({marks}) OR f.id IN (SELECT new_id FROM fiche_moves WHERE old_id IN ({marks})))"
            ));
            for _ in 0..2 {
                args.extend(ids.iter().map(|id| Value::from((*id).clone())));
            }
        }
    }
    for word in a.exclude.split_whitespace().take(10) {
        filters.push("f.title NOT LIKE ? ESCAPE '\\'".into());
        args.push(format!("%{}%", escape_like(word)).into());
    }
    for (group, keys) in [
        ("quality", &a.quality),
        ("language", &a.language),
        ("codec", &a.codec),
        ("source", &a.source),
        ("audio", &a.audio),
        ("hdr", &a.hdr),
    ] {
        any_of(keys, |k| patterns(group, k), "name", filters, args);
    }
    any_of(&a.licence, licence_patterns, "licence", filters, args);
    const EPISODE: &str = "name GLOB '*s[0-9][0-9]e[0-9][0-9]*'";
    match a.kind.as_deref() {
        Some("episode") => filters.push(format!("{IN_SEARCH} {EPISODE})")),
        Some("saison") => filters.push(format!(
            "f.category = 'serie' AND NOT {IN_SEARCH} {EPISODE})"
        )),
        _ => {}
    }
}

/// Une condition « l'un des motifs de l'une des options choisies ».
fn any_of(
    keys: &[String],
    lookup: impl Fn(&str) -> &'static [&'static str],
    column: &str,
    filters: &mut Vec<String>,
    args: &mut Vec<Value>,
) {
    let mut parts = Vec::new();
    for key in keys.iter().take(20) {
        for p in lookup(key) {
            parts.push(format!("{column} LIKE ?"));
            args.push((*p).to_owned().into());
        }
    }
    if !parts.is_empty() {
        filters.push(format!("{IN_SEARCH} {})", parts.join(" OR ")));
    }
}

fn escape_like(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// « Afficher › Mes fiches / Les autres ». Une fiche est à moi si elle est
/// publiée sur ce PC (`origin = 'moi'`) ou signée d'une de mes clés `own` :
/// mes fiches revenues par les pairs (autre PC, ancienne installation,
/// seedbox) ont `origin = 'pair'` et passaient avant dans « Les autres ».
pub fn push_owner(a: &Advanced, own: &[String], filters: &mut Vec<String>, args: &mut Vec<Value>) {
    let keys = vec!["?"; own.len()].join(", ");
    match a.owner.as_deref() {
        Some("moi") if own.is_empty() => filters.push("f.origin = 'moi'".into()),
        Some("moi") => filters.push(format!("(f.origin = 'moi' OR f.publisher IN ({keys}))")),
        Some("autres") if own.is_empty() => filters.push("f.origin != 'moi'".into()),
        Some("autres") => {
            filters.push(format!("f.origin != 'moi' AND f.publisher NOT IN ({keys})"))
        }
        _ => return,
    }
    args.extend(own.iter().map(|k| Value::from(k.clone())));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_inconnues_ignorees() {
        let a = Advanced {
            quality: vec!["1080p".into(), "'; DROP TABLE fiches; --".into()],
            origins: vec!["pair".into(), "x' OR 1=1".into()],
            ..Advanced::default()
        };
        let (mut f, mut args) = (Vec::new(), Vec::new());
        push(&a, 0, &mut f, &mut args);
        assert_eq!(f.len(), 2);
        assert!(f.iter().all(|c| !c.contains("DROP") && !c.contains("1=1")));
        assert_eq!(args.len(), 2); // les deux motifs de 1080p
    }

    #[test]
    fn mes_fiches_ou_les_autres() {
        let cond = |owner: Option<&str>| {
            let a = Advanced {
                owner: owner.map(Into::into),
                ..Advanced::default()
            };
            let (mut f, mut args) = (Vec::new(), Vec::new());
            push(&a, 0, &mut f, &mut args);
            assert!(f.is_empty() && args.is_empty());
            push_owner(&a, &[], &mut f, &mut args);
            assert!(args.is_empty());
            f
        };
        assert_eq!(cond(Some("moi")), ["f.origin = 'moi'"]);
        assert_eq!(cond(Some("autres")), ["f.origin != 'moi'"]);
        assert!(cond(None).is_empty());
        assert!(cond(Some("x' OR 1=1")).is_empty());
        // Avec mes clés : mes fiches revenues des pairs comptent comme miennes.
        let a = Advanced {
            owner: Some("autres".into()),
            ..Advanced::default()
        };
        let (mut f, mut args) = (Vec::new(), Vec::new());
        push_owner(&a, &["k1".into(), "k2".into()], &mut f, &mut args);
        assert_eq!(f, ["f.origin != 'moi' AND f.publisher NOT IN (?, ?)"]);
        assert_eq!(args.len(), 2);
    }

    #[test]
    fn fiches_precises() {
        let a = Advanced {
            ids: vec!["abc123".into(), "x' OR 1=1".into()],
            ..Advanced::default()
        };
        let (mut f, mut args) = (Vec::new(), Vec::new());
        push(&a, 0, &mut f, &mut args);
        assert_eq!(f.len(), 1);
        assert!(f[0].contains("fiche_moves"));
        assert_eq!(args.len(), 2);
        let none = Advanced {
            ids: vec!["x' OR 1=1".into()],
            ..Advanced::default()
        };
        let (mut f, mut args) = (Vec::new(), Vec::new());
        push(&none, 0, &mut f, &mut args);
        assert_eq!(f, ["0"]);
    }
}
