//! Logiciels : Wikidata (sans clé) pour le logo, l'éditeur et l'année, et
//! le résumé de Wikipédia (en français, sinon en anglais) ; Chocolatey et
//! Flathub pour ce que Wikidata n'a pas (logiciels commerciaux surtout).
//!
//! Le nom du torrent est d'abord nettoyé de sa version, de l'architecture
//! et des mentions comme « Portable » ou « Multilingual » : « VLC media
//! player 3.0.20 Win64 » devient « VLC media player ».

use super::chain::Chain;
use super::wikidata::{self, Kind};
use super::{stores, Client, Info};

/// Mots qui terminent le nom d'un logiciel dans un nom de torrent.
const NOISE: &[&str] = &[
    "x64",
    "x86",
    "x32",
    "64bit",
    "32bit",
    "64",
    "32",
    "win",
    "win32",
    "win64",
    "windows",
    "linux",
    "macos",
    "mac",
    "osx",
    "amd64",
    "arm64",
    "multilingual",
    "multilang",
    "multi",
    "portable",
    "repack",
    "incl",
    "including",
    "crack",
    "cracked",
    "keygen",
    "patch",
    "setup",
    "installer",
    "final",
    "build",
    "retail",
    "french",
    "fr",
    "english",
    "en",
    "deb",
    "rpm",
    "appimage",
    "exe",
    "msi",
    "rar",
    "iso",
    "full",
    "preactivated",
    "activated",
    "unattended",
    "silent",
    "préactivé",
    "preactive",
    "anglais",
    "serial",
    "licence",
    "license",
    "update",
    "rev",
    "mod",
    "vl",
    "beta",
    "bêta",
    "tech",
    "technician",
    "apk",
    "dmg",
    "pkg",
    "français",
    "francais",
    "activé",
    "active",
    "pre",
    "keys",
    "key",
    "dll",
];

/// Noms dont le numéro qui suit fait partie du nom.
const NUMBERED: &[&str] = &["windows", "office", "msoffice"];

/// Noms abrégés dans les torrents.
const ALIASES: &[(&str, &str)] = &[
    ("msoffice", "Microsoft Office"),
    ("ms office", "Microsoft Office"),
    ("kms tools", "KMSAuto"),
];

/// Éditions, retirées pour comparer les noms (« Nitro PDF Pro » → « Nitro PDF »).
const EDITIONS: &[&str] = &[
    "pro",
    "plus",
    "professional",
    "ultimate",
    "premium",
    "cc",
    "standard",
    "home",
    "edition",
    "deluxe",
    "enterprise",
    "business",
];

/// Mots qui, dans la description Wikidata, disent qu'il s'agit d'un logiciel.
const SOFTWARE: &[&str] = &[
    "logiciel",
    "software",
    "application",
    "navigateur",
    "browser",
    "éditeur de",
    "editor",
    "lecteur multimédia",
    "media player",
    "système d'exploitation",
    "operating system",
    "suite bureautique",
    "office suite",
    "utilitaire",
    "utility",
    "programme informatique",
    "computer program",
    "émulateur",
    "emulator",
    "antivirus",
    "compilateur",
    "compiler",
    "gestionnaire de",
    "distribution linux",
    "linux distribution",
    "vpn",
    "réseau privé virtuel",
    "virtual private network",
    "plugin",
    "plug-in",
    "freeware",
    "shareware",
];

const KIND: Kind = Kind {
    source: "wikidata",
    // Logiciel, logiciel libre, application, système d'exploitation,
    // logiciel propriétaire, logiciel libre et open source, appli mobile,
    // navigateur web.
    classes: &[
        "Q7397", "Q341", "Q166142", "Q9135", "Q218616", "Q506883", "Q620615", "Q6368",
    ],
    // Jeu vidéo.
    reject: &["Q7889"],
    // Numéro de version d'un logiciel.
    props: &["P348"],
    words: SOFTWARE,
    creator: ("P178", "editeur"),
    min_similarity: 0.75,
};

/// Sources dans l'ordre : Wikidata (résumé en français, logo libre),
/// Chocolatey (icônes des logiciels Windows), puis Flathub (Linux).
pub async fn lookup(client: &Client, raw: &str) -> anyhow::Result<Vec<Info>> {
    let name = clean_name(raw);
    if name.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
        return Ok(Vec::new());
    }
    let names = candidates(&name);
    let mut chain = Chain::new(true);
    chain.add(wikidata::find(client, &names, &KIND).await, true);
    if !chain.done() {
        chain.add(stores::chocolatey(client, &names).await, false);
    }
    if !chain.done() {
        chain.add(stores::flathub(client, &names).await, false);
    }
    chain.finish()
}

/// Wikidata seul, pour trier la catégorie « Autre » : les catalogues de
/// paquets, aux noms courts, prendraient trop de noms quelconques pour des
/// logiciels.
pub async fn wikidata_only(client: &Client, raw: &str) -> anyhow::Result<Option<Info>> {
    let name = clean_name(raw);
    if name.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
        return Ok(None);
    }
    wikidata::find(client, &candidates(&name), &KIND).await
}

/// Le nom ne porte aucune marque de logiciel (version, architecture,
/// « Crack »…) : il peut aussi bien être celui d'un jeu.
pub fn plain(raw: &str) -> bool {
    let raw = raw.replace("&amp;", "&");
    let raw = match raw.trim_start().strip_prefix('[') {
        Some(rest) => rest.split_once(']').map_or(rest, |(_, after)| after),
        None => raw.as_str(),
    };
    raw.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .all(|w| !NOISE.contains(&w) && !w.chars().next().is_some_and(|c| c.is_ascii_digit()))
}

