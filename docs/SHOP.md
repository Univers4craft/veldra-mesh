# Shop, Settings and desktop Customize

This document sets the contract between the core, the service, the Tauri app
and the interface. It is the reference for work done in parallel.

## Principle

The Shop is a desktop app (Home) that contains wallpapers, **plugins**
(added on 2026-12-05, isolated: see PLUGINS.md) and the Software showcase.
Anyone can publish still or animated wallpapers there. A publication is an
**item** signed by its author's share key (like listings), which travels from
Veldra to Veldra through the peers' public server (like source suggestions).
The content, the **package**, is downloaded on demand from the peers that
have it, verified by its SHA-256. Nothing is installed without a click.

Forms of a wallpaper (`form`):

| form    | Package content                                    | Max size   |
|---------|----------------------------------------------------|------------|
| `image` | a PNG, JPEG or WebP image                          | 25 MB      |
| `gif`   | an animated GIF                                    | 25 MB      |
| `video` | a WebM or MP4 video, looped, muted                 | 25 MB      |
| `scene` | a built-in animated scene (`essaim`, `pieces`, `dht`, `flux`) with its colors and speed | 4 KB |

No SVG or HTML: a wallpaper never runs anything.

## Core: `crates/veldra-core/src/boutique.rs`

```rust
pub enum Form { Image, Gif, Video, Scene }       // serde: "image" | "gif" | "video" | "scene"
pub struct ItemBody {
    pub id: String,             // 32 hex, drawn at random on first publication, kept afterwards
    pub form: Form,
    pub name: String,           // 1..=60 characters
    pub description: String,    // ≤ 500 bytes
    pub tags: Vec<String>,      // ≤ 5, each ≤ 24 characters
    pub version: u32,           // ≥ 1, grows with each publication
    pub package_sha256: String, // 64 hex
    pub package_size: u64,
    pub mime: String,           // image/png, image/jpeg, image/webp, image/gif, video/webm, video/mp4, application/json (scene)
    pub preview_hex: String,    // JPEG or WebP thumbnail ≤ 120 KB, 16/9
    pub publisher: String,      // public key hex
    pub publisher_name: String,
    pub published_at: u64,
}
pub struct Item { #[serde(flatten)] pub body: ItemBody, pub signature: String }
```

`ItemBody::sign(&Identity)`, `Item::verify()`: signature, fields, size
according to the form, and `form`/`mime` consistency.

**Package**: the file's bytes as they are. `check_package(form, mime,
bytes)` checks the binary signature of the format (magic bytes PNG, JPEG,
WebP, GIF, WebM/Matroska, MP4 `ftyp`). For `scene`, a JSON
`{ "scene": "essaim", "colors": ["#rrggbb" ×5], "speed": 0.25..=3.0 }`.

## Service

Data in `data_dir/boutique/`:
- `articles.json`: latest known version of each item;
- `paquets/<sha256>`;
- `installes.json`: `{ id: { version, auto } }` (auto = automatic updates,
  true by default);
- `masques.json`.

Limits: 30 items per author, 2000 in total. An `id` belongs to the
first key that published it. A version is only accepted if it comes from
the same author and is greater (or has the same number and is more
recent).

**Peers' public server** (same server as `/v1/fiches`):
- `GET /v1/boutique`: all known and valid items (those of others are
  relayed so that they spread);
- `GET /v1/boutique/paquet/<sha256>`: the package if it is there.

Items are fetched from peers in the same loop as source
suggestions. A new version of an item installed in `auto` mode
is downloaded by itself.

**Local API** (reserved for the application; none of these routes is
polled by the interface):

| Route | Role |
|---|---|
| `GET /v1/boutique?forme=image\|gif\|video\|scene&q=text` | list without thumbnails (form and q optional): item fields except `preview_hex` + `etat` (`absent`, `telechargement`, `installe`, `maj`, `erreur`), `installed_version`, `auto`, `mine`, `hidden` |
| `GET /v1/boutique/<id>/apercu` | `{ "preview_hex": … }` |
| `POST /v1/boutique/<id>/installer` | starts the download in the background, answers at once |
| `POST /v1/boutique/<id>/auto` `{ "auto": bool }` | automatic updates for this wallpaper |
| `DELETE /v1/boutique/<id>` | uninstalls (the package stays if it is mine) |
| `POST /v1/boutique/<id>/masquer` `{ "hidden": bool }` | hides or shows again on my side |
| `GET /v1/boutique/<id>/fichier` | bytes of the installed or own wallpaper, with its `Content-Type` |
| `POST /v1/boutique/publier` | `{ id?, form, name, description, tags, mime, preview_b64, package_b64 }` → signed item (new version if `id` is mine) |
| `GET /v1/boutique/installes` | installed wallpapers (for Customize and the desktop) |

## Tauri application

- Proxy commands: `boutique_list(form, q)`, `boutique_preview(id)`,
  `boutique_install(id)`, `boutique_auto(id, auto)`,
  `boutique_uninstall(id)`, `boutique_hide(id, hidden)`,
  `boutique_publish(payload)`, `boutique_installed()`.
- `boutique` address scheme: `boutique://localhost/<id>`
  (`http://boutique.localhost/<id>` on Windows) serves the file through
  `GET /v1/boutique/<id>/fichier`, with its `Content-Type`,
  `X-Content-Type-Options: nosniff` and `Content-Security-Policy:
  default-src 'none'`. Only the image/video types listed above are
  served.
