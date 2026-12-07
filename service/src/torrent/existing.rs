//! Partager un dossier avec un .torrent qui existe déjà (créé ailleurs, ou
//! reçu d'un site) : au lieu de tout recalculer, le moteur vérifie les
//! morceaux du dossier avec les empreintes de ce .torrent.
//!
//! Le partage est toujours public : le moteur travaille sur une copie sans
//! tracker (l'original n'est pas modifié), avec la même empreinte. Un
//! torrent marqué privé est refusé (voir `PrivateTorrent`) : lui retirer ce
//! drapeau enfreindrait les règles de son tracker et exposerait l'adresse IP
//! de l'utilisateur sur le DHT.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse, Magnet, TorrentStatsState};

use super::{Engine, Seeded};
use crate::maketorrent::Progress;

/// Taille maximale d'un .torrent lu sur le disque.
const MAX_TORRENT_BYTES: u64 = 10 * 1024 * 1024;

/// Le .torrent choisi est marqué privé : il n'est pas partagé. L'interface
/// traduit ce refus grâce au code « prive » (voir `ShareState::error_code`).
#[derive(Debug)]
pub struct PrivateTorrent;

impl std::fmt::Display for PrivateTorrent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ce .torrent est marqué privé (tracker privé) : Veldra Mesh ne le partage pas. Laissez le champ vide pour que Veldra Mesh crée un torrent public de ce dossier.")
    }
}

impl std::error::Error for PrivateTorrent {}

/// Vrai si ce fichier est un .torrent marqué privé.
pub fn file_is_private(file: &Path) -> bool {
    read_torrent(file)
        .ok()
        .and_then(|b| crate::bencode::is_private(&b).ok())
        .unwrap_or(false)
}

