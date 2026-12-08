# Veldra Mesh sur un NAS ou un serveur maison (Docker)

*[English version below](#english).*

L'image Docker fait tourner le service `veldrad` seul, sans fenêtre, sur un NAS
(Synology, QNAP…) ou n'importe quelle machine avec Docker. Il reste allumé
24 h/24 : il partage les dossiers du NAS que vous choisissez, garde et ressert
les fiches du réseau (comme un [relais](RELAIS.md)) et relaie les autres Veldra
quand vos PC sont éteints.

Il n'a aucune interface web. L'application de bureau s'y connecte dans
**Réglages › Serveur** (onglet **Docker** ou **NAS**), sur le réseau local, avec le jeton du
conteneur : état, place gardée pour les fiches, sources, ports, dossiers
partagés, journal, redémarrage.

- Image : `ghcr.io/veldra-opensource/veldra-mesh` (étiquettes `latest`,
  `X.Y.Z` et `X.Y`), pour **amd64** (Intel, AMD) et **arm64** (NAS et
  cartes à processeur ARM 64 bits, Raspberry Pi 4/5 avec un système
  64 bits…). Les processeurs ARM 32 bits ne sont pas pris en charge.
- Compilée sur GitHub à partir de ce dépôt (`Dockerfile`, workflow
  `.github/workflows/docker.yml`), avec le même compilateur et le même
  `Cargo.lock` que les paquets.
- Le service tourne sous un compte normal (`PUID`/`PGID`), jamais en root.

## Volumes, ports et variables

| Dans le conteneur | Rôle |
| --- | --- |
| `/donnees` | Identité du service, catalogue, réglages, jeton. **À sauvegarder.** |
| `/telechargements` | Ce que le service télécharge. |
| `/partages/<Nom>` | Un dossier du NAS à partager, monté en lecture seule (`:ro`). Autant de lignes que de dossiers. |

| Port | Rôle | Box / pare-feu |
| --- | --- | --- |
| 47812/tcp | Fiches et relais Iroh | à ouvrir |
| 47812/udp | Iroh (connexions directes) | à ouvrir |
| 47813/tcp | Torrents | à ouvrir |
| 47814/udp | DHT | à ouvrir |
| 47817/udp | Découverte d'adresse Iroh | conseillé |
| 47820/tcp | Connexion de l'application | **jamais** : réseau local seulement |

Les quatre premiers ports se changent depuis l'application (Réglages ›
Serveur › Ports) : changez alors aussi les lignes `ports:` du conteneur.

| Variable | Défaut | Rôle |
| --- | --- | --- |
| `PUID`, `PGID` | `1000` | Compte qui fait tourner le service et possède `/donnees` (commande `id` sur le NAS). |
| `UMASK` | `022` | Droits des fichiers téléchargés. |
| `VELDRA_JETON` | (créé) | Jeton choisi soi-même, 32 caractères au moins (`openssl rand -hex 32`). Sans lui, un jeton est créé au premier lancement et gardé dans `/donnees`. |
| `VELDRA_CONNEXION_DIRECTE` | `47820` | Port de la connexion de l'application ; `0` la coupe. |

## docker compose (toutes machines)

Le fichier [`docker-compose.yml`](../docker-compose.yml) du dépôt sert de
modèle. Dans un dossier vide :

```sh
curl -LO https://raw.githubusercontent.com/Veldra-opensource/veldra-mesh/main/docker-compose.yml
# Adaptez PUID/PGID et ajoutez vos dossiers sous « volumes: », par exemple
#   - /srv/films:/partages/Films:ro
docker compose up -d
docker compose logs -f            # le jeton s'affiche au premier lancement
docker compose exec veldra-mesh veldrad jeton
```

Sans compose :

```sh
docker run -d --name veldra-mesh --restart unless-stopped \
  -e PUID=1000 -e PGID=1000 \
  -v "$PWD/donnees:/donnees" -v "$PWD/telechargements:/telechargements" \
  -v /srv/films:/partages/Films:ro \
  -p 47812:47812/tcp -p 47812:47812/udp -p 47813:47813/tcp \
  -p 47814:47814/udp -p 47817:47817/udp -p 47820:47820/tcp \
  ghcr.io/veldra-opensource/veldra-mesh:latest
```

