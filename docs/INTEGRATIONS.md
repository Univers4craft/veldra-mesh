# Third-party integrations through plugins

Issue #63. Integrations with other software (media player,
media server, home automation, dashboard...) are no longer added
to the Veldra Mesh code. They are done **as plugins**, developed and
published by anyone in the Shop. This document says what an
integration plugin can read and do, with which permissions, and what
it can never do. The full guide for creators (format,
isolation, all the methods) is the "How to create my
plugin" button in the Shop (`app/ui/js/plugins/guide-fr.js`). The internal
contract is [PLUGINS.md](PLUGINS.md).

## What a plugin can read and do

| Need | Method or event | Permission |
|---|---|---|
| Search the catalogue (title, year, category, size, rating, sharer) | `catalogue.search` | `catalogue` |
| Read a full listing (description, magnet link...) | `catalogue.fiche` | `catalogue` |
| Open a listing in Veldra Mesh | `catalogue.open` | `catalogue` |
| Know that new listings have arrived | event `catalogue.changed` | `catalogue` |
| See downloads (name, state, progress, speeds) | `downloads.list` | `downloads` |
| Know that a download has just finished | event `download.finished` | `downloads` |
| Suggest a download (the user confirms **every time**) | `downloads.add` | `downloads` |
| See the state of shares (name, state, size, progress; **never the path**) | `shares.list` | `shares` |
| Show a message at the bottom of the screen | `toast` | `notify` |
| Keep its settings on this PC (1 MB) | `storage.*` | `storage` |
| Talk to another software or service over https | `fetch` | `internet` |
| Add a page to the menu, an app to Home | manifest | `menu`, `home` |
| Change the appearance | `theme.*` | `theme` |

Events only go to displayed plugins (menu page opened once, or Home app
opened) that have the permission.

## What a plugin can never do

- read or use the keys (share, messaging, creator), passwords,
  keychain, or API keys of Veldra Mesh;
- read, write or run files on the PC, or learn the paths
  of shares or of the download folder;
- call the software's internal commands, read its page, its storage
  or another plugin;
- start a download without the user accepting it;
- talk over http (https only), or to anything without the
  `internet` permission.

## Safeguards (unchanged)

- Warning and list of permissions before installation, mandatory
  checkbox.
- Manual updates by default (#37): the user sees what
  changes before accepting.
- **Never an automatic update for a plugin that can send data
  out**: `internet` with `catalogue`, `downloads` or
  `shares` (`plugin::can_leak`).
- Signed revocation list: a malicious plugin can be withdrawn from
  all Veldras (see PLUGINS.md).

## Full examples

In [exemples-plugins/](exemples-plugins/): the catalogue's new items
in a page, a notification when a download
finishes, and Veldra Mesh linked to a Jellyfin server.

## Proposing an API addition, asking a question

Open an issue with the "Plugins: question or API addition" template
(label `plugins`). An addition is accepted if it meets a common
need, if it goes through a permission shown to the user, and if it
gives access to nothing in the "never" list above.

## Compatibility

`shares`, `catalogue.changed`, `download.finished` and the fields added
to `catalogue.search` (size, rating, sharer, version) arrive with
this version. A plugin that asks for `shares` is refused by older
Veldras (unknown permission): if you do not need shares, it is better
not to ask for it.
