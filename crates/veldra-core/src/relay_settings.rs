//! Settings specific to the server (Docker, NAS or Linux relay), changed from
//! Settings › Server in the app:
//!
//! - its updates, independent of the app (`ServerUpdate`);
//! - its resources, for small NAS devices (`Resources`);
//! - its web page (`PageWeb`).

use serde::{Deserialize, Serialize};

/// Server updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerUpdate {
    /// Install a verified version automatically (otherwise: "Install" button
    /// in the app).
    pub auto: bool,
    /// Install only at night, between 3:00 and 5:00 (server time).
    #[serde(rename = "nuit")]
    pub night: bool,
}

impl Default for ServerUpdate {
    fn default() -> Self {
        Self {
            auto: true,
            night: true,
        }
    }
}

/// Hours (start included, end excluded) of the night window.
pub const NIGHT: (u32, u32) = (3, 5);

impl ServerUpdate {
    /// Can we install now, at local hour `hour`?
    pub fn now_ok(&self, hour: u32) -> bool {
        !self.night || (NIGHT.0..NIGHT.1).contains(&hour)
    }
}

/// Offered resource profiles.
pub const PROFILES: [&str; 4] = ["petit", "normal", "libre", "perso"];

/// Server limits. The profile gives the values; "perso" keeps those
/// chosen by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Resources {
    #[serde(rename = "profil")]
    pub profile: String,
    /// Maximum memory in MB (0 = no limit). Beyond it, the service empties
    /// its caches and refuses new downloads.
    #[serde(rename = "memoire_mo")]
    pub memory_mb: u32,
    /// Processor cores used (0 = all).
    #[serde(rename = "coeurs")]
    pub cores: u8,
    /// Torrents active at the same time.
    pub torrents: u8,
    /// Connections to other peers, in total.
    pub connexions: u16,
}

impl Default for Resources {
    fn default() -> Self {
        Self::of("normal")
    }
}

impl Resources {
    /// Values of a profile.
    pub fn of(profile: &str) -> Self {
        let (memory_mb, cores, torrents, connexions) = match profile {
            "petit" => (512, 1, 3, 60),
            "libre" => (0, 0, 20, 1000),
            _ => (2048, 2, 8, 300),
        };
        Self {
            profile: if PROFILES.contains(&profile) {
                profile
            } else {
                "normal"
            }
            .into(),
            memory_mb,
            cores,
            torrents,
            connexions,
        }
    }

    pub fn sanitized(self) -> Self {
        if self.profile != "perso" {
            return Self::of(&self.profile);
        }
        Self {
            profile: self.profile,
            memory_mb: if self.memory_mb == 0 {
                0
            } else {
                self.memory_mb.clamp(256, 65_536)
            },
            cores: self.cores.min(64),
            torrents: self.torrents.clamp(1, 50),
            connexions: self.connexions.clamp(20, 2000),
        }
    }
}

/// Access to the server web page.
pub const ACCESS: [&str; 3] = ["public", "reseau", "tunnel"];

/// Server web page, turned on or off from the app.
///
/// - `public` (default, Damien's choice): reachable at the address of the
///   server from the Internet, over HTTPS (server certificate, fingerprint
///   shown in the app), limited login attempts.
/// - `tunnel`: the page only listens on the server itself (127.0.0.1);
///   the app opens it through an encrypted SSH tunnel (link
///   `http://localhost:...` on the PC). Nothing is opened to the Internet.
/// - `reseau`: the page listens on the local network and Tailscale (Docker
///   container, NAS, home server); any other address is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageWeb {
    pub active: bool,
    #[serde(rename = "acces")]
    pub access: String,
}

impl Default for PageWeb {
    fn default() -> Self {
        Self {
            active: false,
            access: "public".into(),
        }
    }
}

impl PageWeb {
    pub fn sanitized(mut self) -> Self {
        if !ACCESS.contains(&self.access.as_str()) {
            self.access = "public".into();
        }
        self
    }

    /// Only on the server itself (SSH tunnel).
    pub fn tunnel(&self) -> bool {
        self.access == "tunnel"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_window() {
        let m = ServerUpdate::default();
        assert!(!m.now_ok(2));
        assert!(m.now_ok(3));
        assert!(m.now_ok(4));
        assert!(!m.now_ok(5));
        let immediately = ServerUpdate { night: false, ..m };
        assert!(immediately.now_ok(14));
    }

    #[test]
    fn profiles_and_out_of_range_values() {
        assert_eq!(Resources::of("petit").memory_mb, 512);
        assert_eq!(Resources::of("inconnu").profile, "normal");
        // A fixed profile always takes back its values.
        let r = Resources {
            torrents: 40,
            ..Resources::of("petit")
        }
        .sanitized();
        assert_eq!(r.torrents, 3);
        let r = Resources {
            profile: "perso".into(),
            memory_mb: 10,
            cores: 200,
            torrents: 0,
            connexions: 5,
        }
        .sanitized();
        assert_eq!(
            (r.memory_mb, r.cores, r.torrents, r.connexions),
            (256, 64, 1, 20)
        );
    }

    #[test]
    fn web_page_unknown_access() {
        let p = PageWeb {
            active: true,
            access: "internet".into(),
        }
        .sanitized();
        assert_eq!(p.access, "public");
        let p: PageWeb = serde_json::from_str(r#"{"active":true}"#).unwrap();
        assert!(p.active && p.access == "public");
        let p: PageWeb = serde_json::from_str(r#"{"active":true,"acces":"tunnel"}"#).unwrap();
        assert!(p.sanitized().tunnel());
    }
}