**Réseau de l'hôte.** Pour un service pair à pair, `network_mode: host` (ou
`--network host`) est souvent le plus simple : pas de traduction d'adresse,
découverte des Veldra du réseau local et ouverture automatique des ports par
la box (UPnP, à activer dans l'application) possibles. Retirez alors les
lignes `ports:`.

## Synology (DSM 7.2 et plus récent)

1. **Centre de paquets** : installez **Container Manager**.
2. **File Station** : créez `docker/veldra-mesh` (dans le volume partagé
   `docker`), avec dedans les dossiers `donnees` et `telechargements`.
3. **PUID/PGID** : le plus simple est l'identifiant de votre compte DSM.
   Activez SSH (Panneau de configuration › Terminal), connectez-vous et tapez
   `id` : par exemple `uid=1026(…) gid=100(users)` donne `PUID=1026`,
   `PGID=100`. Ce compte doit pouvoir lire les dossiers à partager et écrire
   dans `telechargements`.
4. **Container Manager › Projet › Créer** : nom `veldra-mesh`, chemin
   `/docker/veldra-mesh`, source « Créer docker-compose.yml », et collez le
   modèle en adaptant :

   ```yaml
       environment:
         PUID: "1026"
         PGID: "100"
       volumes:
         - /volume1/docker/veldra-mesh/donnees:/donnees
         - /volume1/docker/veldra-mesh/telechargements:/telechargements
         - /volume1/video:/partages/Videos:ro
         - /volume1/music:/partages/Musique:ro
   ```

   Pas besoin du portail web proposé à la fin : passez cette étape.
5. **Jeton** : Container Manager › Conteneur › `veldra-mesh` › **Journal**
   (ligne « nouveau jeton créé ») ; ou en SSH :
   `sudo docker exec veldra-mesh veldrad jeton`.
6. **Pare-feu de DSM** (s'il est activé) : autorisez les ports du tableau
   ci-dessus. Sur la box, redirigez 47812 (TCP et UDP), 47813/tcp et
   47814/udp vers le NAS. **Jamais 47820.**
7. **Mise à jour** : Container Manager › Projet › `veldra-mesh` › Action ›
   **Construire** (récupère la dernière image), ou en SSH
   `sudo docker compose pull && sudo docker compose up -d` dans
   `/volume1/docker/veldra-mesh`.

## QNAP (QTS ou QuTS hero)

1. **App Center** : installez **Container Station** (version 3 ou plus récente).
2. **File Station** : créez `Container/veldra-mesh/donnees` et
   `Container/veldra-mesh/telechargements`.
3. **PUID/PGID** : en SSH, `id <votre compte>` (souvent `PGID=100`,
   groupe « everyone »).
4. **Container Station › Applications › Créer** : nom `veldra-mesh`, collez
   le modèle en adaptant les chemins :

   ```yaml
       volumes:
         - /share/Container/veldra-mesh/donnees:/donnees
         - /share/Container/veldra-mesh/telechargements:/telechargements
         - /share/Multimedia/Films:/partages/Films:ro
   ```

5. **Jeton** : Container Station › Conteneurs › `veldra-mesh` › **Journaux**,
   ou en SSH `docker exec veldra-mesh veldrad jeton`.
6. Ports de la box et mise à jour : comme pour Synology (Container Station ›
   Applications › `veldra-mesh` › **Recréer**, ou `docker compose pull`).

## Relier l'application

1. Réglages › **Serveur** : onglet **Docker** ou **NAS** (il écrit aussi le `docker-compose.yml` pour vous).
2. Adresse : l'adresse **locale** du NAS (celle de son interface web, sans
   `http://` ni port), ou son adresse Tailscale (`100.x.y.z`) pour le
   piloter à distance par Tailscale. Port : `47820`.
3. Collez le jeton, puis **Enregistrer et se connecter**.

La page montre alors l'état du service (version, pairs, nœuds DHT, fiches
gardées, disque) et ses réglages. Sous **Dossiers partagés du NAS** : chaque
dossier monté sous `/partages`, avec sa catégorie ; cochez ceux à partager
puis **Appliquer au relais** (le service redémarre de lui-même). Le journal
du service se lit en bas de la page.

Le conteneur se met à jour en changeant d'image (voir ci-dessus) : il ne se
remplace pas tout seul, et « Démarrer », « Arrêter », « Mettre à jour » et
« Désinstaller » ne sont pas proposés pour lui.

## Sécurité de la connexion directe

- Elle ne répond qu'aux adresses du réseau local : privées (`10.0.0.0/8`,
  `172.16.0.0/12`, `192.168.0.0/16`), `100.64.0.0/10` (Tailscale, CGNAT),
  boucle locale et IPv6 locales `fc00::/7`. Toute autre adresse est
  refusée. L'application, de son côté, refuse de contacter une adresse
  d'Internet.
- Sans jeton, rien n'est accepté. Le jeton ne passe jamais sur le réseau :
  chaque demande est signée avec lui (HMAC-SHA256), datée (5 minutes de
  tolérance) et à usage unique ; les réponses du conteneur sont signées de
  même et l'application rejette les autres. Côté PC, le jeton est rangé dans
  le trousseau du système.
- Le contenu (état, réglages) n'est pas chiffré : il ne contient ni mot de
  passe ni clé. Ne publiez **jamais** le port 47820 dans la box : avec le
  réseau en pont de Docker, certaines configurations font apparaître toutes
  les connexions comme venant de l'adresse interne de Docker, et seul le
  jeton protège alors l'accès. Pour le limiter à une carte réseau du NAS :
  `"<adresse locale du NAS>:47820:47820/tcp"`.
