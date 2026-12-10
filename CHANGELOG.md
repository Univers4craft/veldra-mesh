# Journal des modifications · Changelog

Chaque PR ajoute sa ligne sous « Non publié », en français puis en anglais.
À la sortie d'une version, ce bloc devient le titre de la version.
Each PR adds its line under "Unreleased", in French then English.
On release, that block becomes the version heading.

## Non publié · Unreleased

### Corrections · Fixes
- 🇫🇷 Torznab : Prowlarr accepte maintenant Veldra Mesh comme indexeur ; une recherche sans mot renvoie les dernières fiches, comme un flux RSS (#209).
- 🇬🇧 Torznab: Prowlarr now accepts Veldra Mesh as an indexer; a search with no words returns the latest listings, like an RSS feed (#209).
- 🇫🇷 Catalogue : la recherche par années triée par titre est instantanée sur un gros catalogue (2,3 s → quelques ms sur 100 000 fiches) (#200).
- 🇬🇧 Catalogue: searching by years sorted by title is instant on a big catalogue (2.3 s → a few ms on 100,000 listings) (#200).
- 🇫🇷 Interface : le chat, la carte « Sources du catalogue » et les choix UPnP / source des mises à jour ne sont plus écrasés à côté du panneau de droite ; sur la page web d'un serveur, Torznab s'affiche après la connexion au lieu de « Session expirée » (#205, #206).
- 🇬🇧 Interface: the chat, the "Catalogue sources" card and the UPnP / update source choices are no longer squeezed next to the right panel; on a server's web page, Torznab shows after signing in instead of "Session expired" (#205, #206).

### Projet · Project
- 🇫🇷 Test visuel obligatoire avant toute fusion et toute version : toutes les pages et sections des réglages, en sombre et en clair, fenêtre large et étroite, comparées à des captures de référence relues, avec contrôle de la mise en page (panneau de droite, blocs CSS perdus) (#204).
- 🇬🇧 Required visual test before any merge and any release: every page and settings section, dark and light, wide and narrow window, compared with reviewed reference screenshots, with layout checks (right panel, lost CSS blocks) (#204).
- 🇫🇷 Chaîne de tests sur le PC de tests, une étape à la fois, chacune seulement si la précédente est verte : code et sécurité, installation et mise à jour, maillage de bout en bout (3 nœuds isolés d'Internet qui s'échangent fiche, messages et torrent), interface (Playwright, captures comparées), charge (100 000 fiches), Torznab contre un vrai Prowlarr, Linux réel (Debian, Ubuntu) ([tools/chain](tools/chain/README.md), #199).
- 🇬🇧 Test chain on the test PC, one stage at a time, each only when the previous one is green: code and security, install and update, mesh end to end (3 nodes cut off from the Internet exchanging a listing, messages and a torrent), interface (Playwright, compared screenshots), load (100,000 listings), Torznab against a real Prowlarr, real Linux (Debian, Ubuntu) ([tools/chain](tools/chain/README.md), #199).

## v0.3.15 · 2026-12-10

### Corrections · Fixes
- 🇫🇷 Interface : le panneau de droite (réseau, contacts en ligne, téléchargements) réapparaît, ainsi que les animations et l'affichage adapté aux petites fenêtres, cassés par le passage du code en anglais (#203).
- 🇬🇧 Interface: the right panel (network, online contacts, downloads) is back, along with animations and the small-window layout, broken by the move to English code (#203).
- 🇫🇷 Partages : un fichier supprimé du dossier partagé (ex. `createNFO.bat`) n'est plus recréé, rempli de zéros, au démarrage suivant ; l'installateur Windows arrête aussi le service avant la mise à jour (#184).
- 🇬🇧 Shares: a file deleted from a shared folder (e.g. `createNFO.bat`) is no longer recreated, filled with zeros, on the next start; the Windows installer also stops the service before updating (#184).
- 🇫🇷 Sécurité : SQLite embarqué mis à jour (rusqlite 0.41, SQLite 3.54) contre une lecture de mémoire non initialisée avec un fichier -wal piégé (RUSTSEC-2026-0459) ; p521 mis à jour (fuite possible de clé privée, utilisé par le SSH du serveur) (#192).
- 🇬🇧 Security: bundled SQLite updated (rusqlite 0.41, SQLite 3.54) against an uninitialised memory read with a crafted -wal file (RUSTSEC-2026-0459); p521 updated (possible private key leak, used by the server's SSH) (#192).
- 🇫🇷 Sécurité : un plugin ne peut plus atteindre le prototype de son espace de stockage (clé `__proto__` ou `constructor`) ; le guide Docker échappe les barres obliques inverses des chemins dans le `compose.yaml` généré (alertes CodeQL).
- 🇬🇧 Security: a plugin can no longer reach the prototype of its storage (`__proto__` or `constructor` key); the Docker guide escapes backslashes of paths in the generated `compose.yaml` (CodeQL alerts).

### Projet · Project
- 🇫🇷 Sécurité : contrôles automatiques à chaque push (cargo audit, cargo deny, clippy strict, CodeQL, hadolint, trivy) et fuzzing des entrées réseau ; serde_json mis à jour (3 failles RustSec) ([docs/SECURITE.md](docs/SECURITE.md)).
- 🇬🇧 Security: automatic checks on every push (cargo audit, cargo deny, strict clippy, CodeQL, hadolint, trivy) and fuzzing of network inputs; serde_json updated (3 RustSec advisories) ([docs/SECURITE.en.md](docs/SECURITE.en.md)).
- 🇫🇷 Machine de test : un seul gros travail à la fois, de jour comme de nuit (verrou commun aux runners Windows et WSL).
- 🇬🇧 Test machine: one heavy job at a time, day and night (lock shared by the Windows and WSL runners).
- 🇫🇷 Copie de secours publique hors de GitHub : https://git.veldra.cc (code, dernières versions, issues ; mise à jour toutes les heures) (#185).
- 🇬🇧 Public backup copy outside GitHub: https://git.veldra.cc (code, latest builds, issues; updated every hour) (#185).
- 🇫🇷 Nouveau circuit de travail : tout est testé sur le Forgejo de travail et le PC Windows de tests avant GitHub, une seule PR par lot, environ une version par semaine ([docs/HOW-WE-WORK.md](docs/HOW-WE-WORK.md)).
- 🇬🇧 New workflow: everything is tested on the work Forgejo and the Windows test PC before GitHub, one PR per batch, about one release a week ([docs/HOW-WE-WORK.md](docs/HOW-WE-WORK.md)).
- 🇫🇷 Modèle d'issue « Retour utilisateur » (version, système, journal) et étiquettes de priorité (urgent, important, plus tard).
- 🇬🇧 "User feedback" issue template (version, system, log) and priority labels (urgent, important, later).
- 🇫🇷 Tests plus rapides sur nos machines : un commit déjà vert ou un push sans Rust ne relance pas les tests, cache de compilation partagé, tests Linux (Debian, Ubuntu) et analyses longues la nuit, deux travaux lourds au plus sur le PC de tests (#189).
- 🇬🇧 Faster CI on our machines: an already-green commit or a push without Rust changes skips the tests, shared build cache, Linux tests (Debian, Ubuntu) and long analyses at night, at most two heavy jobs on the test PC (#189).
- 🇫🇷 Le Forgejo de travail recopie les issues GitHub et tient une feuille de route Idées / Prévu / En cours / Fait, toutes les 30 minutes.
- 🇬🇧 The work Forgejo mirrors GitHub issues and keeps an Ideas / Planned / In progress / Done roadmap, every 30 minutes.
- 🇫🇷 Code en anglais : noms, fichiers, styles, clés de traduction et commentaires. L'interface reste traduite (fr, en…). Le README principal est en anglais, la version française est dans [README.fr.md](README.fr.md). La documentation technique est en anglais ([docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [CONTRIBUTING.md](CONTRIBUTING.md)). Les commits suivent Conventional Commits, et la couverture des tests est mesurée avec un seuil, les deux vérifiés par la CI. Rien ne change pour les versions installées : réseau, données et réglages restent compatibles (#186).
- 🇬🇧 Code in English: names, files, styles, translation keys and comments. The interface is still translated (fr, en…). The main README is in English, with the French version in [README.fr.md](README.fr.md). Technical docs are in English ([docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [CONTRIBUTING.md](CONTRIBUTING.md)). Commits follow Conventional Commits and test coverage is measured against a threshold, both checked in CI. Installed versions are unaffected: network, data and settings stay compatible (#186).

## v0.3.14 · 2026-12-09

- 🇫🇷 Torznab (Prowlarr, Radarr) : un film est retrouvé quel que soit son titre (chiffres romains ou arabes, français ou anglais via TMDB, IMDb), le bon film en tête (#178, #180, #181).
- 🇬🇧 Torznab (Prowlarr, Radarr): a film is found whatever its title (Roman or Arabic numerals, French or English through TMDB, IMDb), the right film first (#178, #180, #181).
- 🇫🇷 Tests : plus de découverte locale (LSD) dans le moteur torrent pendant les tests (#179).
- 🇬🇧 Tests: no local discovery (LSD) in the torrent engine during tests (#179).

## v0.3.13 · 2026-12-09

- 🇫🇷 Réglages › Serveur refait en onglets, avec le pare-feu du serveur (#176).
- 🇬🇧 Settings › Server redone as tabs, with the server firewall (#176).
- 🇫🇷 Torznab : bouton « Autoriser dans le pare-feu » quand le réseau local est ouvert (#174).
- 🇬🇧 Torznab: "Allow in firewall" button when the local network is open (#174).
- 🇫🇷 Téléchargements : les Veldra connectés sont interrogés quand personne n'est trouvé.
- 🇬🇧 Downloads: connected Veldra users are asked when nobody is found.
- 🇫🇷 Page web du serveur : « En ligne » et « Maillage » montrent les personnes vues par le serveur (#172).
- 🇬🇧 Server web page: "Online" and "Mesh" show the people the server sees (#172).

Versions précédentes : notes des [releases GitHub](https://github.com/Veldra-opensource/veldra-mesh/releases).
Earlier versions: see the [GitHub releases](https://github.com/Veldra-opensource/veldra-mesh/releases).
