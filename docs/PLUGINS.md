# Shop plugins

Decision by Damien on 2026-12-05: the Shop accepts **plugins**
that can add a page to the menu, an app to Home and change
the appearance, always after a warning to the user. This
replaces the 12/04 rule "nothing runs in Veldra": a plugin
runs, but **isolated**. Wallpapers and the Software showcase
do not change (see SHOP.md).

The guide for creators (the whole format, the API, the example) is the
text of `app/ui/js/plugins/guide-fr.js` (and `guide-en.js`), shown by the
"How to create my plugin" button next to "Publish" and
downloadable as .txt. This document is the internal contract.

## Format

A .zip archive (8 MB at most) with `manifest.json` at the root (or in a
single top-level folder) and at least one HTML page.

- Home-made reader `crates/veldra-core/src/boutique/zip.rs`: stored or
  deflate (miniz_oxide), no zip64 or encryption, 300 files,
  10 MB per file and 24 MB in total once uncompressed (checked before
  decompressing), CRC-32 checked, paths `[A-Za-z0-9._-]` and `/`
  only. `__MACOSX/`, `.DS_Store`, `Thumbs.db`, `desktop.ini` are ignored.
- Manifest `crates/veldra-core/src/boutique/plugin.rs` (`deny_unknown_fields`):
  `format` (1), `name`, `version`, `description`, `entry`, `permissions`,
  `menu { title, section, page }`, `home { title, width, height, page }`,
  `theme { variable: value }`.
- Permissions: `menu`, `home`, `theme`, `notify`, `storage`,
  `catalogue`, `downloads`, `internet`, `shares` (state of shares,
  added for integrations, #63).
- Allowed file types: `FILE_TYPES` list (nothing executable by the
  system: no exe, wasm, sh...).

## Item

`Form::Plugin` (serde `"plugin"`), `mime` = `application/zip`. The signed
item also carries `software_version` (= the manifest's `version`) and
`permissions` (= those of the manifest): the warning is shown before
downloading anything, and the received archive must match
(`ItemBody::matches_plugin`). A peer on an older version ignores these
items (unknown form).

## Service

- Publishing: `POST /v1/boutique/publier` with `form: "plugin"`,
  `package_b64` (the archive), `preview_b64`. Version and permissions are
  read from the manifest.
- Installation, peer-to-peer distribution, hiding: like wallpapers.
- **Manual updates by default** (issue #37): a new version
  stays in `maj` and waits for the user's agreement, who first sees what
  changes (version, size, permissions gained or lost). A
  `plugin_maj` notification flags it once per version. Plugins
  installed before this setting go back to manual (`Installed.auto_choisi`).
- Automatic mode, if chosen, only installs versions that ask for
  **no extra permission** (`Installed.permissions` keeps the ones
  accepted).
- **Never automatic for a plugin that can send data out**
  (`internet` with `catalogue`, `downloads` or `shares`, see `plugin::can_leak`):
  `POST /v1/boutique/<id>/auto` is refused and the service ignores it even if
  the file says otherwise.
- `GET /v1/boutique/plugins`: installed plugins (and the trial one) with their
  manifest.
- `GET /v1/boutique/<id>/plugin/<path>`: a file from the archive
  (raw route, type from the extension).
- Trial without publishing: `POST /v1/boutique/plugins/essai { package_b64 }`
  (file `data_dir/boutique/essai.zip`, reserved id
  `000…0`), `DELETE /v1/boutique/plugins/essai`.

## Revoking a plugin

If a plugin (or one of its versions) turns out to be malicious, it can be
withdrawn from all Veldras:

1. Add a line to `boutique/retraits.json` and raise `numero`
   (it only goes up; an older list is refused):

       { "numero": 2, "plugins": [
         { "id": "<32 hex characters of the item>", "versions": [3, 4],
           "raison": "sends the catalogue to a third-party site" } ] }

   Empty `versions`: all versions. The reason (300 bytes at most)
   is shown to the user.
2. Push to `main`, then run the **Retraits de plugins** workflow and
   approve it (Review deployments › CLE_SIGNATURE_MAJ › Approve and deploy).
   The list is signed with the update key (`signature-maj.pub`)
   and put in the `retraits` Release (pre-release, never taken as
   the software's latest version).
3. Each Veldra fetches it from GitHub every 6 hours and passes it to
   its peers (`GET /v1/boutique/retraits`). Only a list signed by a
   publishing key of the software is accepted.

Effect on the user's side: the revoked plugin no longer opens (no page, no
files served), no longer installs, no longer updates. A
`plugin_retire` notification warns them with the reason, and the listing
offers to uninstall it. A fixed version (not revoked) can be
installed again.

## Tauri application (`app/src-tauri/src/plugins.rs`)

- Scheme `plugin://localhost/<id>/<path>` (`http://plugin.localhost/…`
  on Windows). Each HTML page gets a CSP: scripts, styles,
  images, fonts from the scheme only (inline styles allowed), no
  connection (`connect-src 'none'`, or `https:` with `internet`), no
  frame, worker, form or `base`.
- The main window's CSP allows this scheme in `frame-src`.
- Tauri commands stay reserved to the main window
  (capabilities/default.json). The iframe has an opaque origin.
- Commands: `plugins_list`, `plugin_test_load(package_b64)`,
  `plugin_test_remove`, `save_text_file(name, text)` (.txt guide).

## Interface

- `js/plugins/host.js`: iframe `sandbox="allow-scripts"` (without
  `allow-same-origin`), `postMessage` bridge. Each method checks its
  permission, 40 calls per second at most. `downloads.add` asks
  the user's agreement every time. `shares.list` only gives the
  name (never the path). Events filtered by permission:
  `catalogue.changed` (`catalogue`), `download.finished` (`downloads`,
  polled every 5 s only while such a plugin is displayed).
- Integrations with other software: see [INTEGRATIONS.md](INTEGRATIONS.md)
  and the examples in `docs/exemples-plugins/`.
- `js/plugins/mount.js`: menu page (`#plugin-<id>`, iframe created on
  first open), Home app (`plugin-<id>` in `APPS`),
  theme. Re-read on `plugins:reload`, emits `plugins:changed`.
- `js/plugins/theme.js`: 12 CSS variables, values checked as in
  the core. Everything goes away on uninstall.
- `js/desktop/boutique-plugins.js`: Plugins tab, mandatory agreement
  (checkbox, explained permissions, Damien's warning) before
  installation and before each update, with "What changes"
  (`changes()`).
- `js/desktop/plugin-guide.js`: "How to create my plugin".

## What a plugin never has

Keys (share, messaging, creator), passwords, keychain, API
keys, files on the PC, Tauri commands, Veldra's DOM or `localStorage`,
other plugins.
