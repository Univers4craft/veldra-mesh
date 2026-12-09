# Veldra Mesh sur un NAS ou un serveur maison (Docker)

<div align="center">

<a href="#veldra-mesh-sur-un-nas-ou-un-serveur-maison-docker"><img src="images/vitrine/langue-fr-actif.svg" alt="Français" height="56"></a>&nbsp;&nbsp;<a href="#english"><img src="images/vitrine/langue-en.svg" alt="English version below" height="56"></a>

</div>

L'image Docker fait tourner le service `veldrad` seul, sans fenêtre, sur un NAS
(Synology, QNAP…) ou n'importe quelle machine avec Docker. Il reste allumé
24 h/24 : il partage les dossiers du NAS que vous choisissez, garde et ressert
les fiches du réseau (comme un [relais](RELAIS.md)) et relaie les autres Veldra
quand vos PC sont éteints.

Il se pilote depuis l'application de bureau (et, si vous l'allumez, depuis sa page web, avec le même compte). L'application s'y connecte dans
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
- **Mises à jour du serveur** : le serveur a ses propres versions
  (étiquettes `serveur-vX.Y.Z`, workflow « Serveur »), publiées sans sortir
  de version de l'application. Il les trouve sur GitHub (et prend aussi les
  versions de l'application si elles sont plus récentes), vérifie la
  signature et l'empreinte, les installe dans `/donnees/bin`
  (`VELDRA_INSTALL_DIR`) puis redémarre. Par défaut la nuit, entre 3 h et
  5 h (heure du conteneur : réglez `TZ`, par exemple `TZ: Europe/Paris`) ;
  Réglages › Serveur › Réglages du relais › Mises à jour du serveur pour
  « dès qu'elle sort » ou l'installation à la main. Le lanceur prend la plus
  récente des deux versions (celle de `/donnees/bin` ou celle de l'image) ;
  une version qui s'arrête en erreur trois fois de suite dans la minute est
  mise de côté et la précédente reprend. « Revenir à la version précédente »
  fait la même chose à la main. Changer d'image (`docker compose pull`)
  marche toujours.
- **Petit NAS** : Réglages › Serveur › Ressources du serveur. Profil « Petit
  NAS » : 512 Mo de mémoire, 1 cœur, 3 torrents actifs, 60 connexions ;
  « Personnalisé » pour choisir. Au-delà de la mémoire permise, un seul
  téléchargement reste actif jusqu'à ce qu'elle redescende. Pour une limite
  stricte, ajoutez aussi `mem_limit: 768m` (et `cpus: "1"`) dans
  docker-compose.yml.
- **Clé du serveur** : elle donne son identité au relais (ses pairs le
  reconnaissent, ses partages gardent leur adresse). L'application en garde
  une copie à jour (rafraîchie une fois par jour) ; Réglages › Serveur ›
  Clé du serveur l'écrit dans un fichier `.veldra-serveur` chiffré par le mot
  de passe du compte (Argon2id + XChaCha20-Poly1305), à remettre sur un
  nouveau serveur ou après une réinstallation. Entre le PC et le serveur, la
  clé voyage chiffrée par une clé tirée du jeton de connexion directe (ou
  dans SSH) ; le jeton lui-même n'est jamais copié.
- **Installation en un clic** : Réglages › Serveur › Docker ou NAS
  (Synology, QNAP, Unraid, Portainer, TrueNAS SCALE). L'application écrit le
  fichier d'installation (docker-compose.yml, ou modèle XML pour Unraid) avec
  un jeton de connexion directe déjà dedans (`VELDRA_JETON`), préparé et
  gardé dans le trousseau du PC. Une fois le conteneur lancé, elle balaye le
  réseau local (port 47820 des réseaux /24 du PC) et ne retient qu'un
  conteneur qui répond signé avec ce jeton : « Serveur trouvé », un clic
  pour s'y connecter. Le jeton est masqué à l'écran ; le fichier enregistré
  n'est lisible que par ce compte. Un autre conteneur Veldra du réseau
  apparaît à part, à relier avec son propre jeton.
- **Page web du serveur** (port 47821, `VELDRA_PAGE_WEB`) : la même
  interface que l'application, servie par le conteneur, pour le piloter
  depuis n'importe quel navigateur du réseau local, même PC éteint. On s'y
  connecte avec le pseudo et le mot de passe de l'application : l'application
  envoie au serveur, chiffré par le jeton, une clé tirée du mot de passe
  (PBKDF2-HMAC-SHA256, 200 000 tours, sel neuf) à chaque connexion avec mot
  de passe ou changement de mot de passe (Réglages › Serveur › Page web du
  serveur pour l'envoyer à la main). Le navigateur refait le calcul et
  répond à un défi tiré par le serveur (HMAC) : le mot de passe ne passe
  jamais sur le réseau, et une réponse interceptée ne resert pas. Session
  par cookie HttpOnly SameSite=Strict (12 h, 30 jours avec « Rester
  connecté »), 5 essais ratés = 10 minutes d'attente. Pseudo et mot de
  passe ne se changent que dans l'application. Limites : HTTP sans
  certificat (réseau local ou Tailscale seulement, jamais dans la box) ;
  quelqu'un qui écoute le réseau local peut tenter de deviner le mot de
  passe à partir d'un défi et de sa réponse, d'où un mot de passe long. Le
  chat, les messages, le compte et le VPN restent dans l'application.
  `VELDRA_NOM` donne le nom affiché ; `VELDRA_PAGE_WEB=0` coupe la page.
- **Allumer la page web depuis l'application** (Réglages › Serveur › Page
  web du serveur, pour chaque serveur : Linux par SSH, Docker, NAS) : un
  interrupteur l'allume ou la coupe à distance (le serveur redémarre, le
  compte lui est renvoyé), avec trois accès. Le réglage est gardé dans
  `settings.json` du serveur (`page_web`) et l'emporte sur
  `VELDRA_PAGE_WEB`.
  - **Internet (HTTPS)**, choisi par défaut : la page écoute sur toutes les
    adresses en HTTPS. Le certificat est créé une fois, propre au serveur
    (`page-web-cert.der`, `page-web-cle.der`), sans autorité : le
    navigateur avertit à la première visite et l'application affiche son
    empreinte SHA-256 pour le reconnaître. Le chiffrement est fait par un
    relais TLS (rustls) devant le serveur HTTP interne, qui n'écoute que sur
    127.0.0.1 et refuse ce qui ne vient pas du relais. Sessions de 2 h (7
    jours avec « Rester connecté »), cookie `Secure`, 5 échecs par adresse
    = 10 minutes de pause, et plus aucun essai après 30 échecs en tout en
    10 minutes. Sur un relais root avec ufw actif, le port est ouvert.
    Risque restant : la page de connexion est visible de tous, le mot de
    passe est la seule protection.
  - **Réseau local et Tailscale** : HTTP, adresses non locales refusées
    (ufw : port ouvert à 10/8, 172.16/12, 192.168/16 et 100.64/10
    seulement).
  - **Tunnel SSH** (serveur joint par SSH seulement) : la page n'écoute que
    sur 127.0.0.1 du serveur ; l'application ouvre un tunnel dans la
    connexion SSH (comme `ssh -L`) et la page s'ouvre sur le PC
    (`http://localhost:47821`). Rien n'est ouvert sur Internet. Il faut
    `AllowTcpForwarding` permis dans sshd (valeur par défaut).
