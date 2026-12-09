//! Commandes de lecture envoyées à la télé (SOAP UPnP AVTransport) :
//! donner l'adresse de la vidéo, lire, mettre en pause, arrêter.

use super::http;

const SERVICE: &str = "urn:schemas-upnp-org:service:AVTransport:1";

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn call(control: &str, action: &str, args: &str) -> anyhow::Result<()> {
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\">\
<s:Body><u:{action} xmlns:u=\"{SERVICE}\"><InstanceID>0</InstanceID>{args}</u:{action}></s:Body></s:Envelope>"
    );
    let soap_action = format!("\"{SERVICE}#{action}\"");
    http::post(
        control,
        &[
            ("Content-Type", "text/xml; charset=\"utf-8\""),
            ("SOAPAction", &soap_action),
        ],
        &body,
    )
    .map(|_| ())
}

/// Fiche DIDL-Lite décrivant la vidéo (titre et type), exigée par
/// beaucoup de télés.
fn didl(url: &str, title: &str, mime: &str) -> String {
    let class = if mime.starts_with("audio/") {
        "object.item.audioItem.musicTrack"
    } else {
        "object.item.videoItem"
    };
    format!(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\">\
<item id=\"0\" parentID=\"-1\" restricted=\"1\"><dc:title>{}</dc:title><upnp:class>{class}</upnp:class>\
<res protocolInfo=\"http-get:*:{}:DLNA.ORG_OP=01;DLNA.ORG_CI=0\">{}</res></item></DIDL-Lite>",
        escape(title),
        escape(mime),
        escape(url)
    )
}

/// Envoie la vidéo à la télé et lance la lecture.
pub fn play_url(control: &str, url: &str, title: &str, mime: &str) -> anyhow::Result<()> {
    // Certaines télés refusent une nouvelle adresse pendant une lecture.
    let _ = call(control, "Stop", "");
    let args = format!(
        "<CurrentURI>{}</CurrentURI><CurrentURIMetaData>{}</CurrentURIMetaData>",
        escape(url),
        escape(&didl(url, title, mime))
    );
    call(control, "SetAVTransportURI", &args)?;
    play(control)
}

pub fn play(control: &str) -> anyhow::Result<()> {
    call(control, "Play", "<Speed>1</Speed>")
}

pub fn pause(control: &str) -> anyhow::Result<()> {
    call(control, "Pause", "")
}

pub fn stop(control: &str) -> anyhow::Result<()> {
    call(control, "Stop", "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaped_title() {
        let d = didl(
            "http://192.168.1.2:47816/ab/v.mkv",
            "Tom & Jerry <1>",
            "video/x-matroska",
        );
        assert!(d.contains("Tom &amp; Jerry &lt;1&gt;"));
        assert!(d.contains("http-get:*:video/x-matroska:"));
    }
}
