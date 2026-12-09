//! Notifications de l'accueil (barre des tâches) : un épisode suivi est
//! arrivé, une demande est disponible, un objectif de partage est atteint…
//! Le service garde le code de chaque notification et ses valeurs ;
//! l'interface les traduit (`notif.<kind>` dans les langues).
//!
//! N'importe quel module du service peut en ajouter avec [`push`].

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::import::text::now;

/// Notifications gardées au plus : les plus anciennes s'effacent.
const KEEP: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Notice {
    pub id: u64,
    /// Date (secondes depuis 1970).
    pub at: u64,
    /// Code traduit par l'interface : « episode », « demande_dispo »…
    pub kind: String,
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    /// Où mène un clic : « fiche:<id> », « #telechargements », « app:goals ».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default)]
    pub read: bool,
}

pub struct Notices {
    list: Mutex<Vec<Notice>>,
    file: Option<PathBuf>,
}

static GLOBAL: OnceLock<Arc<Notices>> = OnceLock::new();

/// Ajoute une notification (rien si le service n'a pas encore ouvert la liste).
///
/// `kind` : code court en minuscules ; `vars` : valeurs insérées dans le
/// texte traduit ; `link` : destination d'un clic (voir [`Notice::link`]).
pub fn push(kind: &str, vars: &[(&str, &str)], link: Option<&str>) {
    if let Some(n) = GLOBAL.get() {
        n.add(kind, vars, link);
    }
}

impl Notices {
    /// Ouvre la liste gardée sur le disque et en fait la liste du service.
    pub fn open(file: PathBuf) -> Arc<Self> {
        let list = std::fs::read(&file)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        let notices = Arc::new(Self {
            list: Mutex::new(list),
            file: Some(file),
        });
        let _ = GLOBAL.set(notices.clone());
        notices
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            list: Mutex::default(),
            file: None,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Notice>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn add(&self, kind: &str, vars: &[(&str, &str)], link: Option<&str>) {
        let mut list = self.lock();
        let id = list.iter().map(|n| n.id).max().unwrap_or(0) + 1;
        list.push(Notice {
            id,
            at: now(),
            kind: kind.to_owned(),
            vars: vars
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.chars().take(300).collect()))
                .collect(),
            link: link.map(str::to_owned),
            read: false,
        });
        let excess = list.len().saturating_sub(KEEP);
        list.drain(..excess);
        self.save(&list);
    }

    /// Les plus récentes d'abord.
    pub fn all(&self) -> Vec<Notice> {
        let mut list = self.lock().clone();
        list.reverse();
        list
    }

    pub fn mark_all_read(&self) {
        let mut list = self.lock();
        list.iter_mut().for_each(|n| n.read = true);
        self.save(&list);
    }

    /// Retire une notification (`Some`) ou toutes (`None`).
    pub fn remove(&self, id: Option<u64>) {
        let mut list = self.lock();
        match id {
            Some(id) => list.retain(|n| n.id != id),
            None => list.clear(),
        }
        self.save(&list);
    }

    fn save(&self, list: &[Notice]) {
        if let (Some(file), Ok(json)) = (&self.file, serde_json::to_vec(list)) {
            super::write_file(file, &json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_read_and_remove() {
        let n = Notices::in_memory();
        n.add(
            "episode",
            &[("title", "Lupin"), ("episode", "S03E01")],
            Some("fiche:ab"),
        );
        n.add("fini", &[("name", "Film")], None);
        let all = n.all();
        assert_eq!(all[0].kind, "fini");
        assert_eq!(all[1].vars["episode"], "S03E01");
        assert!(all.iter().all(|x| !x.read));
        n.mark_all_read();
        assert!(n.all().iter().all(|x| x.read));
        n.remove(Some(all[0].id));
        assert_eq!(n.all().len(), 1);
        for _ in 0..(KEEP + 5) {
            n.add("x", &[], None);
        }
        assert_eq!(n.all().len(), KEEP);
    }
}
