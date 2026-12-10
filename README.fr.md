<div align="center">

<a href="README.fr.md"><img src="docs/images/vitrine/langue-fr-actif.svg" alt="Français (page actuelle)" height="64"></a>&nbsp;&nbsp;&nbsp;<a href="README.md"><img src="docs/images/vitrine/langue-en.svg" alt="Read this page in English" height="64"></a>

### 🇬🇧 English speaker? **[The main page is in English → README.md](README.md)**

<br>

<img src="docs/images/vitrine/logo.svg" alt="" width="96">

# Veldra Mesh

**Le partage de fichiers de pair à pair, sans serveur.**<br>
Un catalogue partagé, un moteur torrent intégré, un chat et des messages privés,<br>
sans compte chez personne et sans rien qu'on puisse éteindre.

[![Dernière version](https://img.shields.io/github/v/release/Veldra-opensource/veldra-mesh?label=version&color=2ea44f)](https://github.com/Veldra-opensource/veldra-mesh/releases/latest)
[![Licence GPL-3.0](https://img.shields.io/github/license/Veldra-opensource/veldra-mesh?label=licence)](LICENSE)
[![Windows · Linux · macOS](https://img.shields.io/badge/Windows%20%C2%B7%20Linux%20%C2%B7%20macOS-4f7cff)](#installer)
[![Feuille de route](https://img.shields.io/badge/feuille%20de%20route-en%20direct-5319e7)](https://github.com/users/Veldra-opensource/projects/1)
[![Testeurs recherchés](https://img.shields.io/badge/testeurs-recherch%C3%A9s-orange)](#tester-et-contribuer)

<a href="https://github.com/Veldra-opensource/veldra-mesh/releases/latest"><img src="docs/images/vitrine/telecharger-windows-fr.svg" alt="Télécharger pour Windows" height="56"></a>
<a href="https://github.com/Veldra-opensource/veldra-mesh/releases/latest"><img src="docs/images/vitrine/telecharger-linux-fr.svg" alt="Télécharger pour Linux" height="56"></a>
<a href="https://github.com/Veldra-opensource/veldra-mesh/releases/latest"><img src="docs/images/vitrine/telecharger-macos-fr.svg" alt="Télécharger pour macOS" height="56"></a>
<a href="docs/DOCKER.md"><img src="docs/images/vitrine/telecharger-docker-fr.svg" alt="Installer sur un NAS avec Docker" height="56"></a>

<br><br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/captures/catalogue-fr-sombre.webp">
  <img src="docs/images/captures/catalogue-fr-clair.webp" alt="Le catalogue de Veldra Mesh : films, séries, musique, livres et logiciels partagés par les autres utilisateurs" width="100%">
</picture>

</div>

## En deux mots

Veldra Mesh est une application de bureau pour **trouver, télécharger et partager des fichiers directement entre utilisateurs**. Il n'y a **aucun serveur central** : pas de site à faire tourner, pas de base de données à pirater, rien qu'on puisse couper. Chaque Veldra est un pair parmi les autres, et le réseau existe tant que des utilisateurs sont en ligne.

<table>
<tr>
<td width="33%" valign="top">

### 🌐 Sans serveur
Les Veldra se trouvent entre eux par le réseau DHT de BitTorrent et par [Iroh](https://iroh.computer), même derrière une box 4G/5G. Personne ne détient le réseau.

</td>
<td width="33%" valign="top">

### 🔑 Votre compte reste chez vous
Pas d'e-mail, pas d'inscription en ligne : votre compte est une paire de clés créée sur votre PC et protégée par votre mot de passe.

</td>
<td width="33%" valign="top">

### 📦 Tout en un
Catalogue, moteur torrent, lecteur, chat et messages privés dans une seule application. Rien d'autre à installer.

</td>
</tr>
</table>

## Ce que vous pouvez faire

<table>
<tr>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/captures/fiche-fr-sombre.webp">
  <img src="docs/images/captures/fiche-fr-clair.webp" alt="Une fiche du catalogue : copies disponibles, avis, partageur et détails">
</picture>

**Parcourir un catalogue partagé.** Films, séries, musique, livres, jeux, logiciels… Chaque partage a sa fiche, signée par son auteur, avec affiche et résumé (TMDB, MusicBrainz, IGDB avec vos propres clés), notes et avis, et une petite discussion.

</td>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/captures/telechargements-fr-sombre.webp">
  <img src="docs/images/captures/telechargements-fr-clair.webp" alt="La page Téléchargements avec la progression de chaque torrent">
</picture>

**Télécharger sans rien installer d'autre.** Le moteur torrent est intégré et continue fenêtre fermée. Vous pouvez aussi envoyer un torrent vers votre qBittorrent, Deluge, Transmission ou votre seedbox.

</td>
</tr>
<tr>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/captures/partages-fr-sombre.webp">
  <img src="docs/images/captures/partages-fr-clair.webp" alt="Mes partages : les dossiers partagés depuis ce PC">
</picture>

**Partager un dossier en un clic.** Il devient un torrent public avec sa fiche, visible des autres. Durée de partage au choix, partage depuis une seedbox, ou 24 h/24 depuis un NAS.

</td>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/captures/chat-fr-sombre.webp">
  <img src="docs/images/captures/chat-fr-clair.webp" alt="Le salon de discussion">
</picture>

**Discuter.** Un salon par langue, des messages privés chiffrés de bout en bout, des demandes (« quelqu'un a… ? ») et des chaînes de partageurs à suivre.

</td>
</tr>
<tr>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/captures/accueil-fr-sombre.webp">
  <img src="docs/images/captures/accueil-fr-clair.webp" alt="L'accueil, avec ses applis et ses fenêtres">
</picture>

**Un accueil à votre goût.** Nouveautés du catalogue, suivi de séries, statistiques, objectifs de partage, doublons… en petites fenêtres que vous rangez comme vous voulez.

</td>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/captures/maillage-fr-sombre.webp">
  <img src="docs/images/captures/maillage-fr-clair.webp" alt="Le Maillage : les Veldra connectés en ce moment">
</picture>

**Voir le réseau vivre.** Le Maillage montre les Veldra connectés en ce moment, sans pseudo ni adresse, et comment vous êtes relié (direct ou par relais).

</td>
</tr>
</table>

### Et aussi

- 🛡️ **Protection contre les pièges** : réputation des partageurs, alerte rouge quand un « film » contient un programme, partageurs masquables.
- 🔒 **VPN respecté** : Veldra Mesh ne passe que par la carte de votre VPN et coupe tout s'il se déconnecte. Port Proton VPN suivi automatiquement.
- 🗂️ **Rangement façon Plex / Jellyfin**, sous-titres, reprise de lecture, liste « À voir plus tard », alertes par mot-clé.
- 🔌 **Plugins et Torznab** : Prowlarr, Sonarr et Radarr cherchent dans votre catalogue comme dans un indexeur.
- 🖥️ **Serveur maison** : le service tourne aussi sur un NAS ou un serveur Linux, piloté depuis l'application.
- 🌍 **Six langues** : français, anglais, espagnol, allemand, italien, portugais (brésilien).
- 🔄 **Mises à jour signées** : vérifiées avant installation, depuis GitHub ou depuis les autres Veldra.

## Installer

Toutes les versions sont dans la **[dernière Release](https://github.com/Veldra-opensource/veldra-mesh/releases/latest)**, compilées par GitHub à partir de ce dépôt. La page [site.veldra.cc/mesh](https://site.veldra.cc/mesh/) propose aussi la bonne version pour votre système.

**Copie de secours :** <https://git.veldra.cc/veldra-opensource/veldra-mesh>. Si GitHub n'est plus joignable, le code, les dernières versions téléchargeables et les issues y restent disponibles (copie publique en lecture seule, mise à jour toutes les heures).

| Système | Fichier à prendre |
| --- | --- |
| **Windows 10 / 11** (la plupart des PC) | `Veldra-Mesh-…-Windows-installateur.exe` |
| Windows 32 bits · ARM64 (Snapdragon, Surface Pro X) | `…-Windows-32bits-installateur.exe` · `…-Windows-ARM64-installateur.exe` |
| Windows sans installation | `…-Windows-portable.zip` |
| **Debian, Ubuntu, Mint** | `sudo apt install ./veldra-mesh_…_amd64.deb` |
| **Fedora, openSUSE, RHEL** | `sudo dnf install ./veldra-mesh-….x86_64.rpm` |
| Toute distribution Linux | `…-x86_64.AppImage`, ou `…-linux-x86_64.tar.gz` puis `./installer.sh` (mises à jour automatiques) |
| **macOS 11+**, Apple Silicon (M1…M4) · Intel | `…-macOS-AppleSilicon.dmg` · `…-macOS-Intel.dmg` |
| **NAS / serveur** (Synology, QNAP, Unraid…) | Image Docker `ghcr.io/veldra-opensource/veldra-mesh`, voir [docs/DOCKER.md](docs/DOCKER.md) |

<details>
<summary><b>Windows affiche « Windows a protégé votre ordinateur »</b></summary>

Les installateurs ne sont pas encore signés (signature en préparation, [#19](https://github.com/Veldra-opensource/veldra-mesh/issues/19)). Cliquez sur **Informations complémentaires** puis **Exécuter quand même**. L'installateur ne demande pas de droits administrateur, ajoute Veldra Mesh au menu Démarrer et vérifie que vous avez pris la bonne version pour votre processeur.
</details>

<details>
<summary><b>macOS refuse d'ouvrir l'application</b></summary>

L'application n'est pas encore notarisée par Apple. Au premier lancement, allez dans **Réglages Système › Confidentialité et sécurité** et cliquez sur **Ouvrir quand même** (macOS 14 et avant : clic droit sur l'application › **Ouvrir**). Il n'y a plus à le refaire ensuite.
</details>

<details>
<summary><b>Linux : dépendances</b></summary>

Veldra Mesh demande WebKitGTK 4.1 (`libwebkit2gtk-4.1-0` sous Debian/Ubuntu, `webkit2gtk4.1` sous Fedora), déjà présent sur la plupart des bureaux.
</details>

**Mises à jour.** Windows, macOS, l'archive Linux `installer.sh` et les versions portables trouvent les nouvelles versions tout seuls. Chaque version est compilée sur GitHub de façon reproductible, signée après validation manuelle, puis vérifiée par votre Veldra avant d'attendre votre clic sur **Installer**. Les paquets `.deb`, `.rpm` et AppImage se mettent à jour en installant la nouvelle Release. Détails : [docs/UPDATES.md](docs/UPDATES.md).

## Comment ça marche

```mermaid
flowchart LR
    A["💻 Votre Veldra<br/>application + service"] <-->|"DHT + Iroh<br/>fiches signées, chat, messages"| B["🌐 Autres Veldra"]
    A <-->|"BitTorrent<br/>les fichiers"| C["📦 Pairs BitTorrent"]
```

1. **Un service tourne en arrière-plan** (`veldrad`) : nœud DHT, moteur torrent, catalogue, messagerie. Il continue quand la fenêtre est fermée.
2. **Les Veldra se trouvent sans serveur** : chacun s'annonce chaque jour à une adresse convenue du DHT BitTorrent, puis ils se parlent par Iroh (QUIC chiffré), même derrière un CGNAT.
3. **Les fiches circulent de pair en pair**, signées par leur auteur (Ed25519) et vérifiées à l'arrivée. Chaque PC construit son propre catalogue.
4. **Les fichiers passent en BitTorrent**, compatibles avec tous les clients existants.

Le fonctionnement détaillé est dans [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) (en anglais).

## Sécurité et vie privée

| Échange | Chiffré ? |
| --- | --- |
| Messages privés | ✅ De bout en bout (X25519 + XChaCha20-Poly1305) |
| Chat, fiches du catalogue | ✅ En transit (Iroh, QUIC). Un salon reste public : tout Veldra peut le lire. |
| Votre compte | ✅ Clé privée chiffrée par votre mot de passe (Argon2id) |
| Mises à jour | ✅ Signées (Ed25519) et vérifiées, empreinte SHA-256 de chaque fichier |
| Téléchargements et DHT BitTorrent | ❌ Non, comme dans la plupart des clients BitTorrent |

> [!IMPORTANT]
> Comme dans tout client BitTorrent, **votre adresse IP est visible des pairs avec qui vous échangez**, et n'importe qui peut savoir que vous utilisez Veldra Mesh. Un **VPN est recommandé** : dans **Réglages › VPN**, Veldra Mesh se lie à sa carte réseau et coupe tout si le VPN tombe.

<details>
<summary><b>Ce qu'un observateur peut voir, et les autres protections</b></summary>

- **Que vous utilisez Veldra Mesh.** Pour se trouver sans serveur central, chaque Veldra s'annonce chaque jour à une adresse du DHT BitTorrent public, calculable depuis le code source. N'importe qui peut l'interroger et obtenir l'IP et le port des Veldra en ligne ce jour-là. Un [mot de réseau facultatif](https://github.com/Veldra-opensource/veldra-mesh/issues/33) permet un rendez-vous que seuls ceux qui le connaissent peuvent calculer.
- **Ce que vous partagez.** Chaque torrent que vous téléchargez ou partagez annonce votre IP sur le DHT public pour ce torrent.
- **Les torrents privés ne sont jamais partagés** : un `.torrent` marqué « privé » (BEP 27) est refusé.
- **Les ports ne s'ouvrent pas tout seuls** : l'UPnP est désactivé par défaut.
- Les pairs annoncés avec une adresse locale ou privée sont ignorés, pour qu'un pair malveillant ne puisse pas viser votre réseau local.
- Les fiches reçues sont vérifiées (signature) et bornées champ par champ, avec un quota par clé.
- Les clés d'API (TMDB, IGDB…) sont rangées dans le trousseau du système, jamais dans un fichier.
- Le code ne contient aucune clé, aucun compte, aucune adresse IP.
</details>

Vous avez trouvé une faille ? Merci de ne pas la publier dans une issue : utilisez **[Signaler une vulnérabilité](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/new)**.

## Feuille de route

👉 **[Voir la feuille de route en temps réel](https://github.com/users/Veldra-opensource/projects/1)** · [Tout ce qui a déjà été fait, en anglais](docs/ROADMAP.md)

**Priorité actuelle : la solidité.** En cours :

- [Signature des installateurs Windows](https://github.com/Veldra-opensource/veldra-mesh/issues/19) : moins d'alertes SmartScreen ; le workflow est prêt, en attente du certificat.

Dernières nouveautés :

- Chaque version passe maintenant par une [chaîne de tests](tools/chain/README.md) sur notre machine de test, une étape à la fois (installation et mise à jour, maillage, interface, charge, Prowlarr, Debian et Ubuntu), et par un [test visuel](https://github.com/Veldra-opensource/veldra-mesh/issues/204) de chaque page.
- Nouvelle page **Réglages › Serveur** en onglets, plusieurs serveurs (Linux, Docker, NAS), page web du serveur et mises à jour indépendantes.
- [Demander aux Veldra connectés](https://github.com/Veldra-opensource/veldra-mesh/issues/173) qui partage un fichier quand personne n'est trouvé.
- [Notifications du système](https://github.com/Veldra-opensource/veldra-mesh/issues/164) fenêtre fermée, sous Windows et Linux.
- Dix nouveautés : durée de partage par torrent, chaînes suivies, sous-titres, reprise de lecture, « À voir plus tard », alertes par mot-clé, statistiques, rangement Plex / Jellyfin, quatre nouvelles langues.
- [Choisir où télécharger](https://github.com/Veldra-opensource/veldra-mesh/issues/157) : Veldra Mesh, votre logiciel torrent ou votre seedbox.

## Tester et contribuer

Veldra Mesh est **en développement actif** : il fonctionne au quotidien, mais attendez-vous à des bugs et à des changements entre deux versions. **Nous cherchons des testeurs**, en particulier derrière une box 4G/5G ou un CGNAT, sur Windows 32 bits ou ARM64, et sur des distributions Linux variées.

- **Tester** : racontez-nous ce qui marche ou non dans une [issue](https://github.com/Veldra-opensource/veldra-mesh/issues/new/choose) (système, version, ce que vous faisiez).
- **Donner votre avis** : commentez les issues de la [feuille de route](https://github.com/users/Veldra-opensource/projects/1).
- **Traduire** : l'interface est dans `app/ui/js/locales/`. Corrections et nouvelles langues bienvenues.
- **Comment on travaille** : tests sur nos machines Windows et Linux avant GitHub, une issue par chantier, une version chaque samedi : [**notre organisation**](docs/HOW-WE-WORK.md), le [**calendrier des versions**](docs/HOW-WE-WORK.md#release-calendar) et le [**journal des modifications**](CHANGELOG.md).
- **Écrire du code** : les pull requests sont bienvenues. Pour un gros changement, ouvrez d'abord une issue. Aucun secret, aucune IP, aucun compte personnel dans le code ; pas de CSS ni de JavaScript en ligne dans l'interface ; `cargo test --workspace` doit passer.

<details>
<summary><b>Compiler depuis les sources</b></summary>

Prérequis : Rust stable (1.80 ou plus). Sous Windows, WebView2 et les outils de build C++ de Visual Studio. Sous Debian/Ubuntu :

```sh
sudo apt install libwebkit2gtk-4.1-dev libssl-dev librsvg2-dev build-essential
```

```sh
cargo test --workspace      # tests
cargo build --workspace     # construit l'application (veldra) et le service (veldrad)
./target/debug/veldra       # lance l'application, qui démarre le service
```

L'interface s'ouvre aussi dans un navigateur, avec un faux service en mémoire : `cd app/ui && python3 -m http.server 8765`, puis `http://localhost:8765`. Les captures de cette page viennent de cet aperçu.

| Dossier | Rôle |
| --- | --- |
| `crates/veldra-core` | Cœur sans interface : identité, chiffrement, fiches, règles. |
| `service` | Service d'arrière-plan `veldrad` : DHT, moteur torrent, catalogue, messagerie, API locale. |
| `app/src-tauri` | Application Tauri 2. |
| `app/ui` | Interface HTML/CSS/JS, sans framework. |
| `outils/docker` | Lanceur de l'image Docker (NAS), voir le `Dockerfile` à la racine. |
| `docs` | [Architecture](docs/ARCHITECTURE.md), [mises à jour](docs/UPDATES.md), [relais serveur](docs/RELAY.md), [NAS Docker](docs/DOCKER.md), [Boutique](docs/SHOP.md), [plugins](docs/PLUGINS.md) (en anglais). |
</details>

## Contributeurs

Merci à celles et ceux qui ont participé au code :

- **Geoffrey Vogel** ([@GeoffreyVogel1](https://github.com/GeoffreyVogel1)) : mot de réseau facultatif pour le rendez-vous DHT (#33).
- **aritmp** ([@aritmp](https://github.com/aritmp)) : messages privés des anciennes versions qui ne se perdent plus (#70), fiches datées dans le futur refusées (#36), actions GitHub épinglées par empreinte (#35), cinq failles signalées et corrigées dans la 0.3.4 (VPN, messages privés, liens magnet, API locale, réseau local).

## Licence

Veldra Mesh est un logiciel libre sous licence **GNU GPL version 3**. Voir [LICENSE](LICENSE). Chaque utilisateur est responsable de ce qu'il partage.

<div align="center">
<br>
<a href="README.fr.md"><img src="docs/images/vitrine/langue-fr-actif.svg" alt="Français" height="48"></a>&nbsp;&nbsp;<a href="README.md"><img src="docs/images/vitrine/langue-en.svg" alt="English" height="48"></a>
</div>
