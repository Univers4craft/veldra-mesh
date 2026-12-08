//! Côté serveur du relais (Réglages › Serveur de l'application).
//!
//! Un relais est ce même service, lancé sans fenêtre sur un serveur
//! Debian/Ubuntu avec `VELDRA_RELAIS=1` : il garde les fiches du réseau et
//! les ressert (serveur de fiches, DHT) quand les PC sont éteints. Il n'a
//! aucune interface web : l'application le pilote par SSH, à travers le
//! script `veldra-relais`, qui appelle ces sous-commandes :
//!
//!   veldrad relais-etat <mode> <actif>  état complet en JSON
//!   veldrad relais-config               réglages (JSON) lus sur l'entrée
//!   veldrad relais-ports                ports à ouvrir (fiches, torrents, DHT)
//!   veldrad relais-torznab <action>     Torznab du relais (voir `torznab`)
//!   veldrad relais-seance               séance de la veille des disques
//!
//! Dans l'image Docker, il n'y a ni SSH ni systemd : le même état et les
//! mêmes réglages passent par la connexion directe (`crate::direct`).

use std::io::Read;

use serde::{Deserialize, Serialize};
use veldra_core::network::NetworkSettings;
use veldra_core::relais_reglages::{MajServeur, Ressources};
use veldra_core::settings::{cache_ceiling_mb, Settings};
use veldra_core::sources::{CustomSource, SharedFolder};
use veldra_core::veille::Veille;
use veldra_core::{local_api, paths, release};

use crate::torrent::disk;

/// Vrai quand ce service tourne comme relais sur un serveur.
pub fn active() -> bool {
    std::env::var_os("VELDRA_RELAIS").is_some()
}

/// Les réglages d'un relais que l'application peut changer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RelayConfig {
    /// Place gardée pour les fiches du réseau, en Mo.
    pub cache_limit_mb: u32,
    /// Ko/s, 0 = illimité.
    pub upload_limit_kib: u32,
    /// Garder et relayer aussi les fiches de contenu X.
    pub keep_adult: bool,
    pub archive_org: bool,
    pub peers: bool,
    /// « jour », « semaine » ou « mois ».
    pub refresh: String,
    /// Collections Archive.org et flux RSS (pas de dossier : rien à partager ici).
    pub custom: Vec<CustomSource>,
    pub upnp: bool,
    pub fiche_port: u16,
    pub torrent_port: u16,
    pub dht_port: u16,
    /// Conteneur Docker seulement : dossiers partagés, pris parmi les
    /// sous-dossiers de `VELDRA_PARTAGES`. Absent = partages inchangés.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shares: Option<Vec<SharedFolder>>,
    /// Veille des disques. Absente (application plus ancienne) = inchangée.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub veille: Option<Veille>,
    /// Mises à jour du serveur. Absent (application plus ancienne) = inchangé.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maj: Option<MajServeur>,
    /// Ressources (petit NAS). Absent = inchangé.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ressources: Option<Ressources>,
}

impl RelayConfig {
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            cache_limit_mb: s.cache_limit_mb,
            upload_limit_kib: s.upload_limit_kib,
            keep_adult: !s.hide_adult,
            archive_org: s.sources.archive_org,
            peers: s.sources.peers,
            refresh: s.sources.refresh.clone(),
            custom: s
                .sources
                .custom
                .iter()
                .filter(|c| c.kind != "dossier")
                .cloned()
                .collect(),
            upnp: s.network.upnp,
            fiche_port: s.network.fiche_port,
            torrent_port: s.network.torrent_port,
            dht_port: s.network.dht_port,
            shares: crate::direct::ecoute::share_root().map(|_| s.shares.clone()),
            veille: Some(s.veille.clone()),
            maj: Some(s.relais_maj.clone()),
            ressources: Some(s.ressources.clone()),
        }
    }

    /// Applique ces réglages ; le reste du fichier ne bouge pas. Les
    /// valeurs hors limites sont corrigées comme pour l'application.
    pub fn apply_to(&self, mut s: Settings) -> Settings {
        s.cache_limit_mb = self.cache_limit_mb;
        s.upload_limit_kib = self.upload_limit_kib;
        s.hide_adult = !self.keep_adult;
        s.sources.archive_org = self.archive_org;
        s.sources.peers = self.peers;
        s.sources.refresh = self.refresh.clone();
        s.sources.custom = self
            .custom
            .iter()
            .filter(|c| matches!(c.kind.as_str(), "archive" | "rss"))
            .cloned()
            .collect();
        s.network = NetworkSettings {
            upnp: self.upnp,
            fiche_port: self.fiche_port,
            torrent_port: self.torrent_port,
            dht_port: self.dht_port,
            vpn_interface: String::new(),
            rendezvous_key: s.network.rendezvous_key,
            ..Default::default()
        };
        if let (Some(list), Some(root)) = (&self.shares, crate::direct::ecoute::share_root()) {
            s.shares = shares_in(&root, list);
        }
        if let Some(v) = &self.veille {
            s.veille = v.clone();
        }
        if let Some(m) = &self.maj {
            s.relais_maj = m.clone();
        }
        if let Some(r) = &self.ressources {
            s.ressources = r.clone();
        }
        s.start_with_pc = true;
        s.sanitized()
    }
}