- **Alertes** : l'application relit l'état du serveur toutes les 5 minutes
  (10 minutes en SSH) et prévient dans ses notifications, et celles du
  système fenêtre fermée : serveur muet depuis 15 minutes (puis de retour),
  moins de 10 Go libres, mise à jour installée, échouée ou annulée.
  Réglages › Serveur › Alertes pour couper chacune.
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

<div align="center">

<a href="#veldra-mesh-sur-un-nas-ou-un-serveur-maison-docker"><img src="images/vitrine/langue-fr.svg" alt="Version française plus haut" height="56"></a>&nbsp;&nbsp;<a href="#english"><img src="images/vitrine/langue-en-actif.svg" alt="English" height="56"></a>

</div>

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
- Updates: the server has its own versions (`serveur-vX.Y.Z` tags), released
  without a new app version. It installs them by itself (at night between
  3 and 5 am by default, or as soon as they are out), after checking their
  signature, into `/donnees/bin`; the launcher runs the newer of that and the
  image's binary, and goes back to the previous one if a new version fails
  to start three times. Settings › Server › Server updates. Pulling a new
  image still works.
- Small NAS: Settings › Server › Server resources (Small NAS profile: 512 MB,
  1 core, 3 active torrents, 60 connections). For a hard memory cap, also
  set `mem_limit` in docker compose.
- Server key: Settings › Server › Server key saves the relay's identity to a
  `.veldra-serveur` file encrypted with the account password, to put back on
  a new server or after a reinstall. The app also keeps a fresh copy.
- One-click install: Settings › Server › Docker or NAS (Synology, QNAP,
  Unraid, Portainer, TrueNAS SCALE) writes the install file with a direct
  connection token already inside (`VELDRA_JETON`); once the container runs,
  the app finds it on the local network (port 47820, signed answer with
  that token) and connects in one click.
- Server web page (port 47821, `VELDRA_PAGE_WEB`): the same interface as
  the app, served by the container, signed in with the app's username and
  password. The app sends only a key derived from the password (PBKDF2,
  encrypted with the token); the browser answers a challenge, so the
  password never crosses the network. HTTP on the local network or
  Tailscale only, never open it in your router.
- Turn the web page on from the app (Settings › Server › Server web page,
  for every server: Linux over SSH, Docker, NAS), with three kinds of
  access: **Internet (HTTPS)** by default (self-signed certificate made
  once per server, fingerprint shown in the app, 2-hour sessions or 7 days,
  `Secure` cookie, 5 failures per address then a 10-minute pause, 30 in
  total locks every attempt for 10 minutes; the sign-in page is visible to
  anyone, so the password is the only protection), **local network and
  Tailscale** (HTTP, other addresses refused) or **SSH tunnel** (SSH
  servers only: the page only listens on the server's 127.0.0.1 and the app
  opens it through the SSH connection at `http://localhost:47821`).
- Alerts (Settings › Server › Alerts): server silent for 15 minutes (then
  back), less than 10 GB free, server update installed, failed or rolled
  back, shown in the app's and the system's notifications.