- The main window's CSP allows this scheme in `img-src` and
  `media-src`, nothing else.

## Interface

- `js/desktop/boutique*.js`: the Shop app (filters All, Images,
  Animated; search; My creations tab), a wallpaper's page (large preview,
  author, size, Install / Apply / Uninstall, Hide), and
  publishing (import an image, a GIF or a video, or compose an
  animated scene with its colors and speed; thumbnail generated by a
  canvas).
- Installed wallpapers appear in Customize. Preference value:
  `wallpaper: "boutique:<id>"`. The desktop shows an image or a
  GIF as a CSS background, a video as `<video muted loop autoplay playsinline>`,
  a scene through `createLiveWallpaper` with the package's palette.
- **Settings** (new desktop app): how the desktop behaves
  (icon grid and alignment, single or double click, taskbar position and
  behavior, apps opened at startup, automatic updates
  of Shop wallpapers, reset the desktop).
- **Customize**: appearance only (wallpapers, accent colors,
  transparency and glass effect, icon size and style, clock).

## "Software" tab (added on 2026-12-04)

Second tab of the Shop, next to the wallpapers. It can only be entered
after accepting a warning (once, kept in the
preferences): "Warning, you are responsible for what you
download. The creator is not responsible for the content in
there."

A software publication is a **showcase**: nothing it
contains ever runs in Veldra Mesh.

- New form `logiciel` in `Form` (serde `"logiciel"`). Extra fields in
  `ItemBody`, optional for wallpapers (`#[serde(default,
  skip_serializing_if = …)]`):
  - `magnet: Option<String>` (required for `logiciel`, same rule as
    listings);
  - `platforms: Vec<String>` (`windows`, `linux`, `macos`, `android`,
    `autre`);
  - `software_version: String` (≤ 32, free text, e.g. "1.2.0");
  - `content_sha256: Option<String>` (hash of the main file,
    shown for verification);
  - `screenshots: Vec<String>`: SHA-256 of 0 to 4 screenshots, each an image
    package (PNG/JPEG/WebP ≤ 2 MB, magic bytes checked) served like
    wallpaper packages.
  For `logiciel`, `package_sha256`/`package_size`/`mime` describe the
  first screenshot if there is one. Otherwise `package_sha256` is empty and
  `package_size` is 0 (no package). `preview_hex` stays the thumbnail.
- The description is **plain text** (≤ 2000 bytes for `logiciel`),
  displayed with `textContent`: no HTML, no Markdown, no clickable link.
- Publishing: `POST /v1/boutique/publier` with `form: "logiciel"`,
  `path` (file or folder on this PC) instead of `package_b64`, and
  `screenshots_b64: [..]`. The service makes the torrent as for a
  share (reuse `shares`/`torrent_maker`), shares it, and signs
  the item with the magnet.
- Downloading: `POST /v1/boutique/<id>/installer` on a `logiciel`
  adds the magnet to the built-in torrent engine (like a catalogue
  download, "Boutique" subfolder of the download folder if that is
  simple). Veldra never opens the file, never makes it executable
  and never runs it. The interface has no "Run" button.
- `GET /v1/boutique/<id>/capture/<n>`: bytes of the n-th screenshot (if
  received), served by the `boutique://localhost/<id>/capture/<n>` scheme.
- Screenshots are fetched from peers when the page is opened
  (`POST /v1/boutique/<id>/captures` starts their download).
- Hiding an author: `POST /v1/boutique/auteur/<key>/masquer
  { "hidden": bool }`.
- List: `GET /v1/boutique?forme=logiciel&q=…`. The list without `forme`
  only returns wallpapers.
