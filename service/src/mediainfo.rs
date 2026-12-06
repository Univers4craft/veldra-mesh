//! Détails techniques d'un partage pour sa fiche : qualité vidéo, audio,
//! langues, source…
//!
//! Deux sources, la première qui sait l'emporte :
//! 1. `ffprobe` (FFmpeg), s'il est installé : il ne lit que l'en-tête du
//!    fichier vidéo principal, donc c'est rapide même sur un disque réseau ;
//! 2. le nom de la release (nom du .torrent ou du dossier) :
//!    « Film.2002.MULTi.1080p.BluRay.x265 » → Multi, 1080p, Blu-ray, H.265.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

const VIDEO: [&str; 8] = ["mkv", "mp4", "m4v", "avi", "ts", "m2ts", "webm", "mov"];
const FFPROBE_TIMEOUT: Duration = Duration::from_secs(30);

pub type Details = BTreeMap<String, String>;

/// Détails d'un dossier (ou fichier) partagé. `release` : nom de release
/// connu (nom du .torrent), sinon le nom du dossier sert.
pub async fn describe(path: &Path, release: Option<&str>) -> Details {
    let owned = path.to_owned();
    let (files, main) = tokio::task::spawn_blocking(move || scan(&owned))
        .await
        .unwrap_or((0, None));
    let mut details = Details::new();
    if let Some(main) = &main {
        if let Some(probe) = ffprobe(main).await {
            details = from_probe(&probe);
        }
    }
    let folder = crate::shares::folder_name(path);
    for name in [release.unwrap_or_default(), folder.as_str()] {
        for (k, v) in from_release(name) {
            details.entry(k).or_insert(v);
        }
    }
    if files > 0 {
        let container = main
            .as_ref()
            .and_then(|m| m.extension())
            .map(|e| format!(" · {}", e.to_string_lossy().to_uppercase()))
            .unwrap_or_default();
        let plural = if files > 1 { "s" } else { "" };
        details.insert(
            "fichiers".into(),
            format!("{files} fichier{plural}{container}"),
        );
    }
    details
}

/// Nombre de fichiers et plus gros fichier vidéo.
fn scan(path: &Path) -> (usize, Option<PathBuf>) {
    let mut count = 0;
    let mut main: Option<(u64, PathBuf)> = None;
    for entry in walkdir::WalkDir::new(path)
        .into_iter()
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        count += 1;
        let p = entry.path();
        let is_video = p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| VIDEO.contains(&e.to_lowercase().as_str()));
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        if is_video && !main.as_ref().is_some_and(|(s, _)| size <= *s) {
            main = Some((size, p.to_owned()));
        }
    }
    (count, main.map(|(_, p)| p))
}

async fn ffprobe(file: &Path) -> Option<Value> {
    let ffprobe = crate::compat::install::tool("ffprobe")?;
    let run = tokio::process::Command::from(veldra_core::process::command(ffprobe))
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(file)
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(FFPROBE_TIMEOUT, run)
        .await
        .ok()?
        .ok()?;
    out.status
        .success()
        .then(|| serde_json::from_slice(&out.stdout).ok())
        .flatten()
}

