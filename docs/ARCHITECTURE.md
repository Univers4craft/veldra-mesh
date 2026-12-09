# Veldra Mesh: detailed architecture

This document describes the internals of Veldra Mesh for developers and curious readers. For an overview, installation and the roadmap, see the [README](../README.md).

## Glossary (French → English)

The code used to be written in French. Some names still appear in stored or
network formats that cannot change (JSON fields, SQLite columns, DHT keys,
`/v1/…` routes, CLI subcommands). This table gives the English term used in the
code and docs for each French one you may meet there.

| French (wire / old name) | English (code) | Meaning |
|---|---|---|
| fiche | listing | Signed description of a shared item (title, image, magnet…) |
| catalogue | catalogue | All listings known to this Veldra |
| partage, partager | share | A folder or file the user shares |
| partageur | sharer | A peer that seeds a torrent |
| pair | peer | Another Veldra on the network |
| maillage | mesh | Map of connected Veldras and relays |
| relais | relay | A Veldra running on a server/NAS that relays for others |
| serveur | server | The machine running the relay (Settings › Server) |
| clé (cle) | key | Ed25519 key (identity, publishing, update signing) |
| clé de serveur | server key | Key that identifies a relay |
| compte | account | Local user account (pseudo + password, on this PC only) |
| compte web | web account | Account for the relay's web page |
| pseudo | pseudo | Display name |
| réglages | settings | User settings (`settings.json`) |
| mise à jour (maj) | update | App/service update |
| créateur | creator | The project maintainer key that signs updates |
| contresigner | countersign | Second signature on an update |
| boutique | shop | Plugin store (Settings › Shop) |
| retraits | revocations | Signed list of withdrawn plugins / listings |
| avis | review | Signed rating/comment on a listing |
| souhait, envie | wish | A request for content someone wants |
| demande | request | A wish published on the DHT (`veldra:demande:v1`) |
| salon | room | Chat room (one per listing, or public) |
| courrier | mail | Store-and-forward private messages |
| messagerie | messaging | Chat + private messages |
| preuve de travail | proof of work | Hashcash-style cost to send messages |
| tampon | stamp | Proof-of-work stamp that raises a key's quota |
| rendez-vous | rendezvous | DHT meeting point used to find other Veldras |
| mot de réseau | network word | Optional word that salts rendezvous points (private mesh) |
| amorçage, amorce | bootstrap | First contact with the DHT |
| entraide | mutual aid | Peers helping each other fetch metadata |
| veille (des disques) | disk sleep | Letting a NAS's disks spin down |
| étape | step | A step of a catalogue query (progress reporting) |
| suivi, suiveur | tracker / progress tracker | Records query steps |
| sauvegarde | backup | Encrypted export of the account |
| trousseau | keychain | OS secret store |
| source | source | Where listings come from (RSS, folders, archive.org…) |
| œuvre | work | A film/series/album identified by TMDB etc. |
| série | series | TV series |
| logiciel | software | Category |
| jeu | game | Category |
| livre | book | Category |
| musique | music | Category |
| autre | other | Category |
| journal | log | `journal-veldra.txt`, service log |
| barre | tray | System tray icon (`veldra --barre`) |
| page web | web page | Relay's browser UI |
| paquet | package | Shop package / installer package |

Peer-to-peer file sharing software with no central server, for Windows and Linux.
Peers and listings (images, descriptions) travel through the BitTorrent DHT.
Files are downloaded as public torrents.

This version contains:

- the **background service** `veldrad`, which starts with the PC and stays on
  even when the window is closed. It joins the BitTorrent mainline DHT and
  announces itself at the day's rendezvous point to find other Veldra installs;
- the **built-in torrent client** (librqbit, inside the service): no other software
  is needed to download, and downloads continue with the window closed;
- the **local catalogue** (SQLite + full-text search): signed listings, sorted by
  category, fed by the catalogue sources (see below);
- **My shares**: each chosen folder becomes a torrent shared by the built-in
  engine, with a signed listing sent to the other users;
- the **graphical client**: choice of continent and language on first launch,
  sign-up, sign-in ("Remember me"), catalogue, downloads, full settings, and a
  live "Network and activity" panel.

## Layout

