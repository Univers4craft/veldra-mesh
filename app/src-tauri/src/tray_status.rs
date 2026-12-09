//! Ce qu'affiche l'icône de la barre : quelques chiffres lus sur l'API
//! locale du service, uniquement par des routes peu coûteuses (état en
//! mémoire, ou COUNT(*) sur une colonne indexée pour le catalogue).

use serde::de::DeserializeOwned;
use serde::Deserialize;
use veldra_core::interface::InterfacePrefs;
use veldra_core::local_api::{self, NetStatus};
use veldra_core::paths;

/// Langue des textes de la barre : français par défaut.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Fr,
    En,
}

impl Lang {
    /// Langue choisie dans l'interface : français, ou anglais pour les autres.
    pub fn detect() -> Self {
        match InterfacePrefs::load(&paths::interface_file()).locale {
            Some(l) if !l.starts_with("fr") => Lang::En,
            _ => Lang::Fr,
        }
    }

    pub fn pick(self, fr: &'static str, en: &'static str) -> &'static str {
        match self {
            Lang::Fr => fr,
            Lang::En => en,
        }
    }
}

/// État du réseau et des téléchargements, relu à chaque passage.
#[derive(Default)]
pub struct Live {
    pub net: NetStatus,
    pub downloads: usize,
    /// « aucun », « actif » ou « coupe » (voir `/v1/vpn`).
    pub vpn: String,
}

/// État du catalogue, relu moins souvent.
#[derive(Default, Deserialize)]
pub struct Catalogue {
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub import: Import,
}

#[derive(Default, Deserialize)]
pub struct Import {
    #[serde(default)]
    pub running: bool,
}

#[derive(Deserialize)]
struct Torrent {
    state: String,
}

#[derive(Deserialize)]
struct Vpn {
    state: String,
}

fn get<T: DeserializeOwned>(path: &str) -> Option<T> {
    let raw = local_api::request("GET", path, None).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// `None` si le service ne répond pas.
pub fn fetch_live() -> Option<Live> {
    let net = local_api::fetch_status().ok()?;
    let downloads = get::<Vec<Torrent>>("/v1/torrents")
        .unwrap_or_default()
        .iter()
        .filter(|t| matches!(t.state.as_str(), "actif" | "metadonnees" | "demarrage"))
        .count();
    let vpn = get::<Vpn>("/v1/vpn").map(|v| v.state).unwrap_or_default();
    Some(Live {
        net,
        downloads,
        vpn,
    })
}

pub fn fetch_catalogue() -> Option<Catalogue> {
    get("/v1/catalogue/sources")
}

/// Les quatre lignes d'information du menu.
pub fn lines(live: &Live, cat: Option<&Catalogue>, lang: Lang) -> [String; 4] {
    let listings = match cat {
        None => lang.pick("Catalogue : …", "Catalogue: …").to_owned(),
        Some(c) => {
            let n = number(c.total, lang);
            let busy = if c.import.running {
                lang.pick(" (mise à jour…)", " (updating…)")
            } else {
                ""
            };
            match lang {
                Lang::Fr => format!("Catalogue : {n} fiches{busy}"),
                Lang::En => format!("Catalogue: {n} entries{busy}"),
            }
        }
    };
    let net = match (live.net.state.as_str(), lang) {
        ("hors_ligne", _) => lang.pick("Réseau : hors ligne", "Network: offline").into(),
        ("connexion", _) => lang
            .pick("Réseau : connexion…", "Network: connecting…")
            .into(),
        (_, Lang::Fr) => format!("Réseau : {} pairs connectés", live.net.peers),
        (_, Lang::En) => format!("Network: {} peers connected", live.net.peers),
    };
    let speed = speed(live.net.download_bps, lang);
    let downloads = match lang {
        Lang::Fr => format!("Téléchargements : {} en cours, {speed}", live.downloads),
        Lang::En => format!("Downloads: {} active, {speed}", live.downloads),
    };
    let vpn = match live.vpn.as_str() {
        "actif" => lang.pick("VPN : actif", "VPN: on"),
        "coupe" => lang.pick("VPN : coupé, trafic bloqué", "VPN: down, traffic blocked"),
        _ => lang.pick("VPN : non utilisé", "VPN: not used"),
    };
    [listings, net, downloads, vpn.to_owned()]
}

/// Bulle de l'icône (Windows ; ignorée par AppIndicator sous Linux).
pub fn tooltip(lines: &[String; 4]) -> String {
    let mut text = String::from("Veldra Mesh");
    for line in lines[..3].iter().filter(|l| *l != "—") {
        text.push('\n');
        text.push_str(line);
    }
    text
}

pub fn down_text(lang: Lang) -> &'static str {
    lang.pick("Service arrêté", "Service stopped")
}

fn number(n: u64, lang: Lang) -> String {
    let sep = lang.pick("\u{202f}", ",");
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push_str(sep);
        }
        out.push(c);
    }
    out
}

fn speed(bps: u64, lang: Lang) -> String {
    let (value, unit) = match bps {
        b if b >= 1_000_000 => (b as f64 / 1_000_000.0, lang.pick("Mo/s", "MB/s")),
        b => (b as f64 / 1_000.0, lang.pick("ko/s", "kB/s")),
    };
    let text = format!("{value:.1} {unit}");
    match lang {
        Lang::Fr => text.replace('.', ","),
        Lang::En => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_rates() {
        assert_eq!(number(12_345, Lang::Fr), "12\u{202f}345");
        assert_eq!(number(1_234_567, Lang::En), "1,234,567");
        assert_eq!(number(999, Lang::Fr), "999");
        assert_eq!(speed(1_250_000, Lang::Fr), "1,2 Mo/s");
        assert_eq!(speed(0, Lang::En), "0.0 kB/s");
    }

    #[test]
    fn status_lines() {
        let live = Live {
            net: NetStatus {
                state: "connecte".into(),
                peers: 8,
                ..NetStatus::default()
            },
            downloads: 2,
            vpn: "coupe".into(),
        };
        let cat = Catalogue {
            total: 1500,
            import: Import { running: true },
        };
        let l = lines(&live, Some(&cat), Lang::Fr);
        assert_eq!(l[0], "Catalogue : 1\u{202f}500 fiches (mise à jour…)");
        assert_eq!(l[1], "Réseau : 8 pairs connectés");
        assert!(l[2].starts_with("Téléchargements : 2 en cours"));
        assert_eq!(l[3], "VPN : coupé, trafic bloqué");
    }
}
