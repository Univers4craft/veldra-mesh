//! Réglages de l'utilisateur (hors secrets), dans `settings.json`.
//!
//! Le service les lit et les applique (dossier et débits des téléchargements,
//! cache) ; le client les lit pour l'apparence. Les clés d'API, elles, vont
//! dans le trousseau du système, jamais dans ce fichier.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::network::NetworkSettings;
use crate::sources::{sanitize_shares, CatalogueSources, SharedFolder};
use crate::{fsutil, paths};

pub const CACHE_MIN_MB: u32 = 400;
/// Plafond absolu (64 To) ; le vrai plafond dépend du disque, voir
/// [`cache_ceiling_mb`].
pub const CACHE_MAX_MB: u32 = 64 * 1024 * 1024;
/// Part du disque toujours laissée libre quand on agrandit l'espace des fiches.
pub const CACHE_DISK_RESERVE_PERCENT: u64 = 20;
/// Téléchargements actifs en même temps ; les suivants attendent leur tour.
pub const MAX_ACTIVE_RANGE: (u8, u8) = (1, 20);
/// Place à toujours laisser libre sur le disque des téléchargements (Go).
pub const DISK_RESERVE_RANGE: (u8, u8) = (1, 50);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// « sombre », « clair » ou « systeme ».
    pub theme: String,
    /// « bleu », « turquoise », « violet », « rose », « orange », « vert ».
    pub accent: String,
    /// « confortable » ou « compacte ».
    pub density: String,
    /// « normal » ou « grand ».
    pub text_size: String,
    pub animations: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: "sombre".into(),
            accent: "bleu".into(),
            density: "confortable".into(),
            text_size: "normal".into(),
            animations: true,
        }
    }
}

/// Réglages > Affichage.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    /// Le bouton Agrandir met la fenêtre en vrai plein écran (barre des
    /// tâches du système cachée).
    pub true_fullscreen: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub download_dir: PathBuf,
    /// Limites en Ko/s ; 0 = illimité.
    pub download_limit_kib: u32,
    pub upload_limit_kib: u32,
    /// Place réservée aux fiches du catalogue, en Mo.
    pub cache_limit_mb: u32,
    /// Ancien réglage en Go, lu une fois puis converti en Mo.
    #[serde(skip_serializing)]
    pub cache_limit_gb: Option<u8>,
    pub max_active_downloads: u8,
    pub disk_reserve_gb: u8,
    /// Met en pause (une seule fois) un téléchargement qui contient un
    /// exécutable alors que sa fiche n'est ni « Logiciel » ni « Jeu ».
    pub pause_executables: bool,
    pub start_with_pc: bool,
    pub hide_adult: bool,
    pub appearance: Appearance,
    pub display: Display,
    pub sources: CatalogueSources,
    pub shares: Vec<SharedFolder>,
    pub network: NetworkSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            download_dir: default_download_dir(),
            download_limit_kib: 0,
            upload_limit_kib: 0,
            cache_limit_mb: CACHE_MIN_MB,
            cache_limit_gb: None,
            max_active_downloads: 4,
            disk_reserve_gb: 2,
            pause_executables: true,
            // La version portable ne s'inscrit pas au démarrage du PC
            // (activable dans les réglages).
            start_with_pc: !paths::is_portable(),
            hide_adult: true,
            appearance: Appearance::default(),
            display: Display::default(),
            sources: CatalogueSources::default(),
            shares: Vec::new(),
            network: NetworkSettings::default(),
        }
    }
}

const THEMES: [&str; 3] = ["sombre", "clair", "systeme"];
const ACCENTS: [&str; 6] = ["bleu", "turquoise", "violet", "rose", "orange", "vert"];
const DENSITIES: [&str; 2] = ["confortable", "compacte"];
const TEXT_SIZES: [&str; 2] = ["normal", "grand"];
/// 1 Go/s : au-delà, une limite n'a plus de sens.
const MAX_LIMIT_KIB: u32 = 1024 * 1024;

impl Settings {
    /// Sources réellement lues : celles de contenu X sont coupées tant que
    /// le contenu X est masqué.
    pub fn active_sources(&self) -> CatalogueSources {
        let mut sources = self.sources.clone();
        if self.hide_adult {
            for c in sources.custom.iter_mut().filter(|c| c.adult) {
                c.enabled = false;
            }
        }
        sources
    }

    pub fn load() -> Self {
        std::fs::read(path())
            .ok()
            .and_then(|raw| serde_json::from_slice::<Settings>(&raw).ok())
            .map(Settings::sanitized)
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        fsutil::write_private(&path(), &json)
    }