| Folder | Role |
| --- | --- |
| `crates/veldra-core` | Core without a UI: Ed25519 identity, encrypted profiles, pseudo rules. Tested on its own. |
| `service` | The `veldrad` service: DHT node, local API, automatic startup. |
| `app/src-tauri` | Tauri 2 graphical client: commands called by the interface. |
| `app/ui` | HTML/CSS/JS interface with no framework and no build step. |
| `vendor/librqbit-tracker-comms` | Patch for a dependency (see `vendor/README.md`). |

## Sign-up and sign-in without a server

- Signing up creates an Ed25519 key pair. The public key is the identity.
  The pseudo is a label, shown with a short fingerprint (`alice·40DF`).
- The private key is encrypted with the password (Argon2id 64 MB / 3 passes, then
  XChaCha20-Poly1305) and stored in the application data folder
  (`~/.local/share/org.veldra.app/profiles` on Linux, `%APPDATA%\org.veldra.app\profiles`
  on Windows), readable only by the user.
- Signing in decrypts this file. A forgotten password cannot be recovered.
- Look-alike pseudos (`Alice`, `Al1ce`, `al_ice`, Cyrillic `аlice`) are
  refused. For now the check only covers the profiles on the PC. Reserving
  pseudos in the DHT will replace `OfflineRegistry` (`crates/veldra-core/src/registry.rs`).

## Account

In Settings, the user can change the pseudo (if it is free, look-alikes included; the key does
not change), change the password, or delete the account from this PC. "Remember
me" stores the key in the system keychain (Secret Service on Linux,
Credential Manager on Windows). The `remembered` file only contains the public
key. Signing out forgets the session.

## Languages

On first launch, the "Region and language" tab asks for the continent, then the
language. The interface exists in French (reference text in `index.html`) and
in English (`app/ui/js/locales/en.js`). Other languages are shown in English
until they are translated. The chat room depends on the language only:
French from France, Belgium or Canada together, British and American English
together (`chat_room` in `crates/veldra-core/src/interface.rs`).

```sh
node app/ui/tests/i18n-check.mjs   # checks that no text is missing
node app/ui/tests/port-check.mjs   # parsing of pasted ports (Settings › Network, Server)
```

## API keys

TMDB (movies, series), AcoustID (music) and IGDB (games): each user enters
their own keys in Settings. They go into the system keychain, never
into a file or into this repository. The "Test" button only sends the key to the
service concerned.

With a TMDB key, the service fills in movies and series that have no poster or
summary on its own (poster, summary in French, year, genres, runtime): the user's
shares first, then listings with no info at all. Each listing is looked up
only once. A match is kept only if the title or the year agrees
(`service/src/enrich.rs`, `service/src/tmdb.rs`). Listings received from other
users are not modified: their author has to complete them.

## Torznab API (Prowlarr, Sonarr, Radarr)

The service serves a Torznab-format API so that Prowlarr (and, through it, Sonarr
and Radarr) can search the listing catalogue like an indexer
(`service/src/torznab/`). Nothing leaves for the Internet: Prowlarr queries the catalogue of
this PC.

- Address: `http://127.0.0.1:47811/torznab`, path `/api` (the local API port).
  In Prowlarr: Indexers › Add Indexer › "Generic Torznab", then the URL, path and
  key shown in Settings › Torznab.
- Torznab has its own key (`apikey`), 128 random bits in `torznab.json` (data folder,
  readable only by the user), separate from the application token: it
  only gives access to search, never to the rest of the API. "Change key" invalidates
  the old one immediately.
- Functions: `t=caps`, `search`, `tvsearch` (`season`, `ep`, `tmdbid`), `movie` (`tmdbid`,
  year written at the end of `q` and treated as a filter), `music`, `book`, with `cat`,
  `offset` and `limit` (100 at most). Listings only carry the TMDB id, so a
  request by IMDb or TVDB alone returns nothing rather than random results.