/// Nom du logiciel : tout ce qui précède le premier numéro de version ou
/// la première mention technique.
pub fn clean_name(raw: &str) -> String {
    // Site en tête : « [ Torrent911.sk ] Adobe… ».
    let raw = raw.replace("&amp;", "&");
    let raw = match raw.trim_start().strip_prefix('[') {
        Some(rest) => rest.split_once(']').map_or(rest, |(_, after)| after),
        None => raw.as_str(),
    };
    let spaced: String = raw
        .chars()
        .map(|c| {
            if matches!(c, '.' | '_' | '-' | '[' | ']' | '(' | ')' | '+') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let mut kept: Vec<&str> = Vec::new();
    for word in spaced.split_whitespace() {
        let lower = word.to_lowercase();
        let version = lower.trim_start_matches('v');
        let is_version = !version.is_empty()
            && version.chars().next().is_some_and(|c| c.is_ascii_digit())
            && !kept.is_empty();
        // Une mention technique en tête (« Windows XP ») fait partie du nom.
        // « Windows 10 », « Office 2021 » : le numéro fait partie du nom.
        let numbered = kept.len() == 1
            && NUMBERED.contains(&kept[0].to_lowercase().as_str())
            && word.len() <= 4;
        if numbered {
            kept.push(word);
            break;
        }
        if is_version || (NOISE.contains(&lower.as_str()) && !kept.is_empty()) {
            break;
        }
        kept.push(word);
    }
    kept.join(" ")
}

/// Le nom tel quel, puis sans ses mots d'édition, puis sans l'éditeur en
/// tête (« IObit Advanced SystemCare » → « Advanced SystemCare ») et sans
/// sigle en double (« IDM Internet Download Manager »).
fn candidates(name: &str) -> Vec<String> {
    let words: Vec<&str> = name.split_whitespace().collect();
    let bare: Vec<&str> = words
        .iter()
        .copied()
        .filter(|w| !EDITIONS.contains(&w.to_lowercase().as_str()))
        .collect();
    let mut out = vec![name.to_owned(), bare.join(" ")];
    let lower = name.to_lowercase();
    for (short, long) in ALIASES {
        if let Some(rest) = lower.strip_prefix(short) {
            out.insert(0, format!("{long}{rest}"));
        }
    }
    // Sigle tout en majuscules à côté du nom complet qu'il abrège.
    let no_acronym: Vec<&str> = bare
        .iter()
        .copied()
        .filter(|w| !(w.len() >= 2 && w.len() <= 5 && w.chars().all(|c| c.is_ascii_uppercase())))
        .collect();
    if no_acronym.len() >= 2 {
        out.push(no_acronym.join(" "));
    }
    if bare.len() >= 3 {
        out.push(bare[1..].join(" "));
    }
    out.retain(|c| !c.trim().is_empty());
    let mut seen = Vec::new();
    out.retain(|c| {
        let new = !seen.contains(c);
        seen.push(c.clone());
        new
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_without_software_mark() {
        assert!(plain("[ Torrent911.cc ] Blasphemous"));
        assert!(!plain("Topaz Video AI v7.0.0 x64"));
        assert!(!plain("Revo Uninstaller Pro 4.1.5"));
    }

    #[test]
    fn cleans_the_name() {
        assert_eq!(
            clean_name("VLC media player 3.0.20 Win64"),
            "VLC media player"
        );
        assert_eq!(clean_name("GIMP-2.10.36-setup.exe"), "GIMP");
        assert_eq!(clean_name("Blender_4.1_x64_Portable"), "Blender");
        assert_eq!(clean_name("7-Zip 23.01 (x64)"), "7 Zip");
        assert_eq!(
            candidates("IObit Advanced SystemCare Pro"),
            [
                "IObit Advanced SystemCare Pro",
                "IObit Advanced SystemCare",
                "Advanced SystemCare"
            ]
        );
        assert!(candidates("IDM Internet Download Manager")
            .contains(&"Internet Download Manager".to_owned()));
        assert_eq!(
            clean_name("Adobe Photoshop 2024 v25.1 Multilingual"),
            "Adobe Photoshop"
        );
        assert_eq!(
            clean_name("[ Torrent911.ms ] O&amp;O Defrag Professional Build 29.1.11203 x64"),
            "O&O Defrag Professional"
        );
        assert_eq!(
            clean_name("WINDOWS 10 PRO LIGHT &amp; OFFICE NEWS EDITION 2019 (X64).iso"),
            "WINDOWS 10"
        );
        assert_eq!(
            clean_name("Windows.11.Pro.25H2.December.French.x64"),
            "Windows 11"
        );
        assert_eq!(clean_name("msoffice-2021x-64-pre-activated"), "msoffice");
        assert_eq!(candidates("msoffice")[0], "Microsoft Office");
        assert_eq!(
            clean_name("es-file-explorer-pro-1.1.4.1_202101"),
            "es file explorer pro"
        );
        assert_eq!(
            clean_name("[ Torrent911.ac ] AOMEI Backupper 7.3.3 TECH Win x64 Multi Portable.iso"),
            "AOMEI Backupper"
        );
    }
}