fn from_probe(probe: &Value) -> Details {
    let mut d = Details::new();
    let streams = probe["streams"].as_array().cloned().unwrap_or_default();
    let of = |kind: &str| -> Vec<&Value> {
        streams
            .iter()
            .filter(|s| s["codec_type"] == kind && s["disposition"]["attached_pic"] != 1)
            .collect()
    };
    if let Some(v) = of("video").first() {
        let (w, h) = (
            v["width"].as_u64().unwrap_or(0),
            v["height"].as_u64().unwrap_or(0),
        );
        if w > 0 {
            d.insert("resolution".into(), resolution(w, h));
        }
        if let Some(codec) = v["codec_name"].as_str() {
            let depth = if v["pix_fmt"].as_str().is_some_and(|p| p.contains("10")) {
                " 10 bits"
            } else {
                ""
            };
            d.insert("codec".into(), format!("{}{depth}", video_codec(codec)));
        }
        let dolby = v["side_data_list"].as_array().is_some_and(|l| {
            l.iter().any(|s| {
                s["side_data_type"]
                    .as_str()
                    .is_some_and(|t| t.contains("DOVI"))
            })
        });
        let hdr = match v["color_transfer"].as_str() {
            _ if dolby => Some("Dolby Vision"),
            Some("smpte2084") => Some("HDR10"),
            Some("arib-std-b67") => Some("HLG"),
            _ => None,
        };
        if let Some(hdr) = hdr {
            d.insert("hdr".into(), hdr.into());
        }
    }
    let audio = of("audio");
    let formats: Vec<String> = dedup(audio.iter().map(|a| audio_format(a)));
    if !formats.is_empty() {
        d.insert("audio".into(), formats.join(", "));
    }
    let langs = dedup(audio.iter().filter_map(|a| language(a)));
    if !langs.is_empty() {
        d.insert("langues".into(), langs.join(", "));
    }
    let subs = dedup(of("subtitle").iter().filter_map(|s| language(s)));
    if !subs.is_empty() {
        d.insert("sous_titres".into(), subs.join(", "));
    }
    let format = &probe["format"];
    if let Some(secs) = format["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
    {
        if secs >= 60.0 {
            d.insert(
                "duree".into(),
                format!("{} min", (secs / 60.0).round() as u64),
            );
        }
    }
    if let Some(bps) = format["bit_rate"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
    {
        d.insert(
            "debit".into(),
            format!("{:.1} Mb/s", bps / 1_000_000.0).replace('.', ","),
        );
    }
    d
}

fn resolution(w: u64, h: u64) -> String {
    // On se fie à la largeur : un film en 2.39:1 fait 1920×800.
    match w {
        3800.. => "2160p (4K)".into(),
        2500.. => "1440p".into(),
        1900.. => "1080p".into(),
        1260.. => "720p".into(),
        _ => format!("{h}p"),
    }
}

fn video_codec(name: &str) -> String {
    match name {
        "hevc" => "H.265 (HEVC)".into(),
        "h264" => "H.264 (AVC)".into(),
        "av1" => "AV1".into(),
        "vp9" => "VP9".into(),
        "mpeg4" => "MPEG-4".into(),
        "mpeg2video" => "MPEG-2".into(),
        other => other.to_uppercase(),
    }
}

fn audio_format(a: &Value) -> String {
    let codec = match (
        a["codec_name"].as_str().unwrap_or(""),
        a["profile"].as_str().unwrap_or(""),
    ) {
        ("dts", p) if p.contains("MA") => "DTS-HD MA".to_owned(),
        ("dts", p) if p.contains("HRA") || p.contains("HD") => "DTS-HD".to_owned(),
        ("dts", _) => "DTS".to_owned(),
        ("truehd", _) => "TrueHD".to_owned(),
        ("eac3", _) => "E-AC3".to_owned(),
        ("ac3", _) => "AC3".to_owned(),
        ("aac", _) => "AAC".to_owned(),
        ("flac", _) => "FLAC".to_owned(),
        ("opus", _) => "Opus".to_owned(),
        ("mp3", _) => "MP3".to_owned(),
        (other, _) => other.to_uppercase(),
    };
    let channels = match a["channels"].as_u64() {
        Some(1) => " 1.0",
        Some(2) => " 2.0",
        Some(6) => " 5.1",
        Some(8) => " 7.1",
        _ => "",
    };
    format!("{codec}{channels}")
}

/// Langue d'une piste, en français, avec VFF/VFQ si le titre le précise.
fn language(stream: &Value) -> Option<String> {
    let tags = &stream["tags"];
    let code = tags["language"].as_str().unwrap_or("").to_lowercase();
    let name = match code.as_str() {
        "fre" | "fra" | "fr" => "Français",
        "eng" | "en" => "Anglais",
        "ger" | "deu" | "de" => "Allemand",
        "spa" | "es" => "Espagnol",
        "ita" | "it" => "Italien",
        "por" | "pt" => "Portugais",
        "jpn" | "ja" => "Japonais",
        "kor" | "ko" => "Coréen",
        "chi" | "zho" | "zh" => "Chinois",
        "rus" | "ru" => "Russe",
        "ara" | "ar" => "Arabe",
        "dut" | "nld" | "nl" => "Néerlandais",
        "hin" | "hi" => "Hindi",
        "pol" | "pl" => "Polonais",
        "tur" | "tr" => "Turc",
        _ => return None,
    };
    let title = tags["title"].as_str().unwrap_or("").to_uppercase();
    let variant = ["VFF", "VFQ", "VFI"]
        .into_iter()
        .find(|v| title.contains(v));
    Some(match variant {
        Some(v) => format!("{name} ({v})"),
        None => name.to_owned(),
    })
}

fn dedup(items: impl Iterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// Ce que dit le nom de la release, par mots-clés usuels.
pub fn from_release(name: &str) -> Details {
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric() && c != '+' && c != '-')
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let has = |w: &str| words.iter().any(|x| x == w);
    let any = |list: &[&str]| list.iter().any(|w| has(w));
    let mut d = Details::new();
    let mut put = |k: &str, v: &str| {
        d.insert(k.into(), v.into());
    };
    if any(&["2160p", "4k", "uhd"]) {
        put("resolution", "2160p (4K)");
    } else if has("1080p") {
        put("resolution", "1080p");
    } else if has("720p") {
        put("resolution", "720p");
    } else if has("480p") {
        put("resolution", "480p");
    }
    let source = if has("remux") {
        Some("Blu-ray Remux")
    } else if any(&["bluray", "blu-ray", "bdrip", "brrip", "bdrip"]) {
        Some("Blu-ray")
    } else if any(&["web-dl", "webdl"]) {
        Some("WEB-DL")
    } else if has("webrip") {
        Some("WEBRip")
    } else if has("web") {
        Some("WEB")
    } else if has("hdtv") {
        Some("HDTV")
    } else if has("dvdrip") || has("dvd") {
        Some("DVD")
    } else {
        None
    };
    if let Some(s) = source {
        put("source", s);
    }
    if any(&["x265", "h265", "hevc"]) {
        put("codec", "H.265 (HEVC)");
    } else if any(&["x264", "h264", "avc"]) {
        put("codec", "H.264 (AVC)");
    } else if has("av1") {
        put("codec", "AV1");
    }
    if any(&["dv", "dovi", "dolbyvision"]) {
        put("hdr", "Dolby Vision");
    } else if any(&["hdr10+", "hdr10plus"]) {
        put("hdr", "HDR10+");
    } else if any(&["hdr", "hdr10"]) {
        put("hdr", "HDR10");
    }
    let langs: Vec<&str> = [
        (&["multi"][..], "Multi"),
        (&["vff", "truefrench"][..], "Français (VFF)"),
        (&["vfq"][..], "Français (VFQ)"),
        (&["french", "vf"][..], "Français"),
        (&["vostfr"][..], "VO sous-titrée français"),
    ]
    .into_iter()
    .filter(|(keys, _)| any(keys))
    .map(|(_, label)| label)
    .collect();
    if let Some(first) = langs.first() {
        put("langues", first);
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lit_un_nom_de_release() {
        let d = from_release("28.Days.Later.2002.MULTi.1080p.BluRay.x265");
        assert_eq!(d["resolution"], "1080p");
        assert_eq!(d["source"], "Blu-ray");
        assert_eq!(d["codec"], "H.265 (HEVC)");
        assert_eq!(d["langues"], "Multi");
        assert!(from_release("22 Jump Street (2014)").is_empty());
    }

    #[test]
    fn lit_la_sortie_de_ffprobe() {
        let probe = json!({
            "streams": [
                { "codec_type": "video", "codec_name": "hevc", "width": 1920, "height": 800,
                  "pix_fmt": "yuv420p10le", "color_transfer": "bt709" },
                { "codec_type": "audio", "codec_name": "ac3", "channels": 6,
                  "tags": { "language": "fre", "title": "VFF AC3 5.1" } },
                { "codec_type": "audio", "codec_name": "dts", "profile": "DTS-HD MA", "channels": 8,
                  "tags": { "language": "eng" } },
                { "codec_type": "subtitle", "tags": { "language": "fre" } }
            ],
            "format": { "duration": "6780.5", "bit_rate": "4950000" }
        });
        let d = from_probe(&probe);
        assert_eq!(d["resolution"], "1080p");
        assert_eq!(d["codec"], "H.265 (HEVC) 10 bits");
        assert_eq!(d["audio"], "AC3 5.1, DTS-HD MA 7.1");
        assert_eq!(d["langues"], "Français (VFF), Anglais");
        assert_eq!(d["sous_titres"], "Français");
        assert_eq!(d["duree"], "113 min");
        assert_eq!(d["debit"], "5,0 Mb/s");
        assert!(!d.contains_key("hdr"));
    }
}