- Pour changer de jeton : supprimez `donnees/org.veldra.app/jeton-direct`
  (ou changez `VELDRA_JETON`) et redémarrez le conteneur.

## Bon à savoir

- **Sauvegarde** : le dossier `donnees` suffit (identité du service et
  catalogue). Arrêtez le conteneur avant de le copier.
- **Droits** : au démarrage, le conteneur donne `/donnees` au compte
  `PUID:PGID`, et `/telechargements` seulement s'il est vide. Un dossier
  du NAS déjà rempli n'est jamais modifié : choisissez alors `PUID`/`PGID`
  selon son propriétaire.
- **Veille des disques** (Réglages › Serveur, tout relais) : le relais
  regroupe son travail sur le disque en une séance de quelques minutes
  toutes les 1, 2, 3, 4, 6, 12 ou 24 h (et au démarrage). Entre deux, il
  n'écrit plus rien : relevé des fiches des pairs, sources, TMDB, courrier
  relayé (refusé, l'expéditeur réessaie), mises à jour, journal du
  catalogue et table du DHT attendent la séance suivante. Le DHT, les
  recherches et le Maillage continuent depuis la mémoire. Un téléchargement
  d'un fichier partagé réveille forcément le disque : décochez « Continuer à
  partager entre deux séances » pour mettre les torrents en pause pendant
  le repos. Activez aussi la mise en veille des disques dans le NAS.
- **Santé** : le conteneur se déclare `healthy` quand le service répond
  (`veldrad status`).
- **Compiler l'image soi-même** : `docker build -t veldra-mesh .` à la racine
  du dépôt (ajoutez `--build-arg VELDRA_SOURCE_BUILD=$(git log -1 --format=%ct)
  --build-arg VELDRA_SOURCE_COMMIT=$(git rev-parse --short=12 HEAD)` pour
  un numéro de version exact).
- Essai réel de la connexion directe contre un conteneur lancé :
  `VELDRA_TEST_DIRECT=127.0.0.1:47820 VELDRA_TEST_JETON=… cargo test -p veldrad -- --ignored vrai_conteneur --nocapture`.

---

## English

The Docker image runs the `veldrad` service on its own, without a window, on a
NAS (Synology, QNAP…) or any machine with Docker, so that you can share
around the clock without a PC switched on. It shares the NAS folders you
pick, keeps and serves the network's listings (like a [relay](RELAIS.md)) and
relays other Veldra peers while your PCs are off.

- Image: `ghcr.io/veldra-opensource/veldra-mesh` (`latest`, `X.Y.Z`, `X.Y`),
  for **amd64** and **arm64**. Built on GitHub from this repository with the
  same compiler and `Cargo.lock` as the packages. The service never runs as
  root (`PUID`/`PGID`).
- Disk sleep (Settings › Server, any relay): the relay groups its disk work
  into a session of a few minutes every 1, 2, 3, 4, 6, 12 or 24 h; in
  between it writes nothing and keeps answering from memory. A download of a
  shared file always wakes the disk: untick "Keep sharing between sessions"
  to pause torrents while resting.
- Volumes: `/donnees` (identity, catalogue, settings, token: back it up),
  `/telechargements` (downloads), `/partages/<Name>` (each NAS folder to
  share, mounted read-only).
- Ports: 47812/tcp+udp, 47813/tcp, 47814/udp and 47817/udp are the
  peer-to-peer ports (forward them on your router). **47820/tcp is the app's
  connection: local network only, never forward it.**
- Start with the [`docker-compose.yml`](../docker-compose.yml) template:
  set `PUID`/`PGID` (`id` on the NAS), add your folders, then
  `docker compose up -d`. On Synology use Container Manager › Project ›
  Create; on QNAP, Container Station › Applications › Create, and paste the
  template with your paths (`/volume1/…`, `/share/…`).
- Token: shown in the container log on first start, or
  `docker exec veldra-mesh veldrad jeton`. You may set your own with
  `VELDRA_JETON` (32+ characters).
- In the app: **Settings › Server** (**Docker** or **NAS** tab), enter the NAS's local
  address (or its Tailscale `100.x` address), port 47820 and the token. You
  then see the service's state, change its settings, tick the NAS folders to
  share and read its log.
- Security: the direct connection only answers private, `100.64.0.0/10`,
  loopback and `fc00::/7` addresses, and the app refuses to contact any
  other address. The token never travels: every request is signed with it
  (HMAC-SHA256), timestamped and single-use, and responses are signed too.
- Updates: pull the new image (`docker compose pull && docker compose up -d`,
  or Container Manager / Container Station). The container does not replace
  itself.