/// Partages demandés, limités aux sous-dossiers directs de `root`.
fn shares_in(root: &std::path::Path, list: &[SharedFolder]) -> Vec<SharedFolder> {
    list.iter()
        .filter(|f| crate::direct::ecoute::inside(root, &f.path))
        .cloned()
        .collect()
}

/// Dossier proposé au partage (conteneur Docker).
#[derive(Serialize)]
struct Folder {
    name: String,
    path: std::path::PathBuf,
}

#[derive(Serialize)]
struct State {
    mode: String,
    /// État systemd du service : « active », « inactive », « failed »…
    service: String,
    build: u64,
    commit: &'static str,
    platform: String,
    /// Réponse de l'API du service (absente s'il est arrêté).
    status: Option<local_api::NetStatus>,
    config: RelayConfig,
    fiches: u64,
    fiches_pairs: u64,
    data_bytes: u64,
    disk_free: Option<u64>,
    disk_total: Option<u64>,
    /// Plus grande place possible pour les fiches sur ce disque, en Mo.
    cache_ceiling_mb: u32,
    /// Conteneur Docker : sous-dossiers de `VELDRA_PARTAGES`.
    #[serde(skip_serializing_if = "Option::is_none")]
    folders: Option<Vec<Folder>>,
    /// Torznab du relais (adresse, clé, réseau privé), pour brancher le
    /// Prowlarr de l'utilisateur ; absent si le service est arrêté.
    torznab: Option<serde_json::Value>,
    /// Veille des disques en cours (séances), absente si désactivée ou
    /// si le service est arrêté.
    veille: Option<serde_json::Value>,
    /// Mises à jour du serveur (version, dernière publiée, réglages),
    /// absentes si le service est arrêté.
    maj: Option<serde_json::Value>,
    /// Page web du serveur : port (absent si coupée) et compte reçu de
    /// l'application (pseudo et date, jamais la clé).
    page_web: Option<u16>,
    compte_web: Option<serde_json::Value>,
    /// Accès de la page web : « public », « reseau » ou « tunnel » (absent
    /// si coupée).
    page_web_acces: Option<&'static str>,
    /// Empreinte du certificat HTTPS de la page publique.
    page_web_empreinte: Option<String>,
    /// Ce relais sait allumer ou couper sa page web sur demande.
    page_web_reglable: bool,
}