    /// Ramène toute valeur hors des choix permis à sa valeur par défaut :
    /// le fichier peut avoir été modifié à la main.
    pub fn sanitized(mut self) -> Self {
        let d = Appearance::default();
        let a = &mut self.appearance;
        let keep = |v: &mut String, allowed: &[&str], def: &str| {
            if !allowed.contains(&v.as_str()) {
                *v = def.into();
            }
        };
        keep(&mut a.theme, &THEMES, &d.theme);
        keep(&mut a.accent, &ACCENTS, &d.accent);
        keep(&mut a.density, &DENSITIES, &d.density);
        keep(&mut a.text_size, &TEXT_SIZES, &d.text_size);
        if let Some(gb) = self.cache_limit_gb.take() {
            self.cache_limit_mb = u32::from(gb) * 1024;
        }
        self.cache_limit_mb = self.cache_limit_mb.clamp(CACHE_MIN_MB, CACHE_MAX_MB);
        self.max_active_downloads = self
            .max_active_downloads
            .clamp(MAX_ACTIVE_RANGE.0, MAX_ACTIVE_RANGE.1);
        self.disk_reserve_gb = self
            .disk_reserve_gb
            .clamp(DISK_RESERVE_RANGE.0, DISK_RESERVE_RANGE.1);
        self.download_limit_kib = self.download_limit_kib.min(MAX_LIMIT_KIB);
        self.upload_limit_kib = self.upload_limit_kib.min(MAX_LIMIT_KIB);
        self.sources = self.sources.sanitized();
        self.shares = sanitize_shares(self.shares);
        self.network = self.network.sanitized();
        if self.download_dir.as_os_str().is_empty() || !self.download_dir.is_absolute() {
            self.download_dir = default_download_dir();
        }
        self
    }
}

fn path() -> PathBuf {
    paths::data_dir().join("settings.json")
}

/// Dossier des téléchargements par défaut. `VELDRA_TELECHARGEMENTS` le
/// remplace (image Docker : volume `/telechargements`).
pub fn default_download_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("VELDRA_TELECHARGEMENTS")
        .map(PathBuf::from)
        .filter(|d| d.is_absolute())
    {
        return dir;
    }
    dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("Veldra")
}

/// Espace le plus grand qu'on peut réserver aux fiches, en Mo : la place
/// libre du disque, plus ce que les fiches occupent déjà, moins une réserve
/// de 20 % du disque. Jamais moins que le minimum.
pub fn cache_ceiling_mb(free_bytes: u64, total_bytes: u64, used_bytes: u64) -> u32 {
    let reserve = total_bytes / 100 * CACHE_DISK_RESERVE_PERCENT;
    let room = free_bytes
        .saturating_add(used_bytes)
        .saturating_sub(reserve);
    let mb = u32::try_from(room / (1024 * 1024)).unwrap_or(u32::MAX);
    mb.clamp(CACHE_MIN_MB, CACHE_MAX_MB)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plafond_selon_le_disque() {
        const GB: u64 = 1024 * 1024 * 1024;
        // Disque de 1 To avec 800 Go libres : 200 Go restent en réserve.
        assert_eq!(cache_ceiling_mb(800 * GB, 1000 * GB, 0), 600 * 1024);
        // Ce que les fiches occupent déjà compte comme disponible.
        assert_eq!(cache_ceiling_mb(800 * GB, 1000 * GB, 10 * GB), 610 * 1024);
        // Disque presque plein : on garde le minimum.
        assert_eq!(cache_ceiling_mb(GB, 1000 * GB, 0), CACHE_MIN_MB);
    }

    #[test]
    fn valeurs_hors_limites_corrigees() {
        let mut s = Settings {
            cache_limit_mb: u32::MAX,
            ..Settings::default()
        };
        s.appearance.theme = "<script>".into();
        s.download_dir = PathBuf::from("relatif");
        let s = s.sanitized();
        assert_eq!(s.cache_limit_mb, CACHE_MAX_MB);
        let s = Settings {
            max_active_downloads: 0,
            disk_reserve_gb: 200,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!((s.max_active_downloads, s.disk_reserve_gb), (1, 50));
        assert_eq!(s.appearance.theme, "sombre");
        assert!(s.download_dir.is_absolute());
    }

    #[test]
    fn fichier_partiel_complete_par_defaut() {
        let s: Settings = serde_json::from_str(r#"{"cache_limit_mb": 500}"#).unwrap();
        assert_eq!(s.cache_limit_mb, 500);
        assert!(s.start_with_pc);
    }

    #[test]
    fn ancien_reglage_en_go_converti() {
        let s: Settings = serde_json::from_str(r#"{"cache_limit_gb": 3}"#).unwrap();
        let s = s.sanitized();
        assert_eq!(s.cache_limit_mb, 3 * 1024);
        assert_eq!(s.cache_limit_gb, None);
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("cache_limit_gb"));
    }
}
