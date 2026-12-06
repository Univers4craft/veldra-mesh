//! Préparation d'une copie lisible avec FFmpeg, avec sa progression. Le
//! fichier d'origine n'est jamais modifié.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::Stdio;

use super::install::tool;
use super::probe::{Plan, Probe};

/// Arguments FFmpeg selon le plan.
pub fn args(p: &Probe, input: &Path, output: &Path) -> Vec<String> {
    let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-y", "-i"]
        .map(String::from)
        .to_vec();
    a.push(input.to_string_lossy().into_owned());
    if let Some(v) = p.video {
        a.extend(["-map".into(), format!("0:{v}")]);
    }
    if let Some(au) = p.audio {
        a.extend(["-map".into(), format!("0:{au}")]);
    }
    a.extend(["-sn", "-dn"].map(String::from));
    match p.plan {
        Plan::Video => a.extend(
            [
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "21",
                "-pix_fmt",
                "yuv420p",
                // Au plus 1080p : une 4K se lirait mal et serait longue à convertir.
                "-vf",
                "scale='min(1920,iw)':-2",
            ]
            .map(String::from),
        ),
        _ => a.extend(["-c:v", "copy"].map(String::from)),
    }
    match p.plan {
        Plan::Remux | Plan::Direct => a.extend(["-c:a", "copy"].map(String::from)),
        Plan::Audio | Plan::Video if p.audio.is_some() => {
            a.extend(["-c:a", "aac", "-b:a", "192k", "-ac", "2"].map(String::from))
        }
        _ => {}
    }
    a.extend(
        [
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
            "-progress",
            "pipe:1",
            "-nostats",
        ]
        .map(String::from),
    );
    a.push(output.to_string_lossy().into_owned());
    a
}

/// Lance la conversion ; `progress` reçoit l'avancement (0 à 1).
pub fn run(
    p: &Probe,
    input: &Path,
    output: &Path,
    mut progress: impl FnMut(f64),
) -> anyhow::Result<()> {
    let ffmpeg = tool("ffmpeg").ok_or_else(|| anyhow::anyhow!("FFmpeg absent."))?;
    let mut cmd = veldra_core::process::command(ffmpeg);
    cmd.args(args(p, input, output))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    // Les messages d'erreur sont lus à part, pour ne pas bloquer FFmpeg.
    let stderr = child.stderr.take();
    let errors = std::thread::spawn(move || {
        let mut tail = Vec::new();
        if let Some(err) = stderr {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                tail.push(line);
                if tail.len() > 8 {
                    tail.remove(0);
                }
            }
        }
        tail.join("\n")
    });
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if let Some(us) = line
                .strip_prefix("out_time_us=")
                .or_else(|| line.strip_prefix("out_time_ms="))
                .and_then(|v| v.trim().parse::<f64>().ok())
            {
                if p.duration_secs > 0.0 {
                    progress((us / 1e6 / p.duration_secs).clamp(0.0, 0.99));
                }
            }
        }
    }
    let status = child.wait()?;
    let tail = errors.join().unwrap_or_default();
    anyhow::ensure!(status.success(), "La conversion a échoué : {}", tail.trim());
    progress(1.0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let p = Probe {
            plan: Plan::Audio,
            video: Some(0),
            audio: Some(2),
            duration_secs: 10.0,
        };
        let a = args(&p, Path::new("in.mkv"), Path::new("out.mp4")).join(" ");
        assert!(a.contains("-map 0:0 -map 0:2"));
        assert!(a.contains("-c:v copy"));
        assert!(a.contains("-c:a aac"));
        let p = Probe {
            plan: Plan::Video,
            ..p
        };
        assert!(args(&p, Path::new("in.mkv"), Path::new("out.mp4"))
            .join(" ")
            .contains("libx264"));
    }
}