- Each result: torrent name (the one Sonarr and Radarr read), size, date,
  Torznab category (movies 2000, series 5000, music 3000, books 7000, software 4000,
  games 4050, everything else 8000), magnet link and hash, sources seen at the last health
  check (#17) when there is one, TMDB id.
- Same rules as the catalogue: masked sharers, X content (if hidden) and dead
  torrents are excluded, and listings without a magnet link are never returned. When the catalogue finds
  fewer than 5 listings, the query goes to the other Veldras like the search
  button does (#15), if peer exchange is enabled.
- Local network (switch in Settings, on by default since version 2
  of `torznab.json`): the local API listens on `0.0.0.0:47811`. Any request that does not
  come from 127.0.0.1 gets 403, except `/torznab/api` from a local address
  (10/8, 172.16/12, 192.168/16, 100.64/10 for Tailscale, fc00::/7, fe80::/10), and the key
  is still required. The application token is therefore never usable from outside the PC. The address
  shown is that of the router's network card (before Tailscale, then the Docker/VM bridges),
  because `127.0.0.1` means the container for a Prowlarr inside Docker. The old
  reserved TCP port 47818 still answers for Prowlarr instances already set up on it.
- On the relay (Settings › Server, at the bottom): the relay serves the same API, with its
  own key, for a Prowlarr that must work when the PC is off. The page reads
  the state over SSH (`veldra-relais torznab etat|cle|lan-oui|lan-non`, which goes through the relay's
  local API) and offers three routes, without ever opening the relay to the Internet:
  Prowlarr on the server (`127.0.0.1:47811`), local network, Tailscale or Docker
  (`http://<server address>:47811/torznab`, public addresses refused even with
  the key; the Docker image publishes port 47811), or an SSH tunnel
  (`ssh -N -L 47821:127.0.0.1:47811 account@server`, URL `http://127.0.0.1:47821/torznab`).

## Catalogue sources

Set in Settings > Catalogue sources. All are read in parallel every day,
every week (default) or every month (`service/src/import`). Between two
reads, the stored catalogue is kept as is, restarts included. A read adds new items without
deleting anything. Turning a source off removes its listings.

- **Archive.org** (on by default): public domain or freely licensed movies, series, concerts and books,
  with the official Archive.org torrent (magnet link +
  .torrent address in `xs`, to get the metadata right away).
- **Other Veldra Mesh users**: each service opens a read-only public server
  (route `/v1/fiches?apres=N`) and announces its port at the day's rendezvous point.
  It fetches the others' listings every 10 minutes, checks their signature and
  stores them with the "peer" origin (`service/src/peers.rs`). These exchanges go first
  through Iroh (encrypted QUIC, hole punching, Veldra relays announced in the DHT), which
  also reaches peers behind CGNAT. Plain HTTP on TCP 47812 remains only
  for older versions. Details: [IROH.md](IROH.md).
  Each publishing key is held to a quota (`service/src/quotas.rs`):
  without proof of work, 2,000 listings in total and 500 per day. With a stamp
  (`crates/veldra-core/src/key_work.rs`, SHA-256 of the key and a nonce starting
  with at least 20 zero bits), 10,000 listings, doubled for each extra bit
  (up to 30 bits), half of them per day. Each service computes the
  stamp of its own keys once, scaled to what it publishes, and attaches it to the `/v1/fiches`
  pages (`cles` field, ignored by earlier versions).
- **Search on other Veldras** (`service/src/recherche.rs`): when a
  search finds fewer than 20 listings, the interface asks the service to put the
  question to at most 20 connected Veldras, picked at random (public route
  `/v1/recherche?q=…&cat=…`). Each one answers with at most 100 signed listings, taken
  from what it already passes on at sync time, from its own read connections.
  Received listings go through the same checks as the sync (signature, per-key quota,
  `peers::admit`) and enter with the "peer" origin. Limits: on the server side,
  10 searches per minute per requester (IP address, or verified Iroh id
  when the request comes through the tunnel) and 120 in total (answer 429 beyond that).
  On the requester side, one remote search at a time, at most one every 3 s, and
  the same question is not asked again within 2 minutes.
- **Shared torrent health** (`service/src/sante.rs`, `catalogue/health.rs`):
  every 10 minutes, each service checks 60 catalogue torrents on the DHT
  (first those a peer says are dead, then those to confirm, hidden listings, and
  finally those nobody has news of for 24 h) and fetches the checks made by
  others (public route `/v1/sante?apres=N`, only checks made by this
  service, 5,000 at most). A torrent seen alive by a peer is not checked here.
  A listing is hidden from the catalogue after two checks from this PC with no source at all,
  if nobody has seen it alive for 12 h. It comes back as soon as a check (from
  this PC or a peer) sees it alive. A peer saying "dead" hides nothing: it
  only moves that torrent to the front of our checks. Archive.org listings
  and the user's own are never hidden. A hidden listing can still be
  opened from a download. .torrent folders benefit from the same
  checks: a torrent seen alive less than an hour ago is not checked
  again when the folder is re-read.
- **My sources**: Archive.org collection or RSS/Atom torrent feed added by
  the user. These listings stay on the PC and are never passed on.
- **Suggested sources**: a source ticked "Suggest to others" is served, signed,
  on the public route `/v1/sources` and fetched by peers along with the listings
  (`service/src/proposals.rs`). Only https addresses of a public site, with no
  personal key (passkey...), can leave the PC (`crates/veldra-core/src/proposal.rs`).
  On the other side, it shows in Sources and is only added with a click. The list
  also offers free Archive.org collections picked by hand, for the
  least populated categories (`service/src/import/suggest.rs`).

Subcategories: movie and series genres, music styles, types of books, documents,
games and software, deduced from the listings' tags
(`crates/veldra-core/src/genres.rs`).

My shares: listings signed by the PC's `share-key` key, with the user's
pseudo. Share torrents do not appear in Downloads, so that
the originals cannot be deleted by mistake.

"Torrent folder" source (`service/src/import/folder.rs`): the public
torrents of a chosen folder appear in the user's catalogue
only if they still have peers on the DHT (checked in small batches, removed
when they have none). Like the other personal sources, nothing is passed on.

Technical details of share listings (`service/src/mediainfo.rs`): resolution,
codec, HDR, audio, languages, subtitles, duration and bitrate read by `ffprobe` if it is
installed (video file header only), completed by the release name
(Blu-ray/WEB source, Multi/VFF...) and the number of files.

A folder that already has its .torrent (`service/src/torrent/existing.rs`): the
add window offers the .torrent of the same name found in the folder, its parent,
Downloads or the Desktop. The engine works on a copy without trackers
(`service/src/bencode.rs`), with the same hash, only checks the pieces against
their hashes, then publishes the listing. A torrent flagged private (private tracker) is
refused: removing this flag would break the tracker's rules and expose
the user's IP address on the DHT. It is neither offered nor accepted by hand.
A public share coming from such a torrent (older versions) is removed.

Masked sharers (`service/src/catalogue/masked.rs`): "Hide everything from..." on a
listing received from another user hides their **publishing key** (not their pseudo,
which anyone can take). Their listings are removed from this PC's catalogue, so
they are no longer passed on to others, and `Catalogue::insert` refuses new ones.
One's own keys cannot be masked. The list is in Settings › Catalogue. Unmasking
lets the listings come back at the next syncs.

Ratings and reviews (`crates/veldra-core/src/review.rs`, `service/src/catalogue/reviews.rs`,
`service/src/avis.rs`): anyone can give 1 to 5 stars and a review of at most 1000 characters
on a listing. The review is signed by its author's share key (prefix
`veldra-avis:`, distinct from listings and supplements) and targets the **torrent**
(btih hash) when the listing has one, otherwise the listing. It therefore follows the same torrent
published by several people, or a rebuilt listing. An author has one review per
torrent. The most recent replaces the old one, and a withdrawal is a review with no rating, so
that it spreads as well. Reviews pass from peer to peer like supplements
(`GET /v1/avis?apres=<line>`, fetched after the listings). Safeguards without a server:
signature checked, no review on one's own shares (checked on this PC only: imported listings, archive.org included, are signed by each user's own key), reviews accepted only for a
torrent or a listing in the catalogue, future dates refused, 50 new reviews per author per
day (3000 in total), 300 authors per torrent, and "Hide" on a review hides
its author's key like "Hide everything from..." (listings and reviews). The average is shown
on the catalogue cards, the detail on the listing. Received reviews are passed on with their
listing. Those written on this PC stay. Local API: `GET`, `POST {rating, text, pseudo}`
and `DELETE` on `/v1/catalogue/fiche/{id}/avis`.

