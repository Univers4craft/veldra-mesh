<div align="center">

# Veldra Mesh

**Peer-to-peer file sharing, 100% decentralized. No central server, no account to create anywhere.**

Windows · Linux · free software (GPL-3.0)

[![Latest release](https://img.shields.io/github/v/release/Veldra-opensource/veldra-mesh?label=release&color=2ea44f)](https://github.com/Veldra-opensource/veldra-mesh/releases/latest)
[![Status: in development](https://img.shields.io/badge/status-in%20development-orange)](#project-status)
[![Testers wanted](https://img.shields.io/badge/testers-wanted-blueviolet)](#testing-and-contributing)
[![Roadmap](https://img.shields.io/github/issues/Veldra-opensource/veldra-mesh/feuille%20de%20route?label=roadmap&color=5319e7)](https://github.com/users/Veldra-opensource/projects/1)
[![In progress](https://img.shields.io/github/issues/Veldra-opensource/veldra-mesh/en%20cours?label=in%20progress&color=fbca04)](https://github.com/Veldra-opensource/veldra-mesh/issues?q=is%3Aissue%20state%3Aopen%20label%3A%22en%20cours%22)
[![License](https://img.shields.io/github/license/Veldra-opensource/veldra-mesh)](LICENSE)

[Français](README.md) · **English**

[Download](https://site.veldra.cc/mesh/) · [Roadmap](https://github.com/users/Veldra-opensource/projects/1) · [Report a problem](https://github.com/Veldra-opensource/veldra-mesh/issues/new) · [How it works (French)](docs/FONCTIONNEMENT.md)

</div>

---

## What is Veldra Mesh?

Veldra Mesh is a desktop app to share and find files directly between users. There is **no central server**: no website to run, no database to breach, nothing anyone can switch off. Every Veldra is one peer among others, and the network exists as long as users are online.

- **Shared catalogue**: movies, series, music, books, games, software… Each share comes with a listing signed by its author that travels from peer to peer. Posters and summaries can be filled in automatically (TMDB, MusicBrainz, IGDB, with your own keys).
- **Built-in torrent engine**: nothing else to install. Downloads keep going with the window closed, thanks to the background service.
- **My shares**: pick a folder and it becomes a public torrent with its listing, visible to others.
- **Serverless identity**: your account is a key pair created on your PC and protected by your password. Nobody else holds it.
- **Chat and private messages**: one room per language, and end-to-end encrypted private messages.
- **Multilingual**: French, English, Spanish, German, Italian and (Brazilian) Portuguese.
- **Free sources by default**: the catalogue starts with Archive.org's public-domain and openly licensed collections.

Each user is responsible for what they share.

## Install

The **[site.veldra.cc/mesh](https://site.veldra.cc/mesh/)** page offers the right build for your system. Every file is also in the **[latest Release](https://github.com/Veldra-opensource/veldra-mesh/releases/latest)**, built by GitHub from this repository.

### Windows 10 and 11

| Your PC | File |
| --- | --- |
| 64-bit (most PCs) | `Veldra-Mesh-…-Windows-installateur.exe` |
| 32-bit | `Veldra-Mesh-…-Windows-32bits-installateur.exe` |
| ARM64 (Snapdragon, Surface Pro X…) | `Veldra-Mesh-…-Windows-ARM64-installateur.exe` |
| No installation (USB stick…) | `Veldra-Mesh-…-Windows-portable.zip`, `-32bits-portable.zip` or `-ARM64-portable.zip` |

The installer needs no administrator rights and adds Veldra Mesh to the Start menu. It checks your processor and points you to the right build if needed. Installers are not code-signed yet (Authenticode signing in preparation, [#19](https://github.com/Veldra-opensource/veldra-mesh/issues/19)): if Windows shows "Windows protected your PC", click **More info**, then **Run anyway**. Even once signed, this warning may still show for a few weeks, until Windows knows the certificate.

### Linux (x86_64)

| Distribution | Command or file |
| --- | --- |
| Debian, Ubuntu, Mint | `sudo apt install ./veldra-mesh_…_amd64.deb` |
| Fedora, openSUSE, RHEL | `sudo dnf install ./veldra-mesh-….x86_64.rpm` |
| Any, no installation | `Veldra-Mesh-…-x86_64.AppImage` (make it executable, then run it) |
| Any, installed in your account | `veldra-mesh-…-linux-x86_64.tar.gz`, then `./installer.sh` |
| Any, portable | `veldra-mesh-…-linux-x86_64-portable.tar.gz`, then `./veldra` |

Linux needs WebKitGTK 4.1 (`libwebkit2gtk-4.1-0` on Debian/Ubuntu, `webkit2gtk4.1` on Fedora), already present on most desktops.

### macOS 11 Big Sur and later (from the next release)

| Your Mac | File |
| --- | --- |
| Apple Silicon (M1, M2, M3, M4…) | `Veldra-Mesh-…-macOS-AppleSilicon.dmg` |
| Intel | `Veldra-Mesh-…-macOS-Intel.dmg` |

Open the `.dmg` and drag Veldra Mesh into **Applications**. The background service starts with your session (launchd agent). The app is not notarized by Apple yet: on first launch, macOS refuses to open it. Go to **System Settings › Privacy & Security** and click **Open Anyway** (macOS 14 and earlier: right-click the app › **Open**). You only need to do this once.

### NAS and home server (Docker)

To share around the clock without a PC switched on, the service also runs on a NAS (Synology, QNAP…) or a home server, as a Docker image for amd64 and arm64: `ghcr.io/veldra-opensource/veldra-mesh`. The app connects to it in **Settings › Server** (**Docker** or **NAS** tab), on the local network, with the container's token. Guide (Synology, QNAP, docker compose): [docs/DOCKER.md](docs/DOCKER.md#english).

### Updates

Windows and macOS builds, the Linux `installer.sh` archive and portable builds find new releases on their own: on GitHub first, from other Veldra peers if GitHub does not answer. A new release is downloaded and verified, then waits for you to click **Install** (Settings › Updates, where automatic installation can also be chosen). The `.deb`, `.rpm` and AppImage packages update by installing the new Release.

Every release is built reproducibly on GitHub, then signed on GitHub after manual approval. No PC publishes releases. Details and how to verify a binary (French): [docs/MISES-A-JOUR.md](docs/MISES-A-JOUR.md).

## Security and privacy

Veldra Mesh uses BitTorrent for files. As with any BitTorrent client, **your IP address is visible to the peers you exchange with**. Here is exactly what is encrypted and what is not.

| Exchange | Encrypted? | Details |
| --- | --- | --- |
| Private messages | ✅ End to end | Only the recipient can read them (X25519 + XChaCha20-Poly1305). Relaying peers only see encrypted bytes. |
| Chat (language rooms) | ✅ In transit | Encrypted service to service, but a room is public: any Veldra can read it. |
| Your account (private key) | ✅ On disk | Encrypted with your password (Argon2id + XChaCha20-Poly1305). A forgotten password cannot be recovered. |
| API keys (TMDB, IGDB…) | ✅ | Stored in the system keyring, never in a file. |
| Updates | ✅ Signed | Release manifest signed (Ed25519) on GitHub after manual approval, checked the same way whether it comes from GitHub or another peer, with each file's SHA-256 checksum. |
| Catalogue listings | ✅ Signed, encrypted in transit | The author is verified, and listings travel over Iroh (encrypted QUIC). Only exchanges with older versions still use unencrypted HTTP. |
| BitTorrent downloads | ❌ No | Torrent traffic is not encrypted, like most clients. |
| BitTorrent DHT | ❌ No | Standard BitTorrent, public by nature. |

### What an observer can see

- **That you use Veldra Mesh.** To find each other without a central server, every Veldra announces itself each day at an agreed address in the public BitTorrent DHT. That address is computed from the source code, which anyone can read: anyone (researcher, ISP, monitoring company) can query it and get the IP and port of every Veldra online that day. This is a trade-off of any open, serverless network: a secret built into the software would be known to everyone who installs it.
- **What you share.** As with any BitTorrent client, every torrent you download or share announces your IP on the public DHT for that torrent.
- **Private torrents are never shared.** A `.torrent` marked "private" (BEP 27) by its tracker is refused, so content meant for a closed circle is never exposed on the public DHT.
- **Ports are not opened on their own.** UPnP is off by default: you decide whether to open your ports in **Settings › Network**.

### A VPN is recommended

To hide your IP address and traffic, use a VPN. In **Settings › VPN**, pick your VPN's network adapter: Veldra Mesh will only use it, and **cuts everything** (DHT, peers, trackers) if the VPN drops, then resumes on its own when it comes back. With no VPN selected, a warning reminds you that your public IP is visible.

If your VPN opens a port (Proton VPN with “Port forwarding”, over NAT-PMP), Veldra Mesh asks for it, renews it every 45 seconds and follows its changes on every reconnection: others can connect to you even behind the VPN.

### Other protections

- Peers announced with a local or private address are ignored, so a malicious peer cannot target your local network.
- Received listings are verified (signature) and bounded field by field.
- The code contains no keys, no accounts and no IP addresses: everything personal stays on your PC.

Found a vulnerability? Please don't post it in an issue: use **[Report a vulnerability](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/new)** (the repository's Security tab).

## Roadmap

👉 **[See the live roadmap](https://github.com/users/Veldra-opensource/projects/1)**

Each piece of work is an issue labelled [`feuille de route`](https://github.com/Veldra-opensource/veldra-mesh/issues?q=is%3Aissue%20label%3A%22feuille%20de%20route%22) (roadmap) and sits on the board under **Idées** (ideas), **Prévu** (planned), **En cours** (in progress) or **Fait** (done). The board moves as development goes, and an issue closes itself (Done column) when the work ships.

**Current priority: robustness.** New features are on hold while security and reliability are strengthened. In progress:

- [Signed Windows installers](https://github.com/Veldra-opensource/veldra-mesh/issues/19): Authenticode signing on GitHub, key kept in an HSM, for fewer SmartScreen warnings; the workflow is ready and waits for the certificate ([docs/SIGNATURE-WINDOWS.md](docs/SIGNATURE-WINDOWS.md), in French)

Already done:

- New Settings › Server page (next release): several saved servers (Linux, Docker, NAS) in a bar at the top, status banner with actions (web page, restart, stop), Overview, Sharing, Resources, Remote access, Updates, Security and Log tabs, 4-step add wizard, “Apply to server” bar for changed settings, and a button to open the server's firewall (ufw or firewalld)
- [Asking connected Veldra users when nobody is found](https://github.com/Veldra-opensource/veldra-mesh/issues/173) (next release): after 2 minutes without any peer, a download asks the connected Veldra users whether they are sharing that file right now; those who answer yes (automatically) are plugged in as peers, and the “Please wait” box says so. Yes/no answer for that one file only, never a list, with quotas against abuse
- Docker, NAS and Linux server (next release): **server updates independent from the app** (signed `serveur-vX.Y.Z` versions, installed by themselves at night, automatic return to the previous version if the new one does not start) **small NAS mode** (memory, CPU, active torrents and connections capped) , **server key backup** (file encrypted with the account password) , **alerts** (server offline, disk almost full, update installed or failed) , **one-click install** (Synology, QNAP, Unraid, Portainer, TrueNAS: ready file with the token, server found by itself on the local network) and **server web page** (the same interface as the app, same account, password never sent, turned on from the app: over the Internet in HTTPS, on the local network or through an SSH tunnel), in Settings › Server
- [System notifications while the window is closed](https://github.com/Veldra-opensource/veldra-mesh/issues/164) (next release): a new Home notification (episode, request available, download finished…) also shows as a Windows toast or a Linux desktop notification when the window is closed; clicking it opens Veldra Mesh on it; can be turned off in Settings › Display
- Ten new features (next version): sharing duration chosen per torrent (1, 2, 7 or 30 days); follow a sharer (Discover › Followed channels, with a notification for each new entry); subtitles in the viewer (files from the torrent, .srt added by hand, OpenSubtitles search with your own key); playback resume and "watched" mark; "Watch later" list; keyword alerts (tab in Requests); "Statistics" app on the Home screen; the same file published several times grouped into one card; Plex / Jellyfin style library through hard links, without stopping sharing; interface in Spanish, German, Italian and Portuguese
- [Choose where to download](https://github.com/Veldra-opensource/veldra-mesh/issues/157) (next release): in Settings › Downloads, a listing's Download button sends the torrent to Veldra Mesh, to your torrent software (qBittorrent, Deluge or Transmission through their web interface; µTorrent, BitTorrent or any other by opening the magnet link), to your seedbox, or asks every time; an arrow next to the button picks another place for a single torrent
- [Publish from the seedbox](https://github.com/Veldra-opensource/veldra-mesh/issues/146) (next version): in My shares › Seedbox, “Publish to the catalogue” (or “Publish all”) creates the signed listing of a finished torrent on your seedbox (qBittorrent, Transmission, Deluge, rTorrent); the seedbox does the sharing, nothing is downloaded to the PC, and private torrents are refused
- [VPN-opened port followed automatically](https://github.com/Veldra-opensource/veldra-mesh/issues/147) (next release): with Proton VPN (“Port forwarding”) or another VPN that speaks NAT-PMP, Veldra Mesh asks for the port, renews it every 45 seconds and, when it changes on a reconnection, the torrent engine listens on it and announces it right away; port, public address and state in Settings › VPN
- [Sharer reputation](https://github.com/Veldra-opensource/veldra-mesh/issues/29) (next release): each sharer gets a score computed on your PC from signed reviews (yours and those of trusted sharers weigh more); a "Doubtful" or "Trap reported" badge on cards, full reputation on the listing, badly rated sharers' listings sorted last, and Settings › Catalogue to hide those reported as traps (default) or doubtful ones too
- [Integrations through plugins](https://github.com/Veldra-opensource/veldra-mesh/issues/63) (next release): "catalogue changed" and "download finished" events, read-only "Shares" permission, a [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md) guide and three example plugins in [docs/exemples-plugins](docs/exemples-plugins)
- ["Service busy" when opening a listing](https://github.com/Veldra-opensource/veldra-mesh/issues/123): fixed in 0.3.8, counting listings no longer blocks opening them
- [Version 0.3.9](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.9): Settings › Server split into three tabs (Linux, Docker, NAS), and a relay wiki focused on Docker
- [Version 0.3.8](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.8): fix, "Add a share" opens again on Linux
- [Version 0.3.7](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.7): rescan the whole database, Wiki under Community, "My listings / Others" filter, "Check" sources button, Torznab on the relay server to connect your own Prowlarr ([#106](https://github.com/Veldra-opensource/veldra-mesh/issues/106)), share a folder item by item ([#124](https://github.com/Veldra-opensource/veldra-mesh/issues/124)), new messages shown without scrolling, and a batch of fixes
- [Ratings, reviews and a chat room per listing](https://github.com/Veldra-opensource/veldra-mesh/issues/16): 1 to 5 stars and a signed review per torrent (quality, version, subtitles), passed from Veldra to Veldra with the average shown on catalogue cards, and a small discussion for each listing
- [Version 0.3.6](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.6): the service stays responsive even under heavy load (no more “service busy” or “too many open files” crash), catalogue thumbnails load on their own, and GitHub is checked for a new version every 10 minutes (“Check for updates” card)
- [Add your own trackers](https://github.com/Veldra-opensource/veldra-mesh/issues/62) to a torrent you share or download, by hand: they stay on your PC, the published torrent and listing do not change, and “Check” shows what each tracker knows
- [Local Torznab API](https://github.com/Veldra-opensource/veldra-mesh/issues/61): Prowlarr, Sonarr and Radarr search your catalogue like an indexer, with their own key (Settings › Torznab), on this PC or, if you open it, from your local network
- [VPN fix in 0.3.5](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.5): Veldra's own DHT node, Iroh and web requests are also bound to the VPN adapter (Linux and macOS), even with a VPN that does not take the whole connection
- [Dashboard listing page and NFO for shares](https://github.com/Veldra-opensource/veldra-mesh/pull/92): everything on one page in three columns (actions, description and NFO, torrent health and sharer); a share's .nfo is published with its listing
- Received letters marked as read when opened, unread-notification badge in the sidebar, “I have it › Choose” responds to clicks, SSH connections to the relay server without multi-minute waits
- [Block someone in chat and private messages](https://github.com/Veldra-opensource/veldra-mesh/issues/102): clicking a name in the chat opens their card (private message, reply, block); in private messages, the "⋯" menu lets you block, unblock, copy their key or delete the conversation from this PC. Their private messages received after the block are refused, without them knowing
- [Security fixes in 0.3.4](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.4), reported by aritmp: the torrent engine is bound to the VPN adapter on Linux, macOS and Windows ([advisory](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/GHSA-8hww-hwmq-86j9)); private-message routes can no longer be hijacked and pickups are proven ([advisory](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/GHSA-p3vw-f469-p2v4), partial fix); a magnet link's `.torrent` is only fetched from a public address and verified ([advisory](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/GHSA-98wv-8xjh-56h6)); the local API token is only sent to the real service ([advisory](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/GHSA-h963-68w2-4688)); local-network announces are bounded ([advisory](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/GHSA-8hm5-85cv-5hmq))
- [Hourly speed schedule](https://github.com/Veldra-opensource/veldra-mesh/issues/18): a 7 days × 24 hours grid in Settings › Downloads to limit upload and download speeds at certain hours (full speed at night, limited during the day…), without restarting downloads
- [Archive.org torrents no longer stuck at 0%](https://github.com/Veldra-opensource/veldra-mesh/issues/82): when nobody shares them, pieces come straight from Archive.org's servers (the .torrent's web seeds), each one verified before it is written, then the file is shared peer to peer
- [NAS build (Docker)](https://github.com/Veldra-opensource/veldra-mesh/issues/10): amd64/arm64 Docker image for Synology, QNAP or a home server, managed from Settings › Server over a direct connection (local network only, requests signed with the container's token), with NAS folders to share (see [docs/DOCKER.md](docs/DOCKER.md#english))
- [Answer a request with an existing share](https://github.com/Veldra-opensource/veldra-mesh/issues/75): "I have it" lists your shares, closest matches first; the one you pick is linked to the requested work and the requester is notified
- [One torrent per subfolder for big folders](https://github.com/Veldra-opensource/veldra-mesh/issues/76): the "Library" option in My shares turns each subfolder into its own torrent, with its own listing
- [Latest received listings first in the catalogue](https://github.com/Veldra-opensource/veldra-mesh/issues/84): "Recently added" follows the date a listing reached this PC, not only its publication date
- [Pasting a port on Linux no longer crashes the app](https://github.com/Veldra-opensource/veldra-mesh/issues/77): port fields are text fields in Settings › Network and Server, pasting with spaces or “host:port” works, an invalid port is flagged instead of being saved
- [Iroh connection shown](https://github.com/Veldra-opensource/veldra-mesh/issues/73): "Iroh: direct" or "via relay" instead of "Reachable", which becomes "Open ports" (torrents, relay)
- [Delete a share](https://github.com/Veldra-opensource/veldra-mesh/issues/72) from My shares, even one in error: it stops being shared, its listing is withdrawn, and the files stay on disk
- [macOS version](https://github.com/Veldra-opensource/veldra-mesh/issues/39): Apple Silicon and Intel .dmg, built and signed on GitHub, updates included (since 0.3.3)
- [Private messages from older versions no longer lost](https://github.com/Veldra-opensource/veldra-mesh/issues/70): a refused message stays with the sender, who retries instead of thinking it was delivered
- [Fixes after testing 0.3.2 on Windows](https://github.com/Veldra-opensource/veldra-mesh/issues/64): version and licence in About, squashed labels, firewall instructions for each system, download diagnosis, mesh counts, a single window on launch
- [Social layer on Iroh](https://github.com/Veldra-opensource/veldra-mesh/issues/4): see and reach peers behind CGNAT (4G/5G), with no mandatory external server
- [What an observer can see](https://github.com/Veldra-opensource/veldra-mesh/issues/20): DHT rendezvous and the private flag explained above
- [No more flashing console windows](https://github.com/Veldra-opensource/veldra-mesh/issues/30) on Windows
- [Updates visible from 0.3.0](https://github.com/Veldra-opensource/veldra-mesh/issues/31): the case of « Veldra-opensource » no longer blocks anything, fixed in 0.3.1
- [Updates signed on GitHub](https://github.com/Veldra-opensource/veldra-mesh/issues/5) after manual approval, peer to peer as fallback
- [Refuse private torrents](https://github.com/Veldra-opensource/veldra-mesh/issues/6) instead of stripping their private flag
- [Quotas and stronger proof of work](https://github.com/Veldra-opensource/veldra-mesh/issues/7) for stored mail
- [UPnP off by default](https://github.com/Veldra-opensource/veldra-mesh/issues/8)
- ["Generate a .torrent" button](https://github.com/Veldra-opensource/veldra-mesh/issues/9) on listings
- [Startup no longer hangs](https://github.com/Veldra-opensource/veldra-mesh/issues/32) when a download's .torrent file has gone missing
- [Proof of work for private messages](https://github.com/Veldra-opensource/veldra-mesh/issues/38) left with another Veldra
- [Plugin updates under control](https://github.com/Veldra-opensource/veldra-mesh/issues/37): manual by default, never automatic for a plugin that reads your data and talks to the internet, and a signed pull list
- [Per-key listing quota](https://github.com/Veldra-opensource/veldra-mesh/issues/24): one key can no longer flood everyone's catalogue, and publishing a lot takes proof of work
- [qBittorrent 5 seedbox](https://github.com/Veldra-opensource/veldra-mesh/issues/53): recent qBittorrent versions connect again, and error messages give the real cause (HTTPS, certificate, port, banned IP)
- [rTorrent / ruTorrent seedbox](https://github.com/Veldra-opensource/veldra-mesh/issues/57): paste the ruTorrent address (or the rTorrent /RPC2 endpoint) and follow torrents, speeds, ratio and free space as with qBittorrent
- [Hide everything from a sharer](https://github.com/Veldra-opensource/veldra-mesh/issues/23) in the catalogue (spam, booby-trapped files)
- [Search other Veldra](https://github.com/Veldra-opensource/veldra-mesh/issues/15): when your search finds few listings, about twenty connected Veldra are asked
- [Shared torrent health](https://github.com/Veldra-opensource/veldra-mesh/issues/17): Veldra share their DHT checks, and listings whose torrent is dead are hidden until it comes back
- [Optional network word](https://github.com/Veldra-opensource/veldra-mesh/issues/33): a DHT rendezvous (and Iroh relay rendezvous) that only those who know the word can compute
- [Warning when a torrent contains a program](https://github.com/Veldra-opensource/veldra-mesh/issues/25) (Windows, Linux, macOS, Android) while the listing claims a movie, a series or an album: red warning, automatic pause, and "Check the files" before downloading

Ideas under consideration are in the board's **Idées** column. Your opinion matters, comment on the issues.

## Project status

Veldra Mesh is **in active development**. It works day to day, but expect bugs and changes between releases. **We are looking for testers** on Windows and Linux, especially:

- behind a 4G/5G box or CGNAT;
- on 32-bit or ARM64 Windows;
- on a variety of Linux distributions.

## Testing and contributing

- **Test**: install the latest release and tell us what works or not in an [issue](https://github.com/Veldra-opensource/veldra-mesh/issues/new). Include your system, the Veldra Mesh version and what you were doing. Issues in English are welcome.
- **Give feedback**: comment on the [roadmap](https://github.com/users/Veldra-opensource/projects/1) issues.
- **Write code**: pull requests are welcome. For a large change, open an issue first to discuss it. The repository follows a few rules:
  - no secrets, IP addresses or personal accounts in the code or its history;
  - no inline CSS or JavaScript in the UI (the window's CSP forbids it);
  - `cargo test --workspace` must pass.
- **Translate**: the UI exists in French, English, Spanish, German, Italian and Portuguese (`app/ui/js/locales/`). Fixes and other languages are welcome.

### Building from source

Requirements: stable Rust (1.80 or later). On Windows, WebView2 and the Visual Studio C++ build tools. On Debian/Ubuntu:

```sh
sudo apt install libwebkit2gtk-4.1-dev libssl-dev librsvg2-dev build-essential
```

```sh
cargo test --workspace      # tests
cargo build --workspace     # builds the app (veldra) and the service (veldrad)
./target/debug/veldra       # runs the app, which starts the service
```

The UI also opens in a browser with an in-memory fake service: `cd app/ui && python3 -m http.server 8765`, then `http://localhost:8765`.

### Code layout

| Folder | Role |
| --- | --- |
| `crates/veldra-core` | UI-less core: identity, encryption, listings, rules. |
| `service` | `veldrad` background service: DHT, torrent engine, catalogue, messaging, local API. |
| `app/src-tauri` | Tauri 2 app. |
| `app/ui` | HTML/CSS/JS UI, no framework. |
| `outils/docker` | Docker image launcher (NAS), see the `Dockerfile` at the root. |
| `docs` | Detailed docs (in French): [how it works](docs/FONCTIONNEMENT.md), [updates](docs/MISES-A-JOUR.md), [server relay](docs/RELAIS.md), [NAS Docker](docs/DOCKER.md), [Shop](docs/BOUTIQUE.md), [plugins](docs/PLUGINS.md). |

## Contributors

Thanks to everyone who contributed code:

- **Geoffrey Vogel** ([@GeoffreyVogel1](https://github.com/GeoffreyVogel1)): optional network word for the DHT rendezvous (#33).
- **aritmp** ([@aritmp](https://github.com/aritmp)): private messages from older versions no longer lost (#70), listings dated in the future refused (#36), GitHub Actions pinned to commit SHAs (#35), five vulnerabilities reported and fixed in 0.3.4 (VPN, private messages, magnet links, local API, local network).

## License

Veldra Mesh is free software under the **GNU GPL version 3**. See [LICENSE](LICENSE).
