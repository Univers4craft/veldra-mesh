//! Catalogue lu directement, quand le service ne répond pas.
//!
//! Le catalogue est une base SQLite sur ce PC : en attendant que le service
//! revienne, la fenêtre l'ouvre en lecture seule pour que la grille, les
//! catégories, les genres, la recherche et les affiches restent là. Les
//! filtres avancés et le détail des fiches attendent le service.

use rusqlite::types::Value as SqlValue;
use rusqlite::{params_from_iter, Connection, OpenFlags, OptionalExtension};
use serde_json::{json, Value};
use veldra_core::catalogue_sql;
use veldra_core::genres;
use veldra_core::identity::fingerprint_of;
use veldra_core::listing::{Category, Listing};
use veldra_core::settings::Settings;

const PAGE_MAX: u32 = 96;

fn open() -> Result<Connection, String> {
    let path = veldra_core::paths::data_dir().join("catalogue.sqlite3");
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|_| "Catalogue illisible.".to_owned())
}

/// Même réponse que `/v1/catalogue/search`, sans les filtres avancés.
pub fn search(q: &Value) -> Result<Value, String> {
    let db = open()?;
    let text = |k: &str| q[k].as_str().unwrap_or_default().to_owned();
    let mut filters: Vec<String> = Vec::new();
    let mut args: Vec<SqlValue> = Vec::new();
    let terms: Vec<String> = text("query")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .take(8)
        .map(|t| format!("\"{t}\"*"))
        .collect();
    if !terms.is_empty() {
        filters.push("f.id IN (SELECT id FROM fiches_fts WHERE fiches_fts MATCH ?)".into());
        args.push(terms.join(" ").into());
    }
    for (key, op) in [("year_min", ">="), ("year_max", "<=")] {
        if let Some(y) = q[key].as_i64().filter(|y| (1800..=2100).contains(y)) {
            filters.push(format!("f.year {op} ?"));
            args.push(y.into());
        }
    }
    let settings = Settings::load();
    if settings.hide_adult {
        filters.push("f.adult = 0".into());
    }
    // Mêmes fiches que le service : torrents morts cachés, une seule carte
    // par fichier publié plusieurs fois, partageurs mal notés cachés (voir
    // `veldra_core::catalogue_sql`). Plus lent, mais les nombres sont les
    // mêmes qu'avec le service.
    filters.push(catalogue_sql::HIDE_DEAD.into());
    filters.push(catalogue_sql::hide_lesser());
    args.push(catalogue_sql::DOUBTFUL.into());
    if let Some(max) = catalogue_sql::hide_threshold(&settings.hide_publishers) {
        filters.push(format!("NOT {}", catalogue_sql::BELOW_SQL));
        args.push(max.into());
    }
    let counts = pairs(
        &db,
        &format!(
            "SELECT f.category, COUNT(*) FROM fiches f {} GROUP BY f.category",
            clause(&filters)
        ),
        &args,
    )?;

    let category = q["category"].as_str().and_then(Category::parse);
    let mut genre_counts = Vec::new();
    if let Some(cat) = category {
        filters.push("f.category = ?".into());
        args.push(cat.as_str().to_owned().into());
        let found: std::collections::HashMap<String, u32> = pairs(
            &db,
            &format!(
                "SELECT g.genre, COUNT(*) FROM fiche_genres g JOIN fiches f ON f.id = g.id {} GROUP BY g.genre",
                clause(&filters)
            ),
            &args,
        )?
        .into_iter()
        .collect();
        genre_counts = genres::rules(cat)
            .iter()
            .filter_map(|(slug, _)| found.get(*slug).map(|n| ((*slug).to_owned(), *n)))
            .collect();
        if let Some(g) = q["genre"].as_str().filter(|g| genres::is_known(cat, g)) {
            filters.push("f.id IN (SELECT id FROM fiche_genres WHERE genre = ?)".into());
            args.push(g.to_owned().into());
        }
    }
    let total = pairs(
        &db,
        &format!("SELECT '', COUNT(*) FROM fiches f {}", clause(&filters)),
        &args,
    )?
    .first()
    .map_or(0, |(_, n)| *n);
    let order = match q["sort"].as_str().unwrap_or_default() {
        "titre" => "f.title COLLATE NOCASE ASC",
        "titre_desc" => "f.title COLLATE NOCASE DESC",
        "annee" => "f.year IS NULL, f.year DESC, f.title COLLATE NOCASE",
        "annee_asc" => "f.year IS NULL, f.year ASC, f.title COLLATE NOCASE",
        "taille" => "f.size_bytes DESC",
        "taille_asc" => "f.size_bytes ASC",
        "ancien" => "f.published_at ASC, f.title COLLATE NOCASE",
        // Comme le service : date d'arrivée sur ce PC, puis ordre d'arrivée.
        _ => "f.added_at DESC, f.rowid DESC",
    };
    let limit = q["limit"]
        .as_u64()
        .unwrap_or(50)
        .clamp(1, u64::from(PAGE_MAX));
    let offset = q["offset"].as_u64().unwrap_or(0).min(1_000_000);
    let sql = format!(
        "SELECT f.id, f.category, f.title, f.year, f.subtitle, f.size_bytes, f.publisher,
                f.publisher_name, f.has_image, f.origin
         FROM fiches f {} ORDER BY {order} LIMIT {limit} OFFSET {offset}",
        clause(&filters)
    );
    let mut stmt = db.prepare(&sql).map_err(|e| e.to_string())?;
    let items: Vec<Value> = stmt
        .query_map(params_from_iter(args.iter()), |r| {
            let publisher: String = r.get(6)?;
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "category": r.get::<_, String>(1)?,
                "title": r.get::<_, String>(2)?,
                "year": r.get::<_, Option<u16>>(3)?,
                "subtitle": r.get::<_, Option<String>>(4)?,
                "size_bytes": r.get::<_, i64>(5)?,
                "publisher_name": r.get::<_, String>(7)?,
                "publisher_fingerprint": fingerprint(&publisher),
                "has_image": r.get::<_, bool>(8)?,
                "origin": r.get::<_, String>(9)?,
                "episode": null,
            }))
        })
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();
    Ok(
        json!({ "counts": counts, "genres": genre_counts, "total": total, "items": items, "offline": true }),
    )
}

/// Affiche d'une fiche (sans les compléments, qui attendent le service).
pub fn image(id: &str) -> Result<Value, String> {
    let db = open()?;
    // Contenu X masqué : pas d'image non plus.
    let hide = i64::from(Settings::load().hide_adult);
    let json: Option<String> = db
        .query_row(
            "SELECT json FROM fiches WHERE id = ?1 AND has_image = 1 AND NOT (?2 AND adult = 1)",
            rusqlite::params![id, hide],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let hex = json
        .and_then(|j| serde_json::from_str::<Listing>(&j).ok())
        .and_then(|f| f.body.image_hex);
    Ok(json!({ "image_hex": hex }))
}

fn clause(filters: &[String]) -> String {
    if filters.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", filters.join(" AND "))
    }
}

fn pairs(db: &Connection, sql: &str, args: &[SqlValue]) -> Result<Vec<(String, u32)>, String> {
    let mut stmt = db.prepare(sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params_from_iter(args.iter()), |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();
    Ok(rows)
}

fn fingerprint(publisher: &str) -> String {
    hex::decode(publisher)
        .ok()
        .and_then(|v| <[u8; 32]>::try_from(v).ok())
        .map(|k| fingerprint_of(&k))
        .unwrap_or_default()
}