Share wishes (`service/src/wants.rs`): a download with nobody to
send it is announced on the DHT at the SHA-1 address of `veldra:demande:v1:<hash>`.
Each service checks these addresses for its own shares and warns its
user ("someone is waiting for this file"). The download resumes by itself as soon as
a sharer is online.

Mutual aid between Veldras (`service/src/partageurs.rs`): a download with no
peer for 2 minutes is requested from connected Veldras (`GET /v1/partage?hash=&port=`
on the listing server, through Iroh or the HTTP route), one torrent per minute and 15
minutes between two requests for the same one. A Veldra answers `{"port": …}` only
if it runs that torrent (not paused, pieces verified, not private), otherwise 404.
Quotas are 60 requests per hour per requester, 1200 in total. The requester plugs
the sharer's real IP address (validated direct Iroh path, or HTTP address) and this
port into the download (`TorrentStateLive::add_peer`, see vendor/README.md).
A magnet link still without metadata restarts with this peer. The sharer also connects
to the requester, only at the address the request came from, once per 10
minutes per torrent.

### Listing and NFO

The listing is displayed as a "dashboard": on the left the poster and actions,
in the middle the presentation, details, NFO and room, on the right the torrent
health (last DHT check, web sources `ws=` and trackers `tr=` of the magnet),
the sharer and the reviews. A block with no data does not appear.

