//! Several sources for the same listing: the main one is queried, then
//! the following ones as long as the image is missing (and the summary, when the
//! category has one). Each source adds what is missing without overwriting anything.
//!
//! Errors: only the main source counts. If it did not answer and
//! no other found anything, the listing will be retried on the next pass;
//! a failing backup source never blocks the catalogue.

use super::Info;

pub struct Chain {
    infos: Vec<Info>,
    primary_error: Option<anyhow::Error>,
    want_overview: bool,
}

impl Chain {
    /// `want_overview`: the category expects a summary (books, software,
    /// games) and not only an image (music).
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

    /// Title of the first find, to search the other sources
    /// under the official name rather than under the file name.
    pub fn title(&self) -> Option<&str> {
        self.infos.first().map(|i| i.title.as_str())
    }

    pub fn has_image(&self) -> bool {
        self.infos.iter().any(|i| i.image_url.is_some())
    }

    /// Nothing more to ask: image and, if needed, summary found.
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
