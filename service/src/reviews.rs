//! Local API routes for the ratings and reviews of a listing
//! (`/v1/catalogue/fiche/{id}/avis`). The review is signed here, with the sharing
//! key of this PC, then passed to peers along with the rest of the catalogue
//! (see `catalogue::reviews` and `peers`).

use serde::Deserialize;
use serde_json::json;
use tiny_http::{Method, Request};
use veldra_core::review::{clean_text, ReviewBody, MAX_NAME, REVIEW_VERSION};

use crate::api::{body, internal, Reply, Services};

#[derive(Deserialize)]
struct Write {
    rating: u8,
    #[serde(default)]
    text: String,
    #[serde(default)]
    pseudo: String,
}

/// Response if the address is one of ours, otherwise `None`.
pub fn route(s: &Services, request: &mut Request, parts: &[&str]) -> Option<Reply> {
    let ["v1", "catalogue", "fiche", id, "avis"] = parts else {
        return None;
    };
    let method = request.method().clone();
    let me = s.review_key.public_key_hex();
    let reply = (|| {
        let id = s.readers.get().current_id(id).map_err(internal)?;
        crate::api::hidden_adult(s, &id)?;
        match method {
            Method::Get => {
                let board = s.readers.get().reviews_of(&id, &me).map_err(internal)?;
                Ok(json!(board))
            }
            Method::Post => {
                let w: Write = body(request)?;
                if !(1..=5).contains(&w.rating) {
                    return Err((400, "Choisissez une note de 1 à 5 étoiles.".into()));
                }
                write(s, &id, w.rating, clean_text(&w.text), &w.pseudo)
            }
            Method::Delete => {
                let name = s
                    .readers
                    .get()
                    .reviews_of(&id, &me)
                    .map_err(internal)?
                    .mine
                    .map(|m| m.author_name)
                    .unwrap_or_default();
                write(s, &id, 0, String::new(), &name)
            }
            _ => Err((405, "Méthode non prise en charge.".into())),
        }
    })();
    Some(reply)
}

/// Signs and stores the review (or its revocation), then returns the listing's reviews.
fn write(s: &Services, id: &str, rating: u8, text: String, pseudo: &str) -> Reply {
    let cat = s.catalogue.lock().map_err(internal)?;
    let Some(target) = cat.review_target(id).map_err(internal)? else {
        return Err((404, "Fiche introuvable.".into()));
    };
    let me = s.review_key.public_key_hex();
    // Two reviews in the same second: the second must still replace the first.
    let now = crate::import::text::now();
    let written_at = match cat.review_written_at(&target, &me).map_err(internal)? {
        Some(last) => now.max(last + 1),
        None => now,
    };
    let pseudo: String = pseudo.trim().chars().take(MAX_NAME).collect();
    let pseudo = pseudo.trim();
    let review = ReviewBody {
        version: REVIEW_VERSION,
        target,
        rating,
        text,
        author: me.clone(),
        author_name: if pseudo.is_empty() || pseudo.chars().any(char::is_control) {
            "Anonyme".into()
        } else {
            pseudo.to_owned()
        },
        written_at,
    }
    .sign(&s.review_key)
    .map_err(|e| (400, e.to_string()))?;
    cat.insert_review(&review, now, true)
        .map_err(|e| (400, e))?;
    // My rating weighs the most on the sharer's reputation.
    let _ = cat.refresh_reputation(now);
    let board = cat.reviews_of(id, &me).map_err(internal)?;
    Ok(json!(board))
}