impl Engine {
    /// Vérifie `path` avec le .torrent `torrent_file` puis le partage.
    /// Échoue si le .torrent ne décrit pas ce dossier ou si des morceaux
    /// manquent.
    pub async fn seed_existing(
        &self,
        path: &Path,
        torrent_file: &Path,
        progress: Arc<Progress>,
    ) -> anyhow::Result<Seeded> {
        let raw = read_torrent(torrent_file)?;
        if crate::bencode::is_private(&raw)
            .map_err(|_| anyhow::anyhow!("ce fichier n'est pas un .torrent valide"))?
        {
            return Err(PrivateTorrent.into());
        }
        let bytes = crate::bencode::strip_trackers(&raw)
            .map_err(|_| anyhow::anyhow!("ce fichier n'est pas un .torrent valide"))?;
        let meta = librqbit::torrent_from_bytes(&bytes)
            .map_err(|_| anyhow::anyhow!("ce fichier n'est pas un .torrent valide"))?;
        let info = &meta.info.data;
        let name = info
            .name
            .as_ref()
            .map(|n| String::from_utf8_lossy(n.as_ref()).into_owned())
            .unwrap_or_default();
        let folder = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        // Fichier seul : le moteur le cherche sous le nom du .torrent. Un
        // dossier peut porter un autre nom (le .torrent a été associé à cet
        // élément d'après ses fichiers) : la vérification des pièces tranche.
        anyhow::ensure!(
            name == folder || info.files.is_some(),
            "ce .torrent décrit « {name} », pas « {folder} »"
        );
        let total_bytes = crate::import::total_length(info);
        let id = meta.info_hash;
        let info_hash = id.as_string();
        progress.total.store(total_bytes, Ordering::Relaxed);
        self.protect(&info_hash);

        // Torrent à plusieurs fichiers : le dossier de sortie est le dossier
        // lui-même (le moteur n'y ajoute pas le nom). Fichier seul : son parent.
        let output = super::readonly::output_folder(path, info.files.is_some())
            .ok_or_else(|| anyhow::anyhow!("dossier sans parent"))?;
        self.read_only(id, output.clone());
        let opts = AddTorrentOptions {
            output_folder: Some(output.to_string_lossy().into_owned()),
            overwrite: true,
            ..Default::default()
        };
        let handle = match self.session.get(TorrentIdOrHash::Hash(id)) {
            Some(h) => h,
            None => match self
                .session
                .add_torrent(AddTorrent::from_bytes(bytes.clone()), Some(opts))
                .await?
            {
                AddTorrentResponse::Added(_, h) | AddTorrentResponse::AlreadyManaged(_, h) => h,
                AddTorrentResponse::ListOnly(_) => anyhow::bail!("torrent non ajouté"),
            },
        };
        // Vérification des morceaux par le moteur : on suit son avancement.
        loop {
            let s = handle.stats();
            if let Some(e) = &s.error {
                anyhow::bail!("vérification impossible : {e}");
            }
            progress.done.store(s.progress_bytes, Ordering::Relaxed);
            if !matches!(s.state, TorrentStatsState::Initializing { .. }) {
                if !s.finished {
                    let pct = s.progress_bytes * 100 / s.total_bytes.max(1);
                    self.unseed(&info_hash).await;
                    anyhow::bail!(
                        "les fichiers ne correspondent qu'à {pct} % de ce .torrent : vérifiez qu'il s'agit du bon dossier"
                    );
                }
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        // Pas de tracker : le DHT suffit.
        let magnet = Magnet::from_id20(id, Vec::new(), None).to_string();
        Ok(Seeded {
            info_hash,
            magnet: format!("{magnet}&dn={}", crate::import::text::encode(&folder)),
            total_bytes,
        })
    }
}

fn read_torrent(file: &Path) -> anyhow::Result<Vec<u8>> {
    let size = std::fs::metadata(file)?.len();
    anyhow::ensure!(size <= MAX_TORRENT_BYTES, "fichier .torrent trop gros");
    Ok(std::fs::read(file)?)
}

/// Cherche des .torrent qui décrivent ce dossier (même nom) : dans le
/// dossier lui-même, à côté, et dans Téléchargements / Bureau.
pub fn guess(path: &Path) -> Vec<PathBuf> {
    let Some(folder) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return Vec::new();
    };
    let mut places: Vec<PathBuf> = vec![path.to_owned()];
    if let Some(parent) = path.parent() {
        places.push(parent.to_owned());
    }
    places.extend(
        [dirs::download_dir(), dirs::desktop_dir()]
            .into_iter()
            .flatten(),
    );
    let mut found = Vec::new();
    let mut looked = 0;
    for place in places {
        let walker = walkdir::WalkDir::new(&place).max_depth(2).into_iter();
        for entry in walker.filter_map(Result::ok) {
            let p = entry.path();
            if !p
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("torrent"))
            {
                continue;
            }
            looked += 1;
            if looked > 500 {
                return found;
            }
            let Ok(bytes) = read_torrent(p) else { continue };
            // Un torrent privé n'est jamais proposé : il serait refusé.
            let same = librqbit::torrent_from_bytes(&bytes).is_ok_and(|m| {
                m.info.data.name.as_ref().map(|n| n.as_ref()) == Some(folder.as_bytes())
                    && !m.info.data.private
            });
            if same && !found.iter().any(|f| f == p) {
                found.push(p.to_owned());
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trouve_le_torrent_du_dossier() {
        let root = std::env::temp_dir().join(format!("veldra-guess-{}", std::process::id()));
        let dir = root.join("Mon film");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("film.mkv"), b"contenu").unwrap();
        let created = crate::maketorrent::create(&dir, &Progress::default()).unwrap();
        std::fs::write(root.join("Mon film.torrent"), &created.torrent).unwrap();
        std::fs::write(root.join("autre.torrent"), b"pas un torrent").unwrap();
        let mut private = crate::bencode::decode(&created.torrent).unwrap();
        if let crate::bencode::Value::Dict(d) = &mut private {
            if let Some(crate::bencode::Value::Dict(i)) = d.get_mut(b"info".as_slice()) {
                i.insert(b"private".to_vec(), crate::bencode::Value::Int(1));
            }
        }
        std::fs::write(root.join("prive.torrent"), crate::bencode::encode(&private)).unwrap();
        let found = guess(&dir);
        assert!(found.contains(&root.join("Mon film.torrent")));
        assert!(!found.contains(&root.join("autre.torrent")));
        assert!(!found.contains(&root.join("prive.torrent")));
        assert!(file_is_private(&root.join("prive.torrent")));
        assert!(!file_is_private(&root.join("Mon film.torrent")));
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod moteur {
    use super::*;
    use crate::bencode::{decode, encode, Value};

    /// Un torrent public d'un dossier existant : vérifié sans rien
    /// télécharger, partagé sans son tracker avec la même empreinte. Le même
    /// torrent marqué privé est refusé.
    #[test]
    fn partage_un_torrent_public_et_refuse_un_prive() {
        let root = std::env::temp_dir().join(format!("veldra-seed-{}", std::process::id()));
        let dir = root.join("Mon film (2002)");
        std::fs::create_dir_all(dir.join("Sub")).unwrap();
        std::fs::write(dir.join("film.mkv"), vec![7u8; 5_000_000]).unwrap();
        std::fs::write(dir.join("Sub/a.srt"), b"bonjour").unwrap();
        let created = crate::maketorrent::create(&dir, &Progress::default()).unwrap();
        let mut torrent = decode(&created.torrent).unwrap();
        if let Value::Dict(d) = &mut torrent {
            d.insert(b"announce".to_vec(), Value::Bytes(b"http://t/cle".to_vec()));
        }
        let file = root.join("public.torrent");
        std::fs::write(&file, encode(&torrent)).unwrap();
        if let Value::Dict(d) = &mut torrent {
            if let Some(Value::Dict(info)) = d.get_mut(b"info".as_slice()) {
                info.insert(b"private".to_vec(), Value::Int(1));
            }
        }
        let private = root.join("prive.torrent");
        std::fs::write(&private, encode(&torrent)).unwrap();

        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut settings = veldra_core::settings::Settings {
            download_dir: root.join("dl"),
            ..Default::default()
        };
        settings.network.torrent_port = 0;
        // État du moteur dans le dossier du test : changer XDG_DATA_HOME
        // déplaçait le dossier de données de tout le processus, et l'essai
        // FFmpeg (compat::essai), lancé en même temps, perdait sa copie.
        let engine = Engine::start_in(
            rt.handle().clone(),
            &settings,
            Vec::new(),
            root.join("data"),
        )
        .unwrap();
        let refused = rt
            .block_on(engine.seed_existing(&dir, &private, Arc::new(Progress::default())))
            .err()
            .expect("torrent privé refusé");
        assert!(refused.downcast_ref::<PrivateTorrent>().is_some());
        let seeded = rt
            .block_on(engine.seed_existing(&dir, &file, Arc::new(Progress::default())))
            .unwrap();
        assert_eq!(seeded.info_hash, hex::encode(created.info_hash));
        assert!(!seeded.magnet.contains("tr="));

        // Lecture seule : un fichier manquant fait échouer sans être recréé.
        rt.block_on(engine.unseed(&seeded.info_hash));
        std::fs::remove_file(dir.join("Sub/a.srt")).unwrap();
        let missing = rt.block_on(engine.seed_existing(&dir, &file, Arc::new(Progress::default())));
        assert!(missing.is_err());
        assert!(!dir.join("Sub/a.srt").exists());
        drop(engine);
        drop(rt);
        let _ = std::fs::remove_dir_all(root);
    }
}
