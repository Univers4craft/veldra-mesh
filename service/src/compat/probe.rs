//! Ce que contient une vidéo (ffprobe) et ce qu'il faut faire pour qu'un
//! lecteur intégré ou une télé la lise : rien, la réemballer en MP4 (rapide,
//! sans perte), ou la convertir en H.264 + AAC.

use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use super::install::tool;

/// Vidéos lues partout (WebView2, WebKitGTK, télés).
const VIDEO_OK: [&str; 3] = ["h264", "vp8", "vp9"];
const AUDIO_OK: [&str; 4] = ["aac", "mp3", "opus", "vorbis"];
/// Conteneurs lus directement par le lecteur intégré.
const CONTAINER_OK: [&str; 4] = ["mp4", "m4v", "webm", "m4a"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Plan {
    /// Déjà lisible.
    Direct,
    /// Même images et même son, dans un emballage MP4.
    Remux,
    /// Son à convertir seulement (DTS, AC3…) : rapide.
    Audio,
    /// Images à convertir (HEVC, 10 bits, MPEG-4…) : plus long.
    Video,
}

#[derive(Debug, Clone)]
pub struct Probe {
    pub plan: Plan,
    /// Piste vidéo et piste audio retenues (index ffprobe).
    pub video: Option<usize>,
    pub audio: Option<usize>,
    pub duration_secs: f64,
}

/// Analyse le fichier ; `lang` : langue préférée pour le son (« fr »…).
pub fn probe(file: &Path, lang: &str) -> anyhow::Result<Probe> {
    let ffprobe = tool("ffprobe").ok_or_else(|| anyhow::anyhow!("ffprobe absent"))?;
    let mut cmd = veldra_core::process::command(ffprobe);
    cmd.args([
        "-v",
        "error",
        "-print_format",
        "json",
        "-show_streams",
        "-show_format",
    ])
    .arg(file);
    let out = cmd.output()?;
    anyhow::ensure!(out.status.success(), "Vidéo illisible, même par FFmpeg.");
    let json: Value = serde_json::from_slice(&out.stdout)?;
    let ext = file
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    Ok(plan(&json, &ext, lang))
}

fn codes(lang: &str) -> &'static [&'static str] {
    match lang {
        "fr" => &["fre", "fra", "fr"],
        "en" => &["eng", "en"],
        "de" => &["ger", "deu", "de"],
        "es" => &["spa", "es"],
        "it" => &["ita", "it"],
        "pt" => &["por", "pt"],
        _ => &[],
    }
}

pub fn plan(json: &Value, ext: &str, lang: &str) -> Probe {
    let streams = json["streams"].as_array().cloned().unwrap_or_default();
    let of = |kind: &str| -> Vec<&Value> {
        streams
            .iter()
            .filter(|s| s["codec_type"] == kind)
            // Pochettes (images jointes) : pas une vraie vidéo.
            .filter(|s| s["disposition"]["attached_pic"] != 1)
            .collect()
    };
    let videos = of("video");
    let audios = of("audio");
    let video = videos.first().copied();
    let wanted = codes(lang);
    let audio = audios
        .iter()
        .find(|s| wanted.contains(&s["tags"]["language"].as_str().unwrap_or_default()))
        .or_else(|| audios.iter().find(|s| s["disposition"]["default"] == 1))
        .or_else(|| audios.first())
        .copied();
    let index = |s: Option<&Value>| s.and_then(|s| s["index"].as_u64()).map(|i| i as usize);
    let codec = |s: Option<&Value>| {
        s.and_then(|s| s["codec_name"].as_str())
            .unwrap_or_default()
            .to_owned()
    };
    let video_ok = video.is_none()
        || (VIDEO_OK.contains(&codec(video).as_str())
            && !video.and_then(|v| v["pix_fmt"].as_str()).is_some_and(|p| {
                p.contains("10") || p.contains("12") || p.contains("422") || p.contains("444")
            }));
    let audio_ok = audio.is_none() || AUDIO_OK.contains(&codec(audio).as_str());
    // Le son retenu n'est pas le premier : le lecteur prendrait le premier.
    let first_audio = audios.first().copied();
    let audio_is_first = index(audio) == index(first_audio);
    let plan = if !video_ok {
        Plan::Video
    } else if !audio_ok {
        Plan::Audio
    } else if !CONTAINER_OK.contains(&ext) || !audio_is_first || audios.len() > 1 {
        Plan::Remux
    } else {
        Plan::Direct
    };
    Probe {
        plan,
        video: index(video),
        audio: index(audio),
        duration_secs: json["format"]["duration"]
            .as_str()
            .and_then(|d| d.parse().ok())
            .unwrap_or(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(video: &str, pix: &str, audios: &[(&str, &str)]) -> Value {
        let mut streams =
            vec![json!({ "index": 0, "codec_type": "video", "codec_name": video, "pix_fmt": pix })];
        for (i, (codec, lang)) in audios.iter().enumerate() {
            streams.push(json!({ "index": i + 1, "codec_type": "audio", "codec_name": codec, "tags": { "language": lang } }));
        }
        json!({ "streams": streams, "format": { "duration": "5400.5" } })
    }

    #[test]
    fn plans() {
        assert_eq!(
            plan(&file("h264", "yuv420p", &[("aac", "eng")]), "mp4", "fr").plan,
            Plan::Direct
        );
        assert_eq!(
            plan(&file("h264", "yuv420p", &[("aac", "eng")]), "mkv", "fr").plan,
            Plan::Remux
        );
        assert_eq!(
            plan(&file("h264", "yuv420p", &[("dts", "fre")]), "mkv", "fr").plan,
            Plan::Audio
        );
        assert_eq!(
            plan(&file("hevc", "yuv420p10le", &[("aac", "fre")]), "mkv", "fr").plan,
            Plan::Video
        );
        assert_eq!(
            plan(&file("h264", "yuv420p10le", &[("aac", "fre")]), "mp4", "fr").plan,
            Plan::Video
        );
    }

    #[test]
    fn audio_in_the_wanted_language() {
        let p = plan(
            &file("h264", "yuv420p", &[("aac", "eng"), ("aac", "fre")]),
            "mp4",
            "fr",
        );
        assert_eq!(p.audio, Some(2));
        assert_eq!(p.plan, Plan::Remux);
        assert_eq!(p.duration_secs, 5400.5);
    }
}
