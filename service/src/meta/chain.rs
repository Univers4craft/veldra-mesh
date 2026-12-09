//! Plusieurs sources pour une même fiche : on interroge la principale, puis
//! les suivantes tant qu'il manque l'image (et le résumé, quand la
//! catégorie en a). Chaque source ajoute ce qui manque sans rien écraser.
//!
//! Erreurs : seule la source principale compte. Si elle n'a pas répondu et
//! qu'aucune autre n'a trouvé, la fiche sera retentée au prochain passage ;
//! une source d'appoint en panne ne bloque jamais le catalogue.

use super::Info;

pub struct Chain {
    infos: Vec<Info>,
    primary_error: Option<anyhow::Error>,
    want_overview: bool,
}

impl Chain {
    /// `want_overview` : la catégorie attend un résumé (livres, logiciels,
    /// jeux) et pas seulement une image (musique).
    pub fn new(want_overview: bool) -> Self {
        Self {
            infos: Vec::new(),
            primary_error: None,
            want_overview,
        }
    }

    pub fn add(&mut self, result: anyhow::Result<Option<Info>>, primary: bool) {
        match result {
            Ok(Some(info)) => self.infos.push(info),
            Ok(None) => {}
            Err(e) if primary => self.primary_error = Some(e),
            Err(_) => {}
        }
    }

    /// Titre de la première trouvaille, pour chercher les autres sources
    /// sous le nom officiel plutôt que sous le nom du fichier.
    pub fn title(&self) -> Option<&str> {
        self.infos.first().map(|i| i.title.as_str())
    }

    pub fn has_image(&self) -> bool {
        self.infos.iter().any(|i| i.image_url.is_some())
    }

    /// Plus rien à demander : image et, si besoin, résumé trouvés.
    pub fn done(&self) -> bool {
        let image = self.infos.iter().any(|i| i.image_url.is_some());
        let overview = self.infos.iter().any(|i| !i.overview.trim().is_empty());
        image && (overview || !self.want_overview)
    }

    pub fn finish(self) -> anyhow::Result<Vec<Info>> {
        match (self.infos.is_empty(), self.primary_error) {
            (true, Some(e)) => Err(e),
            _ => Ok(self.infos),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_fallback_has_no_effect() {
        let mut c = Chain::new(true);
        c.add(Err(anyhow::anyhow!("panne")), false);
        c.add(Ok(None), true);
        assert!(c.finish().unwrap().is_empty());

        let mut c = Chain::new(true);
        c.add(Err(anyhow::anyhow!("panne")), true);
        assert!(c.finish().is_err());

        let mut c = Chain::new(true);
        c.add(Err(anyhow::anyhow!("panne")), true);
        c.add(
            Ok(Some(Info {
                image_url: Some("https://x".into()),
                ..Info::default()
            })),
            false,
        );
        assert!(!c.done());
        assert_eq!(c.finish().unwrap().len(), 1);
    }
}
