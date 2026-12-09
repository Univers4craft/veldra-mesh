<div align="center">

# Veldra Mesh

**Partage de fichiers pair à pair, 100 % décentralisé. Aucun serveur central, aucun compte à créer chez qui que ce soit.**

Windows · Linux · logiciel libre (GPL-3.0)

[![Dernière version](https://img.shields.io/github/v/release/Veldra-opensource/veldra-mesh?label=version&color=2ea44f)](https://github.com/Veldra-opensource/veldra-mesh/releases/latest)
[![État : en développement](https://img.shields.io/badge/%C3%A9tat-en%20d%C3%A9veloppement-orange)](#état-du-projet)
[![Testeurs recherchés](https://img.shields.io/badge/testeurs-recherch%C3%A9s-blueviolet)](#tester-et-contribuer)
[![Feuille de route](https://img.shields.io/github/issues/Veldra-opensource/veldra-mesh/feuille%20de%20route?label=feuille%20de%20route&color=5319e7)](https://github.com/users/Veldra-opensource/projects/1)
[![En cours](https://img.shields.io/github/issues/Veldra-opensource/veldra-mesh/en%20cours?label=en%20cours&color=fbca04)](https://github.com/Veldra-opensource/veldra-mesh/issues?q=is%3Aissue%20state%3Aopen%20label%3A%22en%20cours%22)
[![Licence](https://img.shields.io/github/license/Veldra-opensource/veldra-mesh?label=licence)](LICENSE)

**Français** · [English](README.en.md)

[Télécharger](https://site.veldra.cc/mesh/) · [Feuille de route](https://github.com/users/Veldra-opensource/projects/1) · [Signaler un problème](https://github.com/Veldra-opensource/veldra-mesh/issues/new) · [Fonctionnement détaillé](docs/FONCTIONNEMENT.md)

</div>

---

## Qu'est-ce que Veldra Mesh ?

Veldra Mesh est une application de bureau pour partager et trouver des fichiers directement entre utilisateurs. Il n'y a **aucun serveur central** : pas de site à faire tourner, pas de base de données à pirater, rien qu'on puisse éteindre. Chaque Veldra est un pair parmi les autres, et le réseau existe tant que des utilisateurs sont en ligne.

- **Catalogue partagé** : films, séries, musique, livres, jeux, logiciels… Chaque partage est décrit par une fiche signée par son auteur, qui circule de pair en pair. Les affiches et résumés peuvent être complétés automatiquement (TMDB, MusicBrainz, IGDB, avec vos propres clés).
- **Moteur torrent intégré** : rien d'autre à installer. Les téléchargements continuent fenêtre fermée, grâce au service d'arrière-plan.
- **Mes partages** : choisissez un dossier, il devient un torrent public avec sa fiche, visible par les autres.
- **Identité sans serveur** : votre compte est une paire de clés créée sur votre PC et protégée par votre mot de passe. Personne d'autre ne la détient.
- **Chat et messages privés** : un salon par langue, et des messages privés chiffrés de bout en bout.
- **Multilingue** : français, anglais, espagnol, allemand, italien et portugais (brésilien).
- **Sources libres par défaut** : le catalogue démarre avec les collections du domaine public et sous licence libre d'Archive.org.

Chaque utilisateur est responsable de ce qu'il partage.

## Installer

La page **[site.veldra.cc/mesh](https://site.veldra.cc/mesh/)** propose la bonne version pour votre système. Tous les fichiers sont aussi dans la **[dernière Release](https://github.com/Veldra-opensource/veldra-mesh/releases/latest)**, compilés par GitHub à partir de ce dépôt.

### Windows 10 et 11

| Votre PC | Fichier |
| --- | --- |
| 64 bits (la plupart des PC) | `Veldra-Mesh-…-Windows-installateur.exe` |
| 32 bits | `Veldra-Mesh-…-Windows-32bits-installateur.exe` |
| ARM64 (Snapdragon, Surface Pro X…) | `Veldra-Mesh-…-Windows-ARM64-installateur.exe` |
| Sans installation (clé USB…) | `Veldra-Mesh-…-Windows-portable.zip`, `-32bits-portable.zip` ou `-ARM64-portable.zip` |

L'installateur ne demande pas de droits administrateur et ajoute Veldra Mesh au menu Démarrer. Il vérifie votre processeur et vous indique la bonne version si ce n'est pas la sienne. Les installateurs ne sont pas encore signés (signature Authenticode en préparation, [#19](https://github.com/Veldra-opensource/veldra-mesh/issues/19)) : si Windows affiche « Windows a protégé votre ordinateur », cliquez sur **Informations complémentaires** puis **Exécuter quand même**. Même une fois signés, cet avertissement peut encore apparaître quelques semaines, le temps que Windows connaisse le certificat.

### Linux (x86_64)

| Distribution | Commande ou fichier |
| --- | --- |
| Debian, Ubuntu, Mint | `sudo apt install ./veldra-mesh_…_amd64.deb` |
| Fedora, openSUSE, RHEL | `sudo dnf install ./veldra-mesh-….x86_64.rpm` |
| Toutes, sans installation | `Veldra-Mesh-…-x86_64.AppImage` (le rendre exécutable, puis le lancer) |
| Toutes, installation dans votre compte | `veldra-mesh-…-linux-x86_64.tar.gz`, puis `./installer.sh` |
| Toutes, portable | `veldra-mesh-…-linux-x86_64-portable.tar.gz`, puis `./veldra` |

Linux demande WebKitGTK 4.1 (`libwebkit2gtk-4.1-0` sous Debian/Ubuntu, `webkit2gtk4.1` sous Fedora), déjà présent sur la plupart des bureaux.

### macOS 11 Big Sur et plus récents (à partir de la prochaine version)

| Votre Mac | Fichier |
| --- | --- |
| Apple Silicon (M1, M2, M3, M4…) | `Veldra-Mesh-…-macOS-AppleSilicon.dmg` |
| Intel | `Veldra-Mesh-…-macOS-Intel.dmg` |

Ouvrez le `.dmg` et glissez Veldra Mesh dans **Applications**. Le service d'arrière-plan démarre avec votre session (agent launchd). L'application n'est pas encore notarisée par Apple : au premier lancement, macOS refuse de l'ouvrir. Allez dans **Réglages Système › Confidentialité et sécurité** et cliquez sur **Ouvrir quand même** (macOS 14 et avant : clic droit sur l'application › **Ouvrir**). Il n'y a plus à le refaire ensuite.

### NAS et serveur maison (Docker)

Pour partager 24 h/24 sans PC allumé, le service tourne aussi sur un NAS (Synology, QNAP…) ou un serveur maison, en image Docker pour amd64 et arm64 : `ghcr.io/veldra-opensource/veldra-mesh`. L'application s'y connecte dans **Réglages › Serveur** (onglet **Docker** ou **NAS**), sur le réseau local, avec le jeton du conteneur. Mode d'emploi (Synology, QNAP, docker compose) : [docs/DOCKER.md](docs/DOCKER.md).

### Mises à jour

Les versions Windows et macOS, l'archive Linux `installer.sh` et les versions portables trouvent les nouvelles versions toutes seules : sur GitHub d'abord, auprès des autres Veldra si GitHub ne répond pas. Une nouvelle version est téléchargée et vérifiée, puis attend votre clic sur **Installer** (Réglages › Mises à jour, où l'installation automatique peut aussi être choisie). Les paquets `.deb`, `.rpm` et AppImage se mettent à jour en installant la nouvelle Release.

Chaque version est compilée sur GitHub de façon reproductible, puis signée sur GitHub après validation manuelle. Aucun PC ne publie de version. Détails et vérification d'un binaire : [docs/MISES-A-JOUR.md](docs/MISES-A-JOUR.md).

## Sécurité et vie privée

Veldra Mesh utilise BitTorrent pour les fichiers. Comme dans tout client BitTorrent, **votre adresse IP est visible des pairs avec qui vous échangez**. Voici précisément ce qui est chiffré et ce qui ne l'est pas.

| Échange | Chiffré ? | Détail |
| --- | --- | --- |
| Messages privés | ✅ De bout en bout | Seul le destinataire peut les lire (X25519 + XChaCha20-Poly1305). Les pairs qui les relaient ne voient que des octets chiffrés. |
| Chat (salons par langue) | ✅ En transit | Chiffré de service à service, mais un salon est public : tout Veldra peut le lire. |
| Votre compte (clé privée) | ✅ Sur le disque | Chiffré par votre mot de passe (Argon2id + XChaCha20-Poly1305). Un mot de passe oublié ne peut pas être récupéré. |
| Clés d'API (TMDB, IGDB…) | ✅ | Rangées dans le trousseau du système, jamais dans un fichier. |
| Mises à jour | ✅ Signées | Fiche de version signée (Ed25519) sur GitHub après validation manuelle, vérifiée de la même façon qu'elle vienne de GitHub ou d'un autre Veldra, avec l'empreinte SHA-256 de chaque fichier. |
| Fiches du catalogue | ✅ Signées, chiffrées en transit | L'auteur est vérifié, et les fiches passent par Iroh (QUIC chiffré). Seuls les échanges avec les anciennes versions passent encore en HTTP non chiffré. |
| Téléchargements BitTorrent | ❌ Non | Le trafic torrent n'est pas chiffré, comme la plupart des clients. |
| DHT BitTorrent | ❌ Non | Standard BitTorrent, public par nature. |

### Ce qu'un observateur peut voir

- **Que vous utilisez Veldra Mesh.** Pour se trouver sans serveur central, chaque Veldra s'annonce chaque jour à une adresse convenue du DHT BitTorrent public. Cette adresse se calcule depuis le code source, ouvert à tous : n'importe qui (chercheur, FAI, société de surveillance) peut l'interroger et obtenir l'IP et le port de tous les Veldra en ligne ce jour-là. C'est un compromis de tout réseau ouvert sans serveur : un secret placé dans le logiciel serait connu de chaque personne qui l'installe.
- **Ce que vous partagez.** Comme avec n'importe quel client BitTorrent, chaque torrent que vous téléchargez ou partagez annonce votre IP sur le DHT public pour ce torrent.
- **Les torrents privés ne sont jamais partagés.** Un `.torrent` marqué « privé » (BEP 27) par son tracker est refusé, pour ne jamais exposer sur le DHT public un contenu prévu pour un cercle restreint.
- **Les ports ne s'ouvrent pas tout seuls.** L'UPnP est désactivé par défaut : c'est vous qui décidez d'ouvrir vos ports dans **Réglages › Réseau**.

### Un VPN est recommandé

Pour cacher votre adresse IP et votre trafic, utilisez un VPN. Dans **Réglages › VPN**, choisissez la carte réseau de votre VPN : Veldra Mesh ne passera que par elle, et **coupe tout** (DHT, pairs, trackers) si le VPN se déconnecte, puis reprend tout seul à son retour. Sans VPN choisi, un avertissement rappelle que votre IP publique est visible.

Si votre VPN ouvre un port (Proton VPN avec « Redirection de port », en NAT-PMP), Veldra Mesh le demande, le renouvelle toutes les 45 secondes et suit ses changements à chaque reconnexion : les autres peuvent se connecter à vous même derrière le VPN.

### Autres protections

- Les pairs annoncés avec une adresse locale ou privée sont ignorés, pour qu'un pair malveillant ne puisse pas viser votre réseau local.
- Les fiches reçues sont vérifiées (signature) et bornées champ par champ.
- Le code ne contient aucune clé, aucun compte, aucune adresse IP : tout ce qui est personnel reste sur votre PC.

Vous avez trouvé une faille ? Merci de ne pas la publier dans une issue : utilisez **[Signaler une vulnérabilité](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/new)** (onglet Security du dépôt).

## Feuille de route

👉 **[Voir la feuille de route en temps réel](https://github.com/users/Veldra-opensource/projects/1)**

Chaque chantier est une issue avec l'étiquette [`feuille de route`](https://github.com/Veldra-opensource/veldra-mesh/issues?q=is%3Aissue%20label%3A%22feuille%20de%20route%22), rangée sur le tableau en **Idées**, **Prévu**, **En cours** ou **Fait**. Le tableau avance au fil du développement, et une issue se ferme toute seule (colonne Fait) quand le travail est livré.

**Priorité actuelle : la solidité.** Les nouvelles fonctions sont gelées le temps de renforcer la sécurité et la fiabilité. Chantier en cours :

- [Signature des installateurs Windows](https://github.com/Veldra-opensource/veldra-mesh/issues/19) : signature Authenticode sur GitHub, clé gardée dans un HSM, pour moins d'alertes SmartScreen ; le workflow est prêt, en attente du certificat ([docs/SIGNATURE-WINDOWS.md](docs/SIGNATURE-WINDOWS.md))

Déjà fait :

- Nouvelle page Réglages › Serveur (prochaine version) : plusieurs serveurs enregistrés (Linux, Docker, NAS) dans une barre en haut, bandeau d'état avec les actions (page web, redémarrer, arrêter), onglets Vue d'ensemble, Partage, Ressources, Accès à distance, Mises à jour, Sécurité et Journal, assistant d'ajout en 4 étapes, barre « Appliquer au serveur » pour les réglages modifiés, et bouton pour ouvrir le pare-feu du serveur (ufw ou firewalld)
- [Demander aux Veldra connectés quand personne n'est trouvé](https://github.com/Veldra-opensource/veldra-mesh/issues/173) (prochaine version) : après 2 minutes sans aucun pair, un téléchargement demande aux utilisateurs de Veldra connectés s'ils partagent ce fichier en ce moment ; ceux qui répondent oui (automatiquement) sont branchés comme pairs, et l'encadré « Veuillez patienter » le dit. Réponse oui/non pour ce seul fichier, jamais de liste, quotas contre l'abus
- Serveur Docker, NAS et Linux (prochaine version) : **mises à jour du serveur indépendantes de l'application** (versions `serveur-vX.Y.Z` signées, installées toutes seules la nuit, retour automatique à la version précédente si la nouvelle ne démarre pas) **mode petit NAS** (mémoire, processeur, torrents actifs et connexions limités) , **sauvegarde de la clé du serveur** (fichier chiffré par le mot de passe du compte) , **alertes** (serveur hors ligne, disque presque plein, mise à jour installée ou échouée) , **installation en un clic** (Synology, QNAP, Unraid, Portainer, TrueNAS : fichier prêt avec le jeton, serveur retrouvé tout seul sur le réseau local) et **page web du serveur** (la même interface que l'application, avec le même compte, mot de passe jamais envoyé, allumée depuis l'application : par Internet en HTTPS, sur le réseau local ou par un tunnel SSH), dans Réglages › Serveur
- [Notifications du système fenêtre fermée](https://github.com/Veldra-opensource/veldra-mesh/issues/164) (prochaine version) : une nouvelle notification de l'Accueil (épisode, demande disponible, téléchargement terminé…) s'affiche aussi en bulle sous Windows ou en notification du bureau sous Linux quand la fenêtre est fermée ; un clic ouvre Veldra Mesh dessus ; réglage pour la couper dans Réglages › Affichage
- Dix nouveautés (prochaine version) : durée de partage choisie par torrent (1, 2, 7 ou 30 jours) ; suivre un partageur (Découvrir › Chaînes suivies, avec notification à chaque nouvelle fiche) ; sous-titres dans la visionneuse (fichiers du torrent, .srt ajoutés à la main, recherche OpenSubtitles avec votre propre clé) ; reprise de lecture et marque « vu » ; liste « À voir plus tard » ; alertes par mot-clé (onglet dans Demandes) ; appli « Statistiques » sur l'Accueil ; même fichier publié plusieurs fois regroupé en une seule carte ; rangement façon Plex / Jellyfin par liens physiques, sans arrêter le partage ; interface en espagnol, allemand, italien et portugais
- [Choisir où télécharger](https://github.com/Veldra-opensource/veldra-mesh/issues/157) (prochaine version) : dans Réglages › Téléchargements, le bouton Télécharger d'une fiche envoie le torrent dans Veldra Mesh, dans votre logiciel torrent (qBittorrent, Deluge ou Transmission par leur interface web, µTorrent, BitTorrent ou un autre en ouvrant le lien magnet), sur votre seedbox, ou demande à chaque fois ; une flèche à côté du bouton permet de choisir un autre endroit pour un seul torrent
- [Publier depuis la seedbox](https://github.com/Veldra-opensource/veldra-mesh/issues/146) (prochaine version) : dans Mes partages › Seedbox, « Publier dans le catalogue » (ou « Tout publier ») crée la fiche signée d'un torrent terminé de votre seedbox (qBittorrent, Transmission, Deluge, rTorrent) ; c'est la seedbox qui partage, rien n'est téléchargé sur le PC, et les torrents privés sont refusés
- [Port ouvert par le VPN suivi automatiquement](https://github.com/Veldra-opensource/veldra-mesh/issues/147) (prochaine version) : avec Proton VPN (« Redirection de port ») ou un autre VPN qui parle NAT-PMP, Veldra Mesh demande le port, le renouvelle toutes les 45 secondes et, quand il change à une reconnexion, le moteur torrent l'écoute et l'annonce aussitôt ; port, adresse publique et état dans Réglages › VPN
- [Réputation des partageurs](https://github.com/Veldra-opensource/veldra-mesh/issues/29) (prochaine version) : chaque partageur reçoit une note calculée sur votre PC à partir des avis signés (les vôtres et ceux des partageurs de confiance comptent plus) ; badge « Douteux » ou « Piège signalé » sur les cartes, réputation détaillée sur la fiche, fiches des partageurs mal notés rangées en bas, et Réglages › Catalogue pour cacher ceux signalés comme pièges (par défaut) ou aussi les douteux
- [Intégrations par les plugins](https://github.com/Veldra-opensource/veldra-mesh/issues/63) (prochaine version) : événements « catalogue modifié » et « téléchargement terminé », permission « Partages » en lecture, guide [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md) et trois plugins d'exemple dans [docs/exemples-plugins](docs/exemples-plugins)
- [« Service occupé » à l'ouverture d'une fiche](https://github.com/Veldra-opensource/veldra-mesh/issues/123) : corrigé dans la 0.3.8, le comptage des fiches ne bloque plus leur ouverture
- [Version 0.3.9](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.9) : Réglages › Serveur en trois onglets (Linux, Docker, NAS), et wiki du relais centré sur Docker
- [Version 0.3.8](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.8) : correctif, « Ajouter un partage » s'ouvre de nouveau sous Linux
- [Version 0.3.7](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.7) : rescanner toute la base, Wiki dans Communauté, filtre « Mes fiches / Les autres », bouton « Vérifier » les sources, Torznab du relais serveur pour brancher son propre Prowlarr ([#106](https://github.com/Veldra-opensource/veldra-mesh/issues/106)), partage d'un dossier élément par élément ([#124](https://github.com/Veldra-opensource/veldra-mesh/issues/124)), nouveaux messages affichés sans défiler, et une série de correctifs
- [Notes, avis et salon par fiche](https://github.com/Veldra-opensource/veldra-mesh/issues/16) : 1 à 5 étoiles et un avis signé par torrent (qualité, version, sous-titres), échangés de Veldra en Veldra avec la moyenne sur les cartes du catalogue, et une petite discussion propre à chaque fiche
- [Version 0.3.6](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.6) : le service reste réactif même très chargé (plus de « service occupé » ni de plantage « trop de fichiers ouverts »), vignettes du catalogue chargées à part, et nouvelle version cherchée sur GitHub toutes les 10 minutes (carte « Rechercher une mise à jour »)
- [Ajouter ses propres trackers](https://github.com/Veldra-opensource/veldra-mesh/issues/62) à un torrent en partage ou en téléchargement, à la main : ils restent sur votre PC, le torrent publié et la fiche ne changent pas, et « Vérifier » montre ce que chaque tracker connaît
- [API Torznab locale](https://github.com/Veldra-opensource/veldra-mesh/issues/61) : Prowlarr, Sonarr et Radarr cherchent dans votre catalogue comme dans un indexeur, avec une clé propre (Réglages › Torznab), sur ce PC ou, si vous l'ouvrez, depuis votre réseau local
- [Correctif VPN de la 0.3.5](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.5) : le nœud DHT de Veldra, Iroh et les appels web sont eux aussi liés à la carte du VPN (Linux et macOS), même avec un VPN qui ne prend pas toute la connexion
- [Fiche « tableau de bord » et NFO des partages](https://github.com/Veldra-opensource/veldra-mesh/pull/92) : tout sur une page en trois colonnes (actions, présentation et NFO, santé du torrent et partageur) ; le .nfo d'un partage est publié avec sa fiche
- Lettres reçues marquées comme lues à l'ouverture, pastille des notifications non lues dans la barre latérale, « Je l'ai › Choisir » qui répond au clic, connexions SSH au serveur relais sans attente de plusieurs minutes
- [Bloquer quelqu'un dans le chat et les messages privés](https://github.com/Veldra-opensource/veldra-mesh/issues/102) : un clic sur un pseudo du chat ouvre sa carte (écrire en privé, répondre, bloquer) ; dans les messages privés, le menu « ⋯ » permet de bloquer, débloquer, copier sa clé ou effacer la conversation de ce PC. Ses messages privés arrivés après le blocage sont refusés, sans qu'il le sache
- [Correctifs de sécurité de la 0.3.4](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.4), signalés par aritmp : le moteur torrent est lié à la carte du VPN sous Linux, macOS et Windows ([avis](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/GHSA-8hww-hwmq-86j9)) ; route des messages privés non détournable et relève prouvée ([avis](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/GHSA-p3vw-f469-p2v4), correctif partiel) ; `.torrent` d'un lien magnet téléchargé seulement depuis une adresse publique et vérifié ([avis](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/GHSA-98wv-8xjh-56h6)) ; jeton de l'API locale envoyé seulement au vrai service ([avis](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/GHSA-h963-68w2-4688)) ; annonces du réseau local bornées ([avis](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/GHSA-8hm5-85cv-5hmq))
- [Planning de vitesse par heure](https://github.com/Veldra-opensource/veldra-mesh/issues/18) : une grille de 7 jours × 24 heures dans Réglages › Téléchargements, pour limiter l'envoi et la réception à certaines heures (pleine vitesse la nuit, limitée en journée…), sans redémarrer les téléchargements
- [Torrents d'Archive.org qui ne restent plus à 0 %](https://github.com/Veldra-opensource/veldra-mesh/issues/82) : quand personne ne les partage, les morceaux arrivent directement des serveurs d'Archive.org (sources web du .torrent), chacun vérifié avant d'être écrit, puis le fichier se partage en pair à pair
- [Version NAS (Docker)](https://github.com/Veldra-opensource/veldra-mesh/issues/10) : image Docker amd64/arm64 pour Synology, QNAP ou serveur maison, pilotée depuis Réglages › Serveur en connexion directe (réseau local seulement, demandes signées avec le jeton du conteneur), avec les dossiers du NAS à partager (voir [docs/DOCKER.md](docs/DOCKER.md))
- [Répondre à une demande avec un partage existant](https://github.com/Veldra-opensource/veldra-mesh/issues/75) : « Je l'ai » propose vos partages, les plus ressemblants d'abord ; celui choisi est relié à l'œuvre demandée et le demandeur est prévenu
- [Un torrent par sous-dossier pour les gros dossiers](https://github.com/Veldra-opensource/veldra-mesh/issues/76) : l'option « Bibliothèque » de Mes partages fait de chaque sous-dossier son propre torrent, avec sa propre fiche
- [Les dernières fiches reçues en tête du catalogue](https://github.com/Veldra-opensource/veldra-mesh/issues/84) : « Ajouts récents » suit la date d'arrivée sur ce PC, et plus seulement la date de publication
- [Coller un port sous Linux ne fait plus planter l'appli](https://github.com/Veldra-opensource/veldra-mesh/issues/77) : champs de port en texte dans Réglages › Réseau et Serveur, collage avec espaces ou « hôte:port » accepté, port invalide signalé au lieu d'être enregistré
- [Connexion Iroh affichée](https://github.com/Veldra-opensource/veldra-mesh/issues/73) : « Iroh : en direct » ou « via relais » au lieu de « Joignable », qui devient « Ports ouverts » (torrents, relais)
- [Supprimer un partage](https://github.com/Veldra-opensource/veldra-mesh/issues/72) depuis Mes partages, même en erreur : il n'est plus partagé, sa fiche est retirée, et les fichiers restent sur le disque
- [Version macOS](https://github.com/Veldra-opensource/veldra-mesh/issues/39) : .dmg Apple Silicon et Intel, compilés et signés sur GitHub, mises à jour comprises (depuis la 0.3.3)
- [Messages privés des anciennes versions plus perdus](https://github.com/Veldra-opensource/veldra-mesh/issues/70) : un message refusé reste chez l'expéditeur, qui réessaie au lieu de le croire livré
- [Corrections après le test de la 0.3.2 sous Windows](https://github.com/Veldra-opensource/veldra-mesh/issues/64) : version et licence dans À propos, libellés écrasés, instruction de pare-feu propre à chaque système, diagnostic de téléchargement, chiffres du maillage, une seule fenêtre au lancement
- [Réseau social sur Iroh](https://github.com/Veldra-opensource/veldra-mesh/issues/4) : voir et joindre les pairs derrière un CGNAT (4G/5G), sans serveur externe obligatoire
- [Ce qu'un observateur peut voir](https://github.com/Veldra-opensource/veldra-mesh/issues/20) : rendez-vous DHT et drapeau « privé » expliqués plus haut
- [Plus de fenêtres de console qui clignotent](https://github.com/Veldra-opensource/veldra-mesh/issues/30) sous Windows
- [Mises à jour visibles depuis la 0.3.0](https://github.com/Veldra-opensource/veldra-mesh/issues/31) : la casse de « Veldra-opensource » ne bloque plus rien, corrigé dans la 0.3.1
- [Mises à jour signées sur GitHub](https://github.com/Veldra-opensource/veldra-mesh/issues/5) après validation manuelle, pair à pair en secours
- [Refus des torrents privés](https://github.com/Veldra-opensource/veldra-mesh/issues/6) au lieu de retirer leur drapeau « privé »
- [Quotas et preuve de travail plus forte](https://github.com/Veldra-opensource/veldra-mesh/issues/7) pour le courrier stocké
- [UPnP désactivé par défaut](https://github.com/Veldra-opensource/veldra-mesh/issues/8)
- [Bouton « Générer un .torrent »](https://github.com/Veldra-opensource/veldra-mesh/issues/9) sur la fiche
- [Démarrage qui ne se fige plus](https://github.com/Veldra-opensource/veldra-mesh/issues/32) quand le fichier .torrent d'un téléchargement a disparu
- [Preuve de travail pour les messages privés](https://github.com/Veldra-opensource/veldra-mesh/issues/38) déposés chez un autre Veldra
- [Mises à jour des plugins contrôlées](https://github.com/Veldra-opensource/veldra-mesh/issues/37) : manuelles par défaut, jamais automatiques pour un plugin qui lit vos données et parle à internet, et liste de retrait signée
- [Quota de fiches par clé](https://github.com/Veldra-opensource/veldra-mesh/issues/24) : une clé ne peut plus inonder le catalogue de tout le monde, et publier beaucoup demande une preuve de travail
- [Seedbox qBittorrent 5](https://github.com/Veldra-opensource/veldra-mesh/issues/53) : connexion aux qBittorrent récents, et messages d'erreur qui disent la vraie cause (HTTPS, certificat, port, IP bannie)
- [Seedbox rTorrent / ruTorrent](https://github.com/Veldra-opensource/veldra-mesh/issues/57) : collez l'adresse de ruTorrent (ou le point /RPC2 de rTorrent) et suivez torrents, débits, ratio et place libre comme avec qBittorrent
- [Masquer tout ce qui vient d'un partageur](https://github.com/Veldra-opensource/veldra-mesh/issues/23) dans le catalogue (spam, fichiers piégés)
- [Recherche chez les autres Veldra](https://github.com/Veldra-opensource/veldra-mesh/issues/15) : quand votre recherche trouve peu de fiches, une vingtaine de Veldra connectés sont interrogés
- [Santé partagée des torrents](https://github.com/Veldra-opensource/veldra-mesh/issues/17) : les Veldra se partagent leurs relevés du DHT, et les fiches dont le torrent est mort sont cachées jusqu'à ce qu'il revive
- [Mot de réseau facultatif](https://github.com/Veldra-opensource/veldra-mesh/issues/33) : un rendez-vous DHT (et relais Iroh) que seuls ceux qui connaissent le mot peuvent calculer
- [Alerte quand un torrent contient un programme](https://github.com/Veldra-opensource/veldra-mesh/issues/25) (Windows, Linux, macOS, Android) alors que la fiche annonce un film, une série ou un album : alerte rouge, pause automatique, et « Vérifier les fichiers » avant de télécharger

Les idées à l'étude sont dans la colonne **Idées** du tableau. Votre avis compte, commentez les issues.

## État du projet

Veldra Mesh est **en développement actif**. Il fonctionne au quotidien, mais attendez-vous à des bugs et à des changements entre deux versions. **Nous cherchons des testeurs**, sous Windows comme sous Linux, en particulier :

- derrière une box 4G/5G ou un CGNAT ;
- sur Windows 32 bits ou ARM64 ;
- sur des distributions Linux variées.

## Tester et contribuer

- **Tester** : installez la dernière version et racontez-nous ce qui marche ou non dans une [issue](https://github.com/Veldra-opensource/veldra-mesh/issues/new). Précisez votre système, la version de Veldra Mesh et ce que vous faisiez.
- **Donner votre avis** : commentez les issues de la [feuille de route](https://github.com/users/Veldra-opensource/projects/1).
- **Écrire du code** : les pull requests sont les bienvenues. Pour un changement important, ouvrez d'abord une issue pour en discuter. Le dépôt suit quelques règles :
  - aucun secret, aucune adresse IP, aucun compte personnel dans le code ni dans l'historique ;
  - pas de CSS ni de JavaScript en ligne dans l'interface (la CSP de la fenêtre l'interdit) ;
  - `cargo test --workspace` doit passer.
- **Traduire** : l'interface existe en français, anglais, espagnol, allemand, italien et portugais (`app/ui/js/locales/`). Les corrections et les autres langues sont bienvenues.

### Compiler depuis les sources

Prérequis : Rust stable (1.80 ou plus). Sous Windows, WebView2 et les outils de build C++ de Visual Studio. Sous Debian/Ubuntu :

```sh
sudo apt install libwebkit2gtk-4.1-dev libssl-dev librsvg2-dev build-essential
```

```sh
cargo test --workspace      # tests
cargo build --workspace     # construit l'application (veldra) et le service (veldrad)
./target/debug/veldra       # lance l'application, qui démarre le service
```

L'interface s'ouvre aussi dans un navigateur, avec un faux service en mémoire : `cd app/ui && python3 -m http.server 8765`, puis `http://localhost:8765`.

### Organisation du code

| Dossier | Rôle |
| --- | --- |
| `crates/veldra-core` | Cœur sans interface : identité, chiffrement, fiches, règles. |
| `service` | Service d'arrière-plan `veldrad` : DHT, moteur torrent, catalogue, messagerie, API locale. |
| `app/src-tauri` | Application Tauri 2. |
| `app/ui` | Interface HTML/CSS/JS, sans framework. |
| `outils/docker` | Lanceur de l'image Docker (NAS), voir le `Dockerfile` à la racine. |
| `docs` | [Fonctionnement détaillé](docs/FONCTIONNEMENT.md), [mises à jour](docs/MISES-A-JOUR.md), [relais serveur](docs/RELAIS.md), [NAS Docker](docs/DOCKER.md), [Boutique](docs/BOUTIQUE.md), [plugins](docs/PLUGINS.md). |

## Contributeurs

Merci à celles et ceux qui ont participé au code :

- **Geoffrey Vogel** ([@GeoffreyVogel1](https://github.com/GeoffreyVogel1)) : mot de réseau facultatif pour le rendez-vous DHT (#33).
- **aritmp** ([@aritmp](https://github.com/aritmp)) : messages privés des anciennes versions qui ne se perdent plus (#70), fiches datées dans le futur refusées (#36), actions GitHub épinglées par empreinte (#35), cinq failles signalées et corrigées dans la 0.3.4 (VPN, messages privés, liens magnet, API locale, réseau local).

## Licence

Veldra Mesh est un logiciel libre sous licence **GNU GPL version 3**. Voir [LICENSE](LICENSE).
