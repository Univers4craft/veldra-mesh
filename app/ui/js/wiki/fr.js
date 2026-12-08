/**
 * Articles du wiki, en français. Format des blocs : voir js/wiki.js.
 * Pour ajouter un guide : un nouvel objet dans la liste (et sa version
 * anglaise dans en.js, avec le même `id`).
 */
export const articles = [
    {
        id: 'torznab',
        icon: 'search',
        title: "Brancher Prowlarr, Sonarr et Radarr (Torznab)",
        summary: "Faire chercher Prowlarr dans votre catalogue Veldra Mesh, comme dans un indexeur.",
        blocks: [
            { p: "**Prowlarr** gère les « indexeurs » (les sites où chercher des torrents) pour **Sonarr** (séries) et **Radarr** (films). Veldra Mesh peut se présenter à lui comme un indexeur au format **Torznab** : Prowlarr cherche alors dans votre catalogue Veldra Mesh." },
            { p: "Tout reste chez vous : Prowlarr interroge le catalogue de **votre PC**, rien ne part sur Internet. La clé ne donne accès qu'à la recherche, jamais au reste de Veldra Mesh." },
            { go: "Ouvrir Réglages › Torznab", view: 'reglages', page: 's-torznab' },

            { h: "Ce qu'il vous faut" },
            { list: [
                "Veldra Mesh allumé sur ce PC.",
                "Prowlarr installé (sur ce PC, ou sur un NAS ou un autre appareil de la maison).",
                "Dans **Réglages › Torznab**, trois informations : l'**adresse** (comme `http://192.168.1.20:47811/torznab`, l'adresse locale de votre PC), le **chemin de l'API** (`/api`) et la **clé d'API**. Les boutons **Copier** les mettent dans le presse-papiers.",
            ] },

            { h: "Cas 1 : Prowlarr est installé sur ce PC" },
            { steps: [
                "Ouvrez Prowlarr dans votre navigateur (souvent `http://localhost:9696`).",
                "Allez dans **Indexers**, puis cliquez sur **Add Indexer**.",
                "Dans la recherche, tapez `Torznab` et choisissez **Generic Torznab**.",
                "**Name** : écrivez `Veldra Mesh`.",
                "**URL** : collez l'adresse copiée dans Réglages › Torznab, comme `http://192.168.1.20:47811/torznab` (`http://127.0.0.1:47811/torznab` marche aussi quand Prowlarr est installé directement sur ce PC, hors Docker).",
                "**API Path** : laissez ou écrivez `/api`.",
                "**API Key** : collez la clé copiée dans Réglages › Torznab.",
                "Cliquez sur **Test** : une coche verte doit apparaître. Puis cliquez sur **Save**.",
            ] },

            { h: "Cas 2 : Prowlarr est sur un NAS, un autre PC ou dans Docker" },
            { p: "L'adresse `127.0.0.1` désigne toujours la machine (ou le conteneur) de Prowlarr lui-même : ailleurs que sur ce PC, il faut l'adresse locale du PC, comme `192.168.1.20`." },
            { steps: [
                "Dans **Réglages › Torznab**, vérifiez que **Ouvrir au réseau local** est activé (c'est le réglage par défaut).",
                "L'**Adresse (URL)** affichée est alors celle du PC sur votre réseau, comme `http://192.168.1.20:47811/torznab`. Mettez-la dans le champ **URL** de Prowlarr (le chemin reste `/api`, la clé ne change pas).",
                "Si Windows (ou le pare-feu du PC) demande d'autoriser Veldra Mesh, acceptez pour le **réseau privé** : le port utilisé est 47811. Sous Linux, **Réglages › Réseau › Autoriser dans le pare-feu** l'ouvre au réseau local seulement.",
            ] },
            { tip: "Prowlarr dans Docker sur ce même PC ? Pour lui, `127.0.0.1` désigne le conteneur, pas votre PC : utilisez aussi l'adresse locale du PC (`192.168.…`) affichée dans les Réglages." },
            { warn: "N'ouvrez jamais le port 47811 dans votre box. Veldra Mesh refuse de toute façon les adresses d'Internet : seules celles du réseau local (box, Docker, Tailscale) peuvent faire une recherche, avec la clé. Le reste de Veldra Mesh ne répond qu'à ce PC." },

            { h: "Faire profiter Sonarr et Radarr" },
            { p: "Inutile d'ajouter Veldra Mesh dans Sonarr et Radarr à la main : Prowlarr leur transmet ses indexeurs." },
            { steps: [
                "Dans Sonarr (ou Radarr), ouvrez **Settings › General** et copiez l'**API Key**.",
                "Dans Prowlarr, ouvrez **Settings › Apps**, cliquez sur **+**, puis sur **Sonarr** (ou **Radarr**).",
                "**Prowlarr Server** : `http://localhost:9696` ; **Sonarr Server** : `http://localhost:8989` (Radarr : `http://localhost:7878`) ; collez l'API Key ; **Sync Level** : **Full Sync**.",
                "Cliquez sur **Test** puis **Save**. Quelques secondes plus tard, Veldra Mesh apparaît dans les indexeurs de Sonarr ou Radarr.",
            ] },
            { p: "Sonarr et Radarr envoient ensuite ce qu'ils choisissent à **leur** logiciel de téléchargement (qBittorrent, Transmission…), comme avec n'importe quel indexeur." },

            { h: "Ce que Prowlarr trouve" },
            { list: [
                "Les fiches du catalogue de ce PC, avec leur nom de torrent, leur taille, leur date, leur catégorie et leur lien magnet.",
                "Les mêmes règles que dans le catalogue : partageurs masqués, contenu X (s'il est masqué) et torrents morts n'apparaissent pas.",
                "Quand votre catalogue trouve peu de résultats (moins de 5), la question est aussi posée aux autres Veldra Mesh, si l'échange avec les pairs est activé.",
                "Les recherches par identifiant TMDB marchent. Une recherche uniquement par identifiant IMDb ou TVDB ne renvoie rien (les fiches ne connaissent que TMDB).",
            ] },

            { h: "Ça ne marche pas ?" },
            { list: [
                "**Le Test échoue** : vérifiez que Veldra Mesh est allumé, et que l'URL et la clé ont été collées sans espace en trop.",
                "**Unauthorized / clé refusée** : la clé a peut-être été changée (bouton **Changer la clé**). Recopiez la nouvelle dans Prowlarr.",
                "**Prowlarr sur le NAS n'arrive pas à se connecter** : **Ouvrir au réseau local** est-il activé ? Le pare-feu du PC autorise-t-il le port 47811 ? L'URL est-elle bien l'adresse locale du PC (pas `127.0.0.1` ni `localhost`) ?",
                "**Peu de résultats** : le catalogue de votre PC ne contient que les fiches déjà reçues du réseau. Laissez Veldra Mesh allumé, il en reçoit de nouvelles en continu.",
            ] },
        ],
    },
    {
        id: 'serveur',
        icon: 'server',
        title: "Installer un relais avec Docker (serveur, NAS ou PC Linux)",
        summary: "Garder vos partages et les fiches du réseau en ligne 24 h/24, même PC éteint : un conteneur Docker suffit.",
        blocks: [
            { p: "Un **relais** est Veldra Mesh sans fenêtre, installé sur une machine qui reste allumée : un serveur loué (VPS), un vieux PC sous Linux ou un NAS. Il garde les fiches du réseau et les ressert aux nouveaux venus quand les PC sont éteints. Il peut aussi partager vos dossiers en permanence." },
            { p: "Le plus simple est de le lancer avec **Docker** : une image toute prête, `ghcr.io/veldra-opensource/veldra-mesh` (amd64 et arm64), un fichier `docker-compose.yml` et une commande. Le relais n'a **aucune page web** : il se pilote uniquement depuis l'application, dans **Réglages › Serveur**." },
            { go: "Ouvrir Réglages › Serveur", view: 'reglages', page: 's-serveur' },
            { table: [
                ["Votre machine", "Onglet à choisir dans Réglages › Serveur"],
                ["Toute machine avec Docker (serveur, PC Linux, Raspberry Pi 64 bits…)", "**Docker**"],
                ["NAS Synology ou QNAP", "**NAS**"],
                ["Serveur Debian ou Ubuntu sans Docker, joint par SSH", "**Linux (Debian, Ubuntu…)**"],
            ] },

            { h: "Avec Docker (conseillé)" },
            { p: "Dans **Réglages › Serveur**, onglet **Docker**, indiquez `PUID` et `PGID` (les numéros de votre compte, commande `id`) et, si vous voulez, les dossiers à partager : le fichier `docker-compose.yml` se remplit tout seul, prêt à copier. Sinon, le modèle du projet :" },
            { code: "curl -LO https://raw.githubusercontent.com/Veldra-opensource/veldra-mesh/main/docker-compose.yml\ndocker compose up -d\ndocker compose exec veldra-mesh veldrad jeton", copy: true },
            { steps: [
                "Sur la machine, dans un dossier vide, enregistrez le fichier sous le nom `docker-compose.yml` (pour le modèle, mettez vos `PUID` et `PGID`, et ajoutez sous `volumes:` les dossiers à partager, par exemple `- /srv/films:/partages/Films:ro`).",
                "Lancez `docker compose up -d`.",
                "`docker compose exec veldra-mesh veldrad jeton` affiche le **jeton du conteneur** (il apparaît aussi dans son journal au premier lancement). Copiez-le.",
                "Dans **Réglages › Serveur**, onglet **Docker**, indiquez l'**adresse locale de la machine** (comme `192.168.1.30`, sans `http://`), le port `47820`, et collez le jeton.",
                "Cliquez sur **Enregistrer et se connecter**. L'état du conteneur s'affiche.",
                "Sous **Dossiers partagés du NAS**, cochez les dossiers à partager, puis cliquez sur **Appliquer au relais**.",
            ] },
            { warn: "N'ouvrez jamais le port 47820 dans votre box : il sert seulement à l'application, sur le réseau local. Dans la box ou le pare-feu, ouvrez 47812 (TCP et UDP), 47813 (TCP) et 47814 (UDP)." },
            { tip: "Sur un serveur loué, l'application ne peut pas joindre le port 47820 par Internet : reliez-la par Tailscale (adresse `100.x.y.z`), ou choisissez plutôt l'onglet **Linux**, qui passe par SSH." },
            { p: "Sans docker compose, l'onglet **Docker** donne aussi la commande `docker run` équivalente. Le conteneur se met à jour en changeant d'image : `docker compose pull` puis `docker compose up -d`." },

            { h: "Sur un NAS Synology ou QNAP" },
            { p: "Onglet **NAS** de **Réglages › Serveur** : choisissez **Synology** ou **QNAP**, les étapes et le fichier `docker-compose.yml` s'adaptent à votre NAS (chemins `/volume1/…` ou `/share/…`)." },
            { list: [
                "**Synology** (DSM 7.2 ou plus récent) : installez **Container Manager**, créez le dossier `docker/veldra-mesh` (avec `donnees` et `telechargements`), puis **Projet › Créer** et collez le fichier. Le jeton est dans **Conteneur › veldra-mesh › Journal**.",
                "**QNAP** : installez **Container Station** (version 3 ou plus récente), créez `Container/veldra-mesh/donnees` et `telechargements`, puis **Applications › Créer** et collez le fichier. Le jeton est dans **Conteneurs › veldra-mesh › Journaux**.",
                "Ensuite, comme pour Docker : adresse locale du NAS, port `47820`, jeton, **Enregistrer et se connecter**.",
            ] },
            { p: "Mise à jour : le bouton de mise à jour de Container Manager (Projet › Action › Construire) ou de Container Station (Recréer)." },

            { h: "Sans Docker, sur un serveur Debian ou Ubuntu (SSH)" },
            { p: "Il vous faut l'adresse du serveur et un compte SSH (identifiant et mot de passe, ou clé SSH). Le serveur doit utiliser systemd, ce qui est le cas de Debian et Ubuntu." },
            { steps: [
                "Dans **Réglages › Serveur**, choisissez l'onglet **Linux (Debian, Ubuntu…)**.",
                "Remplissez **Adresse IP ou nom du serveur**, **Port SSH** (souvent `22`) et **Identifiant**.",
                "**Méthode** : **Mot de passe**, ou **Clé SSH** (bouton **Choisir le fichier de la clé…**, et sa phrase de passe si elle en a une).",
                "Cliquez sur **Enregistrer et se connecter**. À la première connexion, Veldra Mesh retient la clé du serveur : si elle change un jour, il refusera de se connecter tant que vous ne l'aurez pas acceptée.",
                "Cliquez sur **Installer le relais** et attendez la fin de l'envoi. Le message **Relais installé et démarré** confirme.",
                "Ouvrez les ports affichés sous **Ports** (ligne « À ouvrir sur le serveur ») dans le pare-feu de votre hébergeur, ou dans la box si le serveur est chez vous.",
                "Cliquez sur **Actualiser** : l'état doit indiquer **En marche** et **Joignable d'Internet : Oui**.",
            ] },
            { tip: "Avec un compte normal, tout reste dans ce compte (le relais continue de tourner après la déconnexion). Avec root, Veldra Mesh crée un compte système « veldra-relais » et ouvre lui-même les ports dans ufw s'il est actif." },
            { p: "Le mot de passe et la clé SSH sont rangés dans le trousseau de votre système, jamais dans un fichier." },

            { h: "Régler et surveiller le relais" },
            { list: [
                "**Réglages du relais** : place gardée pour les fiches, débit d'envoi maximal, contenu X relayé ou non, sources (œuvres libres d'Archive.org, fiches des autres Veldra Mesh). Cliquez sur **Appliquer au relais**.",
                "**Mises à jour** : un relais SSH reçoit tout seul les mises à jour signées du réseau. Le bouton **Mettre à jour maintenant** apparaît quand ce PC a une version plus récente.",
                "**Journal du relais** : en bas de la page, pour comprendre un problème.",
                "**Désinstaller** : au choix, en gardant les fiches ou en supprimant tout. **Oublier ce serveur** retire seulement la connexion de l'application, le relais continue de tourner.",
            ] },
            { p: "Votre relais apparaît anonymement (sans adresse ni pseudo) dans le **Maillage**, sous forme de losange vert. Il peut mettre jusqu'à 25 minutes à s'y montrer." },
        ],
    },
    {
        id: 'partages',
        icon: 'folder',
        title: "Partager un dossier (Mes partages)",
        summary: "Ajouter un partage, en un ou plusieurs torrents, avec NFO et description.",
        blocks: [
            { p: "Partager, c'est choisir un dossier de votre PC. Veldra Mesh en fait un **torrent**, le partage avec son moteur intégré et publie sa **fiche** dans le catalogue des autres utilisateurs. Vos fichiers ne sont ni copiés ni modifiés : ils restent où ils sont." },
            { go: "Ouvrir Mes partages", view: 'partages' },

            { h: "Ajouter un partage" },
            { steps: [
                "Dans la barre de gauche, ouvrez **Mes partages**, puis cliquez sur **Ajouter un partage**.",
                "**Dossier** : cliquez sur **Choisir…** et sélectionnez le dossier à partager.",
                "**Titre affiché** : le nom que les autres verront. Laissé vide, c'est le nom du dossier.",
                "**Catégorie** : film, série, musique, livre, logiciel, jeu… Elle sert à ranger la fiche dans le catalogue.",
                "**Description** (facultatif) : quelques lignes pour présenter le contenu.",
                "Cliquez sur **Enregistrer**. Le partage apparaît avec l'état **Préparation du torrent…** et un pourcentage : Veldra Mesh lit les fichiers une fois. Quand il affiche **Partagé**, c'est en ligne.",
            ] },
            { tip: "Un nom de dossier clair, comme `Le Titre (2021)`, aide Veldra Mesh à reconnaître l'œuvre et à trouver toute seule son affiche et son résumé." },
            { warn: "Laissez Veldra Mesh allumé : un partage n'est disponible que quand votre PC est en marche. Pour partager 24 h/24, voyez le guide « Installer un relais avec Docker (serveur, NAS ou PC Linux) »." },

            { h: "Un dossier rempli de films ou de séries : un torrent par sous-dossier" },
            { p: "Si votre dossier contient beaucoup d'œuvres (par exemple `Films/` avec un sous-dossier par film), cochez **Un torrent par sous-dossier (bibliothèque)**. Chaque sous-dossier devient alors son propre torrent, avec sa fiche et son affiche, au lieu d'un énorme torrent unique." },
            { list: [
                "Veldra Mesh coche cette case tout seul quand il trouve plusieurs sous-dossiers. Décochez-la pour partager le tout en un seul torrent.",
                "Les sous-dossiers ajoutés plus tard sont partagés automatiquement.",
                "Le partage affiche alors **Bibliothèque** et un compteur, par exemple « 12 partagés sur 14 ».",
            ] },

            { h: "Vous avez déjà le .torrent de ce dossier" },
            { p: "Le champ **Fichier .torrent existant (facultatif)** sert quand le dossier vient d'un torrent **public** que vous avez gardé. Veldra Mesh vérifie alors seulement les fichiers au lieu de tout relire, et partage le même torrent (sans son tracker). Le .torrent d'origine n'est pas modifié." },
            { warn: "Un .torrent **privé** (venant d'un tracker privé) est refusé : les règles de ces sites interdisent de le partager ailleurs. Laissez alors le champ vide, Veldra Mesh créera un torrent public." },

            { h: "Ajouter un NFO" },
            { p: "Un **NFO** est un petit fichier texte (extension `.nfo`) qui décrit une sortie : qualité, langues, notes de l'auteur… Veldra Mesh le joint à la fiche pour que les autres le lisent avant de télécharger." },
            { steps: [
                "Placez le fichier `.nfo` **dans le dossier partagé** (ou dans un de ses sous-dossiers). Pour un fichier partagé seul, mettez-le à côté avec le même nom, par exemple `film.mkv` et `film.nfo`.",
                "Ajoutez le partage comme d'habitude : le NFO est trouvé tout seul. S'il y en a plusieurs, le plus gros est pris.",
            ] },
            { tip: "Les vieux NFO aux dessins en caractères spéciaux (encodage DOS) sont bien convertis. Un NFO de plus de 64 Ko est ignoré, et seuls les 6 000 premiers caractères sont publiés." },

            { h: "Le bouton Infos" },
            { p: "Sur chaque partage, le bouton **Infos du partage (détails, NFO)** montre tout ce que sa fiche publie : résolution, codec, audio, langues, sous-titres, durée, le résumé de l'œuvre et le NFO. C'est exactement ce que verront les autres utilisateurs." },

            { h: "Modifier ou retirer un partage" },
            { list: [
                "**Modifier le partage** : changez le titre, la catégorie ou la description ; la fiche est republiée.",
                "**Supprimer** : Veldra Mesh arrête de partager, retire le partage de la liste et sa fiche du catalogue. **Vos fichiers restent sur le disque**, rien n'est effacé.",
            ] },
            { p: "En ajoutant un partage, vous en êtes responsable : ne partagez que ce que vous avez le droit de diffuser." },
        ],
    },
];
