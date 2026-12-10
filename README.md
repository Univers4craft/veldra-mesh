<div align="center">

<a href="README.fr.md"><img src="docs/images/vitrine/langue-fr.svg" alt="Lire cette page en français" height="64"></a>&nbsp;&nbsp;&nbsp;<a href="README.md"><img src="docs/images/vitrine/langue-en-actif.svg" alt="English (current page)" height="64"></a>

### 🇫🇷 Vous parlez français ? **[Toute la page en français ici → README.fr.md](README.fr.md)**

<br>

<img src="docs/images/vitrine/logo.svg" alt="" width="96">

# Veldra Mesh

**Peer-to-peer file sharing, with no server.**<br>
A shared catalogue, a built-in torrent engine, chat and private messages,<br>
with no account anywhere and nothing anyone can switch off.

[![Latest release](https://img.shields.io/github/v/release/Veldra-opensource/veldra-mesh?label=release&color=2ea44f)](https://github.com/Veldra-opensource/veldra-mesh/releases/latest)
[![License GPL-3.0](https://img.shields.io/github/license/Veldra-opensource/veldra-mesh)](LICENSE)
[![Windows · Linux · macOS](https://img.shields.io/badge/Windows%20%C2%B7%20Linux%20%C2%B7%20macOS-4f7cff)](#install)
[![Roadmap](https://img.shields.io/badge/roadmap-live-5319e7)](https://github.com/users/Veldra-opensource/projects/1)
[![Testers wanted](https://img.shields.io/badge/testers-wanted-orange)](#testing-and-contributing)

<a href="https://github.com/Veldra-opensource/veldra-mesh/releases/latest"><img src="docs/images/vitrine/telecharger-windows-en.svg" alt="Download for Windows" height="56"></a>
<a href="https://github.com/Veldra-opensource/veldra-mesh/releases/latest"><img src="docs/images/vitrine/telecharger-linux-en.svg" alt="Download for Linux" height="56"></a>
<a href="https://github.com/Veldra-opensource/veldra-mesh/releases/latest"><img src="docs/images/vitrine/telecharger-macos-en.svg" alt="Download for macOS" height="56"></a>
<a href="docs/DOCKER.md#english"><img src="docs/images/vitrine/telecharger-docker-en.svg" alt="Install on a NAS with Docker" height="56"></a>

<br><br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/captures/catalogue-en-sombre.webp">
  <img src="docs/images/captures/catalogue-en-clair.webp" alt="The Veldra Mesh catalogue: films, series, music, books and software shared by other users" width="100%">
</picture>

</div>

## In a nutshell

Veldra Mesh is a desktop app to **find, download and share files directly between users**. There is **no central server**: no website to run, no database to breach, nothing anyone can shut down. Every Veldra is one peer among others, and the network exists as long as users are online.

<table>
<tr>
<td width="33%" valign="top">

### 🌐 Serverless
Veldras find each other through the BitTorrent DHT and [Iroh](https://iroh.computer), even behind a 4G/5G router. Nobody owns the network.

</td>
<td width="33%" valign="top">

### 🔑 Your account stays with you
No email, no online sign-up: your account is a key pair created on your PC and protected by your password.

</td>
<td width="33%" valign="top">

### 📦 All in one
Catalogue, torrent engine, player, chat and private messages in a single app. Nothing else to install.

</td>
</tr>
</table>

## What you can do

<table>
<tr>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/captures/fiche-en-sombre.webp">
  <img src="docs/images/captures/fiche-en-clair.webp" alt="A catalogue listing: available copies, reviews, sharer and details">
</picture>

**Browse a shared catalogue.** Films, series, music, books, games, software… Each share has its own listing, signed by its author, with poster and summary (TMDB, MusicBrainz, IGDB with your own keys), ratings and reviews, and a small discussion.

</td>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/captures/telechargements-en-sombre.webp">
  <img src="docs/images/captures/telechargements-en-clair.webp" alt="The Downloads page with each torrent's progress">
</picture>

**Download without installing anything else.** The torrent engine is built in and keeps going with the window closed. You can also send a torrent to your qBittorrent, Deluge, Transmission or seedbox.

</td>
</tr>
<tr>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/captures/partages-en-sombre.webp">
  <img src="docs/images/captures/partages-en-clair.webp" alt="My shares: folders shared from this PC">
</picture>

**Share a folder in one click.** It becomes a public torrent with its listing, visible to others. Choose how long to seed, share from a seedbox, or around the clock from a NAS.

</td>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/captures/chat-en-sombre.webp">
  <img src="docs/images/captures/chat-en-clair.webp" alt="The chat room">
</picture>

**Talk.** One room per language, end-to-end encrypted private messages, requests ("does anyone have…?") and sharer channels to follow.

</td>
</tr>
<tr>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/captures/accueil-en-sombre.webp">
  <img src="docs/images/captures/accueil-en-clair.webp" alt="The Home screen, with its apps and windows">
</picture>

**A Home screen your way.** What's new in the catalogue, series tracker, statistics, sharing goals, duplicates… in small windows you arrange as you like.

</td>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/captures/maillage-en-sombre.webp">
  <img src="docs/images/captures/maillage-en-clair.webp" alt="The Mesh: Veldras connected right now">
</picture>

**Watch the network live.** The Mesh shows the Veldras connected right now, with no nickname or address, and how you are linked (direct or through a relay).

</td>
</tr>
</table>

### And also

- 🛡️ **Protection against traps**: sharer reputation, a red alert when a "film" contains a program, sharers you can hide.
- 🔒 **Your VPN is respected**: Veldra Mesh only uses your VPN's network adapter and cuts everything if it disconnects. Proton VPN port forwarding followed automatically.
- 🗂️ **Plex / Jellyfin-style library**, subtitles, resume playback, "Watch later" list, keyword alerts.
- 🔌 **Plugins and Torznab**: Prowlarr, Sonarr and Radarr search your catalogue like an indexer.
- 🖥️ **Home server**: the service also runs on a NAS or a Linux server, managed from the app.
- 🌍 **Six languages**: English, French, Spanish, German, Italian, (Brazilian) Portuguese.
- 🔄 **Signed updates**: checked before install, from GitHub or from other Veldras.

## Install

Every build is in the **[latest Release](https://github.com/Veldra-opensource/veldra-mesh/releases/latest)**, compiled by GitHub from this repository. The page [site.veldra.cc/mesh](https://site.veldra.cc/mesh/) also offers the right build for your system.

**Backup copy:** <https://git.veldra.cc/veldra-opensource/veldra-mesh>. If GitHub is ever unreachable, the code, the latest downloadable builds and the issues remain available there (public read-only copy, updated every hour).

File names are in French: *installateur* = installer, *32bits* = 32-bit.

| System | File to download |
| --- | --- |
| **Windows 10 / 11** (most PCs) | `Veldra-Mesh-…-Windows-installateur.exe` |
| Windows 32-bit · ARM64 (Snapdragon, Surface Pro X) | `…-Windows-32bits-installateur.exe` · `…-Windows-ARM64-installateur.exe` |
| Windows, no install | `…-Windows-portable.zip` |
| **Debian, Ubuntu, Mint** | `sudo apt install ./veldra-mesh_…_amd64.deb` |
| **Fedora, openSUSE, RHEL** | `sudo dnf install ./veldra-mesh-….x86_64.rpm` |
| Any Linux distribution | `…-x86_64.AppImage`, or `…-linux-x86_64.tar.gz` then `./installer.sh` (automatic updates) |
| **macOS 11+**, Apple Silicon (M1…M4) · Intel | `…-macOS-AppleSilicon.dmg` · `…-macOS-Intel.dmg` |
| **NAS / server** (Synology, QNAP, Unraid…) | Docker image `ghcr.io/veldra-opensource/veldra-mesh`, see [docs/DOCKER.md](docs/DOCKER.md#english) |

<details>
<summary><b>Windows says "Windows protected your PC"</b></summary>

The installers are not signed yet (signing in progress, [#19](https://github.com/Veldra-opensource/veldra-mesh/issues/19)). Click **More info**, then **Run anyway**. The installer needs no administrator rights, adds Veldra Mesh to the Start menu and checks that you picked the right build for your processor.
</details>

<details>
<summary><b>macOS refuses to open the app</b></summary>

The app is not notarized by Apple yet. On first launch, go to **System Settings › Privacy & Security** and click **Open Anyway** (macOS 14 and earlier: right-click the app › **Open**). You only need to do this once.
</details>

<details>
<summary><b>Linux: dependencies</b></summary>

Veldra Mesh needs WebKitGTK 4.1 (`libwebkit2gtk-4.1-0` on Debian/Ubuntu, `webkit2gtk4.1` on Fedora), already present on most desktops.
</details>

**Updates.** Windows, macOS, the Linux `installer.sh` archive and the portable builds find new versions on their own. Each version is built reproducibly on GitHub, signed after manual approval, then checked by your Veldra before it waits for your click on **Install**. The `.deb`, `.rpm` and AppImage packages update by installing the new Release. Details: [docs/UPDATES.md](docs/UPDATES.md).

## How it works

```mermaid
flowchart LR
    A["💻 Your Veldra<br/>app + service"] <-->|"DHT + Iroh<br/>signed listings, chat, messages"| B["🌐 Other Veldras"]
    A <-->|"BitTorrent<br/>the files"| C["📦 BitTorrent peers"]
```

1. **A service runs in the background** (`veldrad`): DHT node, torrent engine, catalogue, messaging. It keeps going when the window is closed.
2. **Veldras find each other without a server**: each one announces itself daily at an agreed address in the BitTorrent DHT, then they talk over Iroh (encrypted QUIC), even behind a CGNAT.
3. **Listings travel from peer to peer**, signed by their author (Ed25519) and checked on arrival. Each PC builds its own catalogue.
4. **Files move over BitTorrent**, compatible with every existing client.

The detailed design is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Security and privacy

| Exchange | Encrypted? |
| --- | --- |
| Private messages | ✅ End to end (X25519 + XChaCha20-Poly1305) |
| Chat, catalogue listings | ✅ In transit (Iroh, QUIC). A room is still public: any Veldra can read it. |
| Your account | ✅ Private key encrypted with your password (Argon2id) |
| Updates | ✅ Signed (Ed25519) and checked, SHA-256 checksum of each file |
| BitTorrent downloads and DHT | ❌ No, like most BitTorrent clients |

> [!IMPORTANT]
> As with any BitTorrent client, **your IP address is visible to the peers you exchange with**, and anyone can find out that you use Veldra Mesh. A **VPN is recommended**: in **Settings › VPN**, Veldra Mesh binds to its network adapter and cuts everything if the VPN drops.

<details>
<summary><b>What an observer can see, and other protections</b></summary>

- **That you use Veldra Mesh.** To find each other without a central server, every Veldra announces itself each day at an address in the public BitTorrent DHT, computable from the source code. Anyone can query it and get the IP and port of the Veldras online that day. An [optional network word](https://github.com/Veldra-opensource/veldra-mesh/issues/33) gives a meeting point only those who know it can compute.
- **What you share.** Every torrent you download or share announces your IP on the public DHT for that torrent.
- **Private torrents are never shared**: a `.torrent` marked "private" (BEP 27) is refused.
- **Ports don't open on their own**: UPnP is off by default.
- Peers announced with a local or private address are ignored, so a malicious peer cannot target your local network.
- Incoming listings are checked (signature) and bounded field by field, with a quota per key.
- API keys (TMDB, IGDB…) are stored in the system keyring, never in a file.
- The code contains no key, no account, no IP address.
</details>

Found a vulnerability? Please don't post it in an issue: use **[Report a vulnerability](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/new)**.

## Roadmap

👉 **[See the live roadmap](https://github.com/users/Veldra-opensource/projects/1)** · [Everything already done](docs/ROADMAP.md)

**Current priority: robustness.** In progress:

- [Signed Windows installers](https://github.com/Veldra-opensource/veldra-mesh/issues/19): fewer SmartScreen warnings; the workflow is ready and waits for the certificate.

Latest additions:

- Every version now goes through a [test chain](tools/chain/README.md) on our test machine, one stage at a time (install and update, mesh, interface, load, Prowlarr, Debian and Ubuntu), and a [visual test](https://github.com/Veldra-opensource/veldra-mesh/issues/204) of every page.
- New **Settings › Server** page with tabs, several servers (Linux, Docker, NAS), the server's web page and independent updates.
- [Ask connected Veldras](https://github.com/Veldra-opensource/veldra-mesh/issues/173) who is sharing a file when nobody is found.
- [System notifications](https://github.com/Veldra-opensource/veldra-mesh/issues/164) with the window closed, on Windows and Linux.
- Ten new features: seeding time per torrent, followed channels, subtitles, resume playback, "Watch later", keyword alerts, statistics, Plex / Jellyfin-style library, four new languages.
- [Choose where to download](https://github.com/Veldra-opensource/veldra-mesh/issues/157): Veldra Mesh, your torrent client or your seedbox.

## Testing and contributing

Veldra Mesh is **in active development**: it works day to day, but expect bugs and changes between versions. **We are looking for testers**, especially behind a 4G/5G router or a CGNAT, on 32-bit or ARM64 Windows, and on various Linux distributions.

- **Test**: tell us what works and what doesn't in an [issue](https://github.com/Veldra-opensource/veldra-mesh/issues/new/choose) (system, version, what you were doing). **Issues in English are very welcome.**
- **Give feedback**: comment on the [roadmap](https://github.com/users/Veldra-opensource/projects/1) issues.
- **Translate**: the interface lives in `app/ui/js/locales/`. Fixes and new languages are welcome.
- **How we work**: tests on our own Windows and Linux machines before GitHub, one issue per task, a release every Saturday: [**how we work**](docs/HOW-WE-WORK.md), the [**release calendar**](docs/HOW-WE-WORK.md#release-calendar) and the [**changelog**](CHANGELOG.md).
- **Write code**: pull requests are welcome. For a big change, open an issue first. No secrets, IPs or personal accounts in the code; no inline CSS or JavaScript in the interface; `cargo test --workspace` must pass.

<details>
<summary><b>Building from source</b></summary>

Requirements: stable Rust (1.80 or later). On Windows, WebView2 and the Visual Studio C++ build tools. On Debian/Ubuntu:

```sh
sudo apt install libwebkit2gtk-4.1-dev libssl-dev librsvg2-dev build-essential
```

```sh
cargo test --workspace      # tests
cargo build --workspace     # builds the app (veldra) and the service (veldrad)
./target/debug/veldra       # starts the app, which starts the service
```

The interface also opens in a browser, with a fake in-memory service: `cd app/ui && python3 -m http.server 8765`, then `http://localhost:8765/?langue=en-GB`. The screenshots on this page come from that preview.

| Folder | Role |
| --- | --- |
| `crates/veldra-core` | Core without UI: identity, encryption, listings, rules. |
| `service` | Background service `veldrad`: DHT, torrent engine, catalogue, messaging, local API. |
| `app/src-tauri` | Tauri 2 app. |
| `app/ui` | HTML/CSS/JS interface, no framework. |
| `outils/docker` | Docker image launcher (NAS), see the `Dockerfile` at the root. |
| `docs` | [Architecture](docs/ARCHITECTURE.md), [updates](docs/UPDATES.md), [server relay](docs/RELAY.md), [NAS Docker](docs/DOCKER.md), [Shop](docs/SHOP.md), [plugins](docs/PLUGINS.md). |
</details>

## Contributors

Thanks to everyone who contributed code:

- **Geoffrey Vogel** ([@GeoffreyVogel1](https://github.com/GeoffreyVogel1)): optional network word for the DHT meeting point (#33).
- **aritmp** ([@aritmp](https://github.com/aritmp)): private messages from older versions no longer lost (#70), listings dated in the future refused (#36), GitHub actions pinned by hash (#35), five vulnerabilities reported and fixed in 0.3.4 (VPN, private messages, magnet links, local API, local network).

## License

Veldra Mesh is free software under the **GNU GPL version 3**. See [LICENSE](LICENSE). Each user is responsible for what they share.

<div align="center">
<br>
<a href="README.fr.md"><img src="docs/images/vitrine/langue-fr.svg" alt="Français" height="48"></a>&nbsp;&nbsp;<a href="README.md"><img src="docs/images/vitrine/langue-en-actif.svg" alt="English" height="48"></a>
</div>
