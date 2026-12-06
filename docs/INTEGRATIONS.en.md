# Connecting Veldra Mesh to other software

*Version française : [INTEGRATIONS.md](INTEGRATIONS.md)*

Veldra Mesh does not build every third-party integration into its own code (media
players, library managers, home automation…). The official way in is **plugins**:
anyone can build an integration, publish it in the Shop, and each user decides to
install it after seeing what it asks for. Two other doors exist for specific needs:

- **The Torznab API** (Settings › Torznab) for software that searches an indexer
  (Prowlarr, Sonarr, Radarr…). See [FONCTIONNEMENT.md](FONCTIONNEMENT.md) (French).
- **The seedbox** (My shares › Seedbox) to send a magnet link to qBittorrent,
  Transmission, Deluge or rTorrent.

What will not go into Veldra Mesh's code: automatic cross-seeding and direct
integrations with Stremio or the "Arr" suite. Those who want them can use a plugin or
the Torznab API.

## What a plugin can read and do

A plugin is a small isolated web page that talks to Veldra Mesh through messages.
Every function needs a **permission**, shown to the user before installing and before
any update that adds one.

| Permission | What the plugin can do |
|---|---|
| `menu` | Add a page to the left menu |
| `home` | Add an app (window) to Home |
| `theme` | Change colours, corners and text size |
| `notify` | Show small messages at the bottom of the screen |
| `storage` | Keep its own settings on this PC (1 MB) |
| `catalogue` | Search the catalogue, read a listing, open it |
| `downloads` | See downloads, be told when one finishes, suggest one (the user confirms each time) |
| `shares` | See the state of My shares (name, category, size, shared or not, magnet link), never their folder |
| `internet` | Talk to https websites |

Methods: `info`, `navigate`, `toast`, `storage.get/set/remove/keys`,
`catalogue.search/fiche/open`, `downloads.list/add`, `shares.list`, `theme.set/reset`.
Events: `theme`, `downloads.finished`. Details (parameters, answers, errors) are in the
Shop's "How to create my plugin" guide, also in the code:
[guide-en.js](../app/ui/js/plugins/guide-en.js).

## What a plugin can never do

- read keys (account, sharing, messaging, creator), passwords, the keychain or API
  keys;
- read or write a file on the PC, run a program, call the app's internal commands;
- see the Veldra Mesh page, its storage, or another plugin;
- start a download without the user accepting it;
- connect anywhere without the `internet` permission (and then only over https).

These limits come from isolation (origin-less iframe, strict security policy), not
from the plugin's good will: see [PLUGINS.md](PLUGINS.md) (French).

## Safeguards

- Warning and explicit consent before every install.
- **Manual updates by default**: the user sees what changes.
- **Never automatic updates** for a plugin holding `internet` with `catalogue`,
  `downloads` or `shares` (it could send data out).
- **Signed removal list**: a malicious plugin can be pulled from every Veldra.

## Complete examples

In [exemples/plugins](../exemples/plugins): catalogue news, a "download finished" Home
app, a My shares summary. Copy a folder, change the name in `manifest.json`, zip it and
click "Try without publishing".

## Suggest an API addition, ask a question

Open an issue with the **"Plugins: question or API need"** template (label `plugins`).
A method is only added if it stays behind a permission shown to the user and touches
nothing on the "never" list above.