A share publishes the `.nfo` found in its folder (or next to the shared
file), decoded as code page 437 if it is not UTF-8. A listing detail
is limited to 1,000 characters and a new field would break the
signature on older versions, so the text is split into details
`nfo.1`, `nfo.2`... (6,000 characters at most) and reassembled by the service
(`service/src/nfo.rs`). My shares › Info shows the NFO and the technical
details of each share.

## Chat and private messages

- **Chat**: one room per language (French speakers together, English speakers together...).
  All online users read and write there, and can reply to a
  message. Each message is signed by its author's Ed25519 identity, then
  sealed from service to service: on the network, only encrypted bytes are visible.
  The room is only kept in memory (300 messages, 24 hours). On arrival, the
  service fetches the latest messages from the others.
- **Private messages**: end-to-end encrypted. The application seals each
  message for the recipient's key (X25519 derived from their Ed25519 identity,
  HKDF-SHA256, XChaCha20-Poly1305) and keeps a copy sealed for the
  sender. Services carry and store these envelopes without being able to read
  them (`crates/veldra-core/src/seal.rs`, `messaging.rs`).
- **Attachments**: a .torrent file (500 KB at most) or an image travels
  inside the message, so it is encrypted with it. The image is redrawn and recompressed
  by the application (WebP or JPEG, 400 KB at most), which erases its
  metadata (where it was taken...). The signature covers the file's SHA-256
  hash: a service can drop the bytes of an old message
  (16 MB of attachments kept per room) without breaking the signature
  (`crates/veldra-core/src/attachment.rs`). A received .torrent is added to
  downloads with one click, through its magnet link.
- **Delivery** (`service/src/messaging`): each service has a node key
  (`node-key`) and announces, signed, the presence of its users. A message
  for someone offline waits up to 30 days. A service behind a closed
  router fetches its own mail. Public routes on the listing port:
  `/v1/presence`, `/v1/courrier`, `/v1/attente`, `/v1/salon`,
  `/v1/salon-fiche`.
- **Against bulk mail**: a private message dropped at another
  service carries a proof of work (24 bits, one more each time the size
  doubles beyond 64 KiB, 27 at most; `crates/veldra-core/src/work.rs`).
  The sender's service computes it in the background right after sending:
  the application does not wait. The receiving service checks it before counting
  the letter in the per-origin and per-recipient quotas. Without it,
  nothing is kept. Messages between accounts on the same PC do not need it.