/// Actions Torznab que l'application peut demander au relais. Elles passent
/// par l'API locale du service en marche (mêmes règles que sur un PC).
fn torznab_call(action: &str) -> Result<serde_json::Value, String> {
    let (method, path, body): (&str, &str, Option<&[u8]>) = match action {
        "etat" => ("GET", "/v1/torznab", None),
        "cle" => ("POST", "/v1/torznab/cle", None),
        "lan-oui" => ("PUT", "/v1/torznab", Some(br#"{"lan":true}"#)),
        "lan-non" => ("PUT", "/v1/torznab", Some(br#"{"lan":false}"#)),
        _ => return Err("Action Torznab inconnue.".into()),
    };
    let raw = local_api::request(method, path, body)
        .map_err(|_| "Le relais ne répond pas : est-il démarré ?".to_owned())?;
    serde_json::from_slice(&raw).map_err(|_| "Réponse Torznab illisible.".to_owned())
}

/// Clé du serveur : ses fichiers d'identité, pour la sauvegarde.
pub fn export_keys() -> veldra_core::cle_serveur::ServerKeys {
    use base64::Engine;
    use veldra_core::cle_serveur::{fingerprint, ServerKeys, FILES};
    let data = paths::data_dir();
    let files: std::collections::BTreeMap<String, String> = FILES
        .iter()
        .filter_map(|name| {
            let raw = std::fs::read(data.join(name)).ok()?;
            Some((
                (*name).to_owned(),
                base64::engine::general_purpose::STANDARD.encode(raw),
            ))
        })
        .collect();
    ServerKeys {
        created_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        host: String::new(),
        fingerprint: fingerprint(&files),
        files,
    }
}

/// Remet les fichiers d'identité d'une sauvegarde (le service redémarre
/// ensuite pour les prendre).
pub fn import_keys(keys: veldra_core::cle_serveur::ServerKeys) -> std::io::Result<()> {
    let keys = keys.checked().map_err(std::io::Error::other)?;
    let data = paths::data_dir();
    for name in keys.files.keys() {
        if let Some(raw) = keys.file(name) {
            veldra_core::fsutil::write_private(&data.join(name), &raw)?;
        }
    }
    eprintln!(
        "clé du serveur : sauvegarde restaurée ({})",
        keys.fingerprint
    );
    Ok(())
}

/// Mises à jour du serveur que l'application peut demander : rechercher,
/// installer la version prête, revenir à la précédente. Renvoie l'état des
/// mises à jour du relais.
pub fn maj_call(action: &str) -> Result<serde_json::Value, String> {
    let path = match action {
        "verifier" => "/v1/maj/verifier",
        "installer" => "/v1/maj/installer",
        "precedente" => "/v1/maj/precedente",
        _ => return Err("Action de mise à jour inconnue.".into()),
    };
    let raw = local_api::request("POST", path, None).map_err(|e| {
        let text = e.to_string();
        if text.is_empty() {
            "Le relais ne répond pas : est-il démarré ?".to_owned()
        } else {
            text
        }
    })?;
    serde_json::from_slice(&raw).map_err(|_| "Réponse illisible.".to_owned())
}

/// Torznab, pour la connexion directe d'un conteneur.
pub fn torznab_value(action: &str) -> Result<serde_json::Value, String> {
    torznab_call(action)
}

/// État complet, pour la connexion directe d'un conteneur.
pub fn state_value(mode: &str, service: &str) -> serde_json::Value {
    serde_json::to_value(state(mode.into(), service.into())).unwrap_or_default()
}

pub fn command(name: &str) -> std::io::Result<()> {
    match name {
        "relais-etat" => {
            let mut args = std::env::args().skip(2);
            let mode = args.next().unwrap_or_else(|| "inconnu".into());
            let service = args.next().unwrap_or_else(|| "inconnu".into());
            println!("{}", serde_json::to_string(&state(mode, service))?);
            Ok(())
        }
        "relais-config" => {
            let mut raw = Vec::new();
            std::io::stdin().take(1024 * 1024).read_to_end(&mut raw)?;
            let config: RelayConfig = serde_json::from_slice(&raw)
                .map_err(|e| std::io::Error::other(format!("réglages illisibles : {e}")))?;
            let settings = config.apply_to(Settings::load());
            settings.save()?;
            print_ports(&settings);
            Ok(())
        }
        "relais-seance" => {
            local_api::request("POST", "/v1/veille/seance", None).map_err(|_| {
                std::io::Error::other(
                    "le relais ne répond pas, ou sa veille des disques est coupée",
                )
            })?;
            println!("OK");
            Ok(())
        }
        "relais-maj" => {
            let action = std::env::args().nth(2).unwrap_or_default();
            let value = maj_call(&action).map_err(std::io::Error::other)?;
            println!("{value}");
            Ok(())
        }
        "relais-compte" => {
            let mut raw = Vec::new();
            std::io::stdin().take(64 * 1024).read_to_end(&mut raw)?;
            let account = serde_json::from_slice(&raw)
                .map_err(|e| std::io::Error::other(format!("compte illisible : {e}")))?;
            crate::pageweb::set_account(&account).map_err(std::io::Error::other)?;
            println!("OK");
            Ok(())
        }
        "relais-page-web" => {
            let mut raw = Vec::new();
            std::io::stdin().take(64 * 1024).read_to_end(&mut raw)?;
            let page = serde_json::from_slice(&raw)
                .map_err(|e| std::io::Error::other(format!("réglage illisible : {e}")))?;
            // Lu par le script : « port accès » (pare-feu), ou « port coupee ».
            match crate::pageweb::configure(page)? {
                Some((port, access)) => println!("{port} {}", access.name()),
                None => println!("{} coupee", crate::pageweb::DEFAULT_PORT),
            }
            Ok(())
        }
        "relais-cle-export" => {
            println!("{}", serde_json::to_string(&export_keys())?);
            Ok(())
        }
        "relais-cle-import" => {
            let mut raw = Vec::new();
            std::io::stdin()
                .take(4 * 1024 * 1024)
                .read_to_end(&mut raw)?;
            let keys = serde_json::from_slice(&raw)
                .map_err(|e| std::io::Error::other(format!("sauvegarde illisible : {e}")))?;
            import_keys(keys)?;
            println!("OK");
            Ok(())
        }
        "relais-ports" => {
            print_ports(&Settings::load());
            Ok(())
        }
        "relais-torznab" => {
            let action = std::env::args().nth(2).unwrap_or_else(|| "etat".into());
            let value = torznab_call(&action).map_err(std::io::Error::other)?;
            println!("{value}");
            Ok(())
        }
        _ => Err(std::io::Error::other("commande de relais inconnue")),
    }
}

fn print_ports(s: &Settings) {
    let n = &s.network;
    println!("{} {} {}", n.fiche_port, n.torrent_port, n.dht_port);
}

fn state(mode: String, service: String) -> State {
    let settings = Settings::load();
    let data = paths::data_dir();
    let (fiches, fiches_pairs) = count_fiches(&data.join("catalogue.sqlite3"));
    let data_bytes = disk::dir_size(&data);
    let disk_free = disk::available(&data);
    let disk_total = disk::total(&data);
    let fiche_bytes = std::fs::metadata(data.join("catalogue.sqlite3")).map_or(0, |m| m.len());
    let status = local_api::fetch_status().ok();
    let torznab = status.as_ref().and_then(|_| torznab_call("etat").ok());
    let veille = status
        .as_ref()
        .and_then(|_| local_api::request("GET", "/v1/veille", None).ok())
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .filter(|v| !v.is_null());
    let maj = status
        .as_ref()
        .and_then(|_| local_api::request("GET", "/v1/maj", None).ok())
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok());
    State {
        maj,
        page_web: crate::pageweb::port(),
        page_web_acces: crate::pageweb::access(),
        page_web_empreinte: (crate::pageweb::access() == Some("public"))
            .then(crate::pageweb::certificate_fingerprint)
            .flatten(),
        page_web_reglable: true,
        compte_web: crate::pageweb::account().map(|a| a.public()),
        mode,
        service,
        build: release::current_build(),
        commit: release::COMMIT,
        platform: release::platform(),
        status,
        torznab,
        veille,
        config: RelayConfig::from_settings(&settings),
        fiches,
        fiches_pairs,
        data_bytes,
        disk_free,
        disk_total,
        cache_ceiling_mb: cache_ceiling_mb(
            disk_free.unwrap_or(0),
            disk_total.unwrap_or(0),
            fiche_bytes,
        ),
        folders: crate::direct::ecoute::share_root().map(|root| {
            crate::direct::ecoute::share_folders(&root)
                .into_iter()
                .map(|path| Folder {
                    name: path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    path,
                })
                .collect()
        }),
    }
}

/// Nombre de fiches (et de fiches reçues des autres), en lecture seule.
pub(crate) fn count_fiches(path: &std::path::Path) -> (u64, u64) {
    use rusqlite::{Connection, OpenFlags};
    let Ok(db) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return (0, 0);
    };
    db.query_row(
        "SELECT count(*), COALESCE(sum(origin = 'pair'), 0) FROM fiches",
        [],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
    )
    .map(|(a, b)| (a.unsigned_abs(), b.unsigned_abs()))
    .unwrap_or((0, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trip_keeps_other_settings() {
        let mut base = Settings::default();
        base.appearance.theme = "clair".into();
        let mut config = RelayConfig::from_settings(&base);
        config.cache_limit_mb = 8192;
        config.keep_adult = true;
        config.fiche_port = 50_000;
        config.custom.push(CustomSource {
            id: "src1".into(),
            kind: "dossier".into(),
            name: "x".into(),
            value: "/tmp".into(),
            category: "film".into(),
            enabled: true,
            shared: false,
            pseudo: String::new(),
            adult: false,
        });
        let next = config.apply_to(base);
        assert_eq!(next.appearance.theme, "clair");
        assert_eq!(next.cache_limit_mb, 8192);
        assert!(!next.hide_adult);
        assert_eq!(next.network.fiche_port, 50_000);
        assert!(
            next.sources.custom.is_empty(),
            "pas de dossier sur un relais"
        );
    }

    #[test]
    fn shares_stay_in_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("partages");
        std::fs::create_dir_all(root.join("Films")).unwrap();
        let share = |path: std::path::PathBuf| SharedFolder {
            path,
            category: "film".into(),
            title: String::new(),
            description: String::new(),
            pseudo: String::new(),
            torrent: None,
            library: false,
            tmdb: String::new(),
            items: Vec::new(),
        };
        let list = vec![
            share(root.join("Films")),
            share(dir.path().to_path_buf()),
            share("/etc".into()),
        ];
        let kept = shares_in(&root, &list);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].path, root.join("Films"));
    }

    #[test]
    fn bad_ports_fall_back() {
        let mut config = RelayConfig::from_settings(&Settings::default());
        config.fiche_port = 80;
        let next = config.apply_to(Settings::default());
        assert_eq!(
            next.network.fiche_port,
            veldra_core::network::DEFAULT_FICHE_PORT
        );
    }
}