- **Listing room** (`service/src/messaging/fiches.rs`, "Discussion
  about this listing" block): each listing has its own small discussion. The room is
  the torrent hash (otherwise the listing id), the same target as
  ratings and reviews: it follows the same torrent published by several people.
  These are chat messages, signed and sealed from service to service (so
  carried by Iroh), but text only, and kept on disk: 500 per
  room, 180 days, 50,000 in total. Each message carries a 20-bit proof of work,
  tied to the message (its id and its signature). It stays
  verifiable when the history passes through another service, and a listing message slipped into the
  ordinary chat is refused. A message goes out right away to the online services that announce listing rooms (`fiches` field
  of presence: older versions receive nothing). When
  the application opens a room, the service fetches its history from its
  peers (route `/v1/salon-fiche`, 200 messages, at most every 10 minutes
  per peer). From elsewhere, 300 messages per hour per origin and 30 per
  author. "Hide" (on each message, here and in the language chat)
  hides a person and deletes their kept messages. The list, to
  show them again, is under each listing's room.

## Network security

- The service only calls public addresses: a peer announced by the DHT
  with a local, private or reserved address is ignored
  (`veldra_core::network::is_public_ip`).
- An https RSS feed on a public domain name (the only kind that can be
  suggested to others) is read by `service/src/safe_http.rs`: the address is
  checked after DNS resolution and at each redirect.
- Received listings are bounded field by field (tags, details,
  ids, license, magnet). The Argon2 parameters of a profile are
  capped before any computation.
- API keys are never put in an address when the service allows
  otherwise (AcoustID and IGDB use POST). The TMDB v3 key, which only exists as a
  parameter, is removed from error messages.

## Download reliability

The torrent engine (`service/src/torrent/`) is watched every 5 seconds
by a supervisor (`supervisor.rs`):

- **Peers seen ≠ verified download.** Each download shows the
  peers *seen* (DHT, trackers), the peers *connected*, those that have the complete
  file, and whether *received and verified* data (SHA-1 hash of each
  piece) is really arriving. Listings from .torrent folders talk about
  "announced peers", never verified peers.
- **Clear messages.** Problems have a stable code (`diagnose.rs`) translated
  by the interface, with the useful action: no peer, peers seen but
  unreachable, closed port, peers connected without data, metadata
  not found, not enough disk space, inaccessible folder, private torrent,
  .torrent file not found.
- **Disk space.** Each download must be able to finish while leaving the
  chosen reserve free (Settings > Downloads, 2 GB by default). Otherwise
  it waits, without failing, and resumes by itself when space comes back.
- **Queue.** At most 4 downloads at the same time (adjustable from 1 to
  20). A download with no verified data for 15 minutes does not
  count, so as not to block the others. 60 peers at most per torrent.
  The service's open file limit is raised on Linux.
- **Recovery after a crash** (`recovery.rs`). An unreadable torrent list
  is set aside (`session.json.illisible`) and rebuilt from
  the `.torrent` files, with a full check of partial files. Leftovers
  of interrupted writes are erased. An error (unplugged disk,
  network) is retried at longer and longer intervals (30 s to 1 h).
- **Engine space.** Settings > Downloads shows the space used
  by the engine state and by the downloads in progress, separately from the listing
  cache.
- **Programs hidden in a torrent.** As soon as the file list
  is known, the service spots programs and scripts (Windows: `.exe`,
  `.msi`, `.bat`, `.scr`, `.lnk`, `.ps1`... ; Linux: `.sh`, `.run`,
  `.AppImage`, `.deb`, `.rpm`... ; macOS: `.app`, `.dmg`, `.pkg`,
  `.command`... ; Android: `.apk`), as well as any file the torrent
  itself marks executable (`x` attribute of BEP 47). If the listing is neither
  "Software" nor "Game" (or if there is no listing), a red alert
  shows in Downloads and on the listing, and the download is paused
  once (Settings > Downloads, on by default).
  A resume by the user is respected, even after a restart.
  "Check files" on a listing does the same analysis before
  downloading, asking peers only for the file list. See
  `service/src/torrent/executables.rs`.
- **Web sources** (`webseed.rs`, BEP 19). The librqbit engine ignores the
  `url-list` key of a .torrent, while Archive.org torrents rely
  on it: almost nobody shares them peer to peer. When a
  download has web sources and the peers send nothing (or less
  than 100 KiB/s) for a minute, the supervisor sets it aside in the
  engine, requests the missing pieces over HTTP (`Range`, 4 at a time,
  spread across the sources), checks each piece against its SHA-1 hash
  before writing it, then hands the torrent back to the engine, which re-checks the
  files, finishes and shares. A piece whose hash matches
  no source (file changed on the site after the torrent was created)
  is never written: it is reported and waits for a peer. Addresses go
  through `safe_http` (never the local network), the rate limit is respected and
  nothing leaves when the VPN is down. After a restart in the middle,
  the pieces already written are re-read and kept.

- **Speed schedule** (`torrent/planning.rs`, settings in
  `veldra-core/src/speed_schedule.rs`). Off by default. A grid of
  7 × 24 cells (Monday 0:00 first, PC local time) says, for each
  hour, whether the usual limits apply or a second set of limits
  (download and upload). The service re-evaluates the limit at the start of each
  minute and changes it in the engine without stopping or restarting torrents.
  A non-zero limit is at least 16 KiB/s, the size of one block: below
  that, the engine could no longer exchange anything. On a relay
  (`VELDRA_RELAIS=1`), the schedule is ignored: the application only sets
  the upload limit there, applied at all hours.

`cargo test -p veldrad torrent::endurance` runs two engines linked locally:
crash in the middle of a download, truncated list and damaged piece on
disk (the final file must be identical to the original), then queue
and full disk.

### Trackers added by hand

"Trackers" tab of a download's detail, and "Trackers" button of a share
(My shares): paste one or more announce addresses (http, https, udp with
port), 30 at most per torrent (`service/src/torrent/trackers.rs`).

- Always a user action, torrent by torrent: nothing is added on its own.
- They stay on this PC, in `trackers-perso.json` (readable only by the user):
  the published `.torrent`, the listing, the magnet link and the hash do not change, and they
  are never passed on to other Veldras (an address may contain a personal
  key).
- The engine cannot change a running torrent's trackers: it is removed then
  put back with the same "info" part, the same folder, the same chosen files and the
  same pause state (fast resume, without re-reading everything). If putting it back fails, the
  torrent is restored as it was. Only trackers added by hand can be
  removed.
- Private torrents refused, as everywhere (#6).
- "Check" asks each tracker for its state for this torrent (BEP 48 scrape over
  http/https, BEP 15 over udp, `service/src/torrent/scrape.rs`): known sharers and
  downloaders, or the error. Only on click, never as a background task, through the
  VPN if one is set, and nothing if it is down.

## Ports

Settings > Network: manual forwarding (default) or automatic opening by the
router (UPnP, renewed every 20 minutes, to be enabled by the user). Default ports, changeable: TCP 47813
(torrents), TCP 47812 (listings and Iroh relays), UDP 47814 (DHT). Iroh also uses
UDP 47812 (direct connections) and UDP 47817 (relay address discovery): opened
by UPnP if enabled, otherwise Iroh uses hole punching or a relay. The Torznab API
opened to the local network (Settings › Torznab) answers on TCP 47811 (and the old
47818), never opened by UPnP. "Allow in the firewall" only opens it to local
networks. A
port change applies when the service restarts (button in Settings).

## Background service

```sh
veldrad install     # automatic startup + immediate launch
veldrad start       # immediate launch only
veldrad disable     # removes automatic startup, without stopping the service
veldrad status      # node state (JSON)
veldrad uninstall   # removes automatic startup and stops the service
```

- **Linux**: user systemd service (`~/.config/systemd/user/veldrad.service`),
  restarted 5 s after a stop, and started with the PC thanks to `loginctl enable-linger`.
  Without systemd: file `~/.config/autostart/veldrad.desktop`.
- **Windows**: `Veldra` entry in `HKCU\…\CurrentVersion\Run` (no need to be
  administrator). The client restarts the service if it stops answering.
- The client runs `veldrad install` (or `start` if automatic startup is
  disabled in Settings) if it does not find the service. `veldrad` must be
  next to the `veldra` executable.
- Local API: `127.0.0.1:47811`, random token in `api-token` (data folder,
  readable only by the user). No activity logging. Routes:
  `/v1/status`, `/v1/catalogue/…`, `/v1/torrents…`, `/v1/shares`, `/v1/settings`,
  `/v1/messagerie/…`.
- Network: outgoing UDP to the DHT (random local port). The torrent client has its
  own DHT node and falls back to IPv4 if IPv6 is disabled. Day's rendezvous:
  SHA-1 of `veldra:rendez-vous:v1:YYYY-MM-DD` (UTC).
  This address is public by construction (computable from the code): anyone
  can query it on the mainline DHT and list the IP:port of the Veldras online
  that day. The daily rotation only limits tracking of a fixed address
  over time (see "What an observer can see" in the README, issue #20).
  Iroh relays have their own rendezvous, `veldra:relais-iroh:v1:YYYY-MM-DD`.
  An optional **network word** (Settings › Network, issue #33) moves both:
  `…:v1:mot:<word>:YYYY-MM-DD`. Only Veldras with the same word find each other.
  This PC no longer announces itself at the public rendezvous, neither as a peer nor as a relay, and
  so no longer joins the public network. Still visible: neighbours on the local
  network, and torrent wishes announced to the DHT (one per torrent).

## Installing

Packages are in the repository's **Releases**, built by GitHub
(`.github/workflows/paquets.yml`) on each `vX.Y.Z` tag:

| System | File | Updates |
|---|---|---|
| Windows 10/11 64-bit | `Veldra-Mesh-…-Windows-installateur.exe` (no admin rights, Start menu) | offered (GitHub, peer to peer as fallback) |
| Windows 32-bit | `Veldra-Mesh-…-Windows-32bits-installateur.exe` | offered (GitHub, peer to peer as fallback) |
| Windows on ARM (Snapdragon...) | `Veldra-Mesh-…-Windows-ARM64-installateur.exe` | offered (GitHub, peer to peer as fallback) |
| Windows portable (no install) | `Veldra-Mesh-…-Windows-portable.zip` (also `-32bits-portable`, `-ARM64-portable`) | offered (GitHub, peer to peer as fallback) |
| Linux portable | `veldra-mesh-…-linux-x86_64-portable.tar.gz`, then `./veldra` | offered (GitHub, peer to peer as fallback) |
| Linux, all distributions | `veldra-mesh-…-linux-x86_64.tar.gz`, then `./installer.sh` (applications menu) | offered (GitHub, peer to peer as fallback) |
| macOS Apple Silicon | `Veldra-Mesh-…-macOS-AppleSilicon.dmg`, drag into Applications | offered (GitHub, peer to peer as fallback) |
| macOS Intel | `Veldra-Mesh-…-macOS-Intel.dmg`, drag into Applications | offered (GitHub, peer to peer as fallback) |
| Debian, Ubuntu, Mint | `sudo apt install ./veldra-mesh_…_amd64.deb` | new Release |
| Fedora, openSUSE | `sudo dnf install ./veldra-mesh-….x86_64.rpm` | new Release |
| Linux, no install | `Veldra-Mesh-…-x86_64.AppImage` | new Release |

Linux needs WebKitGTK 4.1 (`libwebkit2gtk-4.1-0` on Debian/Ubuntu,
`webkit2gtk4.1` on Fedora). `~/.local/share/veldra-mesh/desinstaller.sh`
removes the install for the user. The data stays.

Portable version: a `portable` file next to the executable puts all the data
in the `donnees` folder next to it (see `crates/veldra-core/src/paths.rs`),
and startup with the PC is disabled by default.

The Windows installer checks the processor and points to the right version
if this one is wrong (without this, Windows showed "This app can't
run on your PC" at launch).

Updates: each version is built on GitHub in a reproducible way,
then its release manifest is signed on GitHub after manual approval by the
creator. No PC publishes. Users receive it from GitHub (or from the
other Veldras if GitHub does not answer, with the same signature required) and
install it when they click "Install". Details, and how to
verify a binary yourself: [UPDATES.md](UPDATES.md).

## Building and running

Requirements: stable Rust (1.80 or later).

- **Windows**: WebView2 (already present on Windows 10/11) and the Visual Studio C++ build tools.
- **Linux (Debian/Ubuntu)**: `sudo apt install libwebkit2gtk-4.1-dev libssl-dev librsvg2-dev build-essential`

```sh
cargo test --workspace      # core tests
cargo build --workspace     # builds veldra and veldrad side by side
./target/debug/veldra       # runs the application (it starts the service)
```

For an installer: `cargo install tauri-cli --version "^2"` then `cargo tauri build`
in `app/src-tauri`.

### Previewing the interface in a browser

`app/ui` also opens in a browser, with a fake in-memory service
(`app/ui/js/preview.js`) that neither encrypts nor keeps anything:

```sh
cd app/ui && python3 -m http.server 8765   # then http://localhost:8765
```

Adding `?langue=en-GB&continent=europe` to the address simulates an already chosen language.

## Repository rules (open source)

- No secret, IP address or personal account in the code or in the history.
- Users' keys stay on their PC. The update signing key
  will never be in this repository (only its public key will be).
- No inline CSS or JavaScript: everything is in `app/ui/css` and `app/ui/js`,
  and the window's content security policy (CSP) forbids it anyway.

## License

Veldra Mesh is free software under the GNU GPL version 3 (see [LICENSE](../LICENSE)).
