# Veldra Mesh : fonctionnement détaillé

Ce document décrit le fonctionnement interne de Veldra Mesh pour les développeurs et les curieux. Pour une présentation, l'installation et la feuille de route, voir le [README](../README.md).

Logiciel de partage de fichiers pair-à-pair, sans serveur central, pour Windows et Linux.
Les pairs et les fiches (images, descriptions) circulent par le DHT BitTorrent ;
les fichiers se téléchargent en torrent public.

Cette version contient :

- le **service d'arrière-plan** `veldrad`, qui démarre avec le PC et reste allumé
  même fenêtre fermée : il rejoint le DHT mainline de BitTorrent et s'annonce au
  point de rendez-vous du jour pour trouver les autres logiciels Veldra ;
- le **client torrent intégré** (librqbit, dans le service) : aucun autre logiciel
  n'est nécessaire pour télécharger, et les téléchargements continuent fenêtre fermée ;
- le **catalogue local** (SQLite + recherche plein texte) : fiches signées, triées par
  catégorie, alimentées par les sources du catalogue (voir plus bas) ;
- **Mes partages** : chaque dossier choisi devient un torrent partagé par le moteur
  intégré, avec une fiche signée envoyée aux autres utilisateurs ;
- le **client graphique** : choix du continent et de la langue au premier lancement,
  inscription, connexion (« Se souvenir de moi »), catalogue, téléchargements,
  réglages complets, et panneau « Réseau et activité » alimenté en direct.

## Organisation

| Dossier | Rôle |
| --- | --- |
| `crates/veldra-core` | Cœur sans interface : identité Ed25519, profils chiffrés, règles des pseudos. Testé seul. |
| `service` | Service `veldrad` : nœud DHT, API locale, démarrage automatique. |
| `app/src-tauri` | Client graphique Tauri 2 : commandes appelées par l'interface. |
| `app/ui` | Interface HTML/CSS/JS sans framework ni étape de build. |
| `vendor/librqbit-tracker-comms` | Correctif d'une dépendance (voir `vendor/README.md`). |

## Inscription et connexion sans serveur

- S'inscrire crée une paire de clés Ed25519. La clé publique est l'identité ;
  le pseudo est une étiquette, affichée avec une empreinte courte (`alice·40DF`).
- La clé privée est chiffrée par le mot de passe (Argon2id 64 Mo / 3 passes, puis
  XChaCha20-Poly1305) et stockée dans le dossier de données de l'application
  (`~/.local/share/org.veldra.app/profiles` sous Linux, `%APPDATA%\org.veldra.app\profiles`
  sous Windows), en lecture seule pour l'utilisateur.
- Se connecter déchiffre ce fichier. Un mot de passe oublié ne peut pas être récupéré.
- Les pseudos « sosies » (`Alice`, `Al1ce`, `al_ice`, `аlice` cyrillique) sont
  refusés. Pour l'instant la vérification se limite aux profils du PC ; la
  réservation dans le DHT remplacera `OfflineRegistry` (`crates/veldra-core/src/registry.rs`).

## Compte

Dans les réglages : changer de pseudo (s'il est libre, sosies compris ; la clé ne
change pas), changer de mot de passe, supprimer le compte de ce PC. « Se souvenir
de moi » confie la clé au trousseau du système (Secret Service sous Linux,
Gestionnaire d'identification sous Windows) ; le fichier `remembered` ne contient
que la clé publique. Se déconnecter oublie la session.

## Langues

Au premier lancement, l'onglet « Région et langue » demande le continent, puis la
langue. L'interface existe en français (texte de référence dans `index.html`) et
en anglais (`app/ui/js/locales/en.js`) ; les autres langues s'affichent en anglais
en attendant leur traduction. Le salon de discussion dépend de la langue seule :
français de France, de Belgique ou du Canada ensemble, anglais britannique et
américain ensemble (`chat_room` dans `crates/veldra-core/src/interface.rs`).

```sh
node app/ui/tests/i18n-check.mjs   # vérifie qu'aucun texte ne manque
node app/ui/tests/port-check.mjs   # lecture des ports collés (Réglages › Réseau, Serveur)
```

## Clés d'API

TMDB (films, séries), AcoustID (musique) et IGDB (jeux) : chaque utilisateur saisit
ses propres clés dans les réglages ; elles vont dans le trousseau du système, jamais
dans un fichier ni dans ce dépôt. Le bouton « Tester » n'envoie la clé qu'au service
concerné.

Avec une clé TMDB, le service complète tout seul les films et séries sans affiche ni
résumé (affiche, résumé en français, année, genres, durée) : les partages de
l'utilisateur d'abord, puis les fiches sans aucune info. Chaque fiche n'est cherchée
qu'une fois ; une correspondance n'est retenue que si le titre ou l'année concorde
(`service/src/enrich.rs`, `service/src/tmdb.rs`). Les fiches reçues d'autres
utilisateurs ne sont pas modifiées : c'est à leur auteur de les compléter.

## API Torznab (Prowlarr, Sonarr, Radarr)

Le service sert une API au format Torznab pour que Prowlarr (et, à travers lui, Sonarr
et Radarr) cherche dans le catalogue de fiches comme dans un indexeur
(`service/src/torznab/`). Rien ne part sur Internet : Prowlarr interroge le catalogue de
ce PC.

- Adresse : `http://127.0.0.1:47811/torznab`, chemin `/api` (le port de l'API locale).
  Dans Prowlarr : Indexers › Add Indexer › « Generic Torznab », puis l'URL, le chemin et
  la clé affichés dans Réglages › Torznab.
- Clé propre à Torznab (`apikey`), 128 bits aléatoires dans `torznab.json` (dossier de
  données, lisible par le seul utilisateur), distincte du jeton de l'application : elle
  ne donne accès qu'à la recherche, jamais au reste de l'API. « Changer la clé » invalide
  l'ancienne aussitôt.
- Fonctions : `t=caps`, `search`, `tvsearch` (`season`, `ep`, `tmdbid`), `movie` (`tmdbid`,
  année écrite à la fin de `q` traitée comme un filtre), `music`, `book`, avec `cat`,
  `offset` et `limit` (100 au plus). Les fiches ne portent que l'identifiant TMDB : une
  demande par IMDb ou TVDB seul ne renvoie rien plutôt que n'importe quoi.
- Chaque résultat : nom du torrent (celui que lisent Sonarr et Radarr), taille, date,
  catégorie Torznab (films 2000, séries 5000, musique 3000, livres 7000, logiciels 4000,
  jeux 4050, le reste 8000), lien magnet et empreinte, sources vues au dernier relevé de
  santé (#17) quand il existe, identifiant TMDB.
- Mêmes règles que le catalogue : partageurs masqués, contenu X (si masqué) et torrents
  morts exclus, fiches sans lien magnet jamais rendues. Quand le catalogue trouve moins
  de 5 fiches, la question part chez les autres Veldra comme avec le bouton de recherche
  (#15), si l'échange avec les pairs est activé.
- Réseau local (interrupteur dans les Réglages, ouvert par défaut depuis la version 2
  de `torznab.json`) : l'API locale écoute sur `0.0.0.0:47811`. Toute demande qui ne
  vient pas de 127.0.0.1 reçoit 403, sauf `/torznab/api` depuis une adresse locale
  (10/8, 172.16/12, 192.168/16, 100.64/10 de Tailscale, fc00::/7, fe80::/10), et la clé
  reste exigée. Le jeton de l'application ne sert donc jamais hors du PC. L'adresse
  affichée est celle de la carte de la box (avant Tailscale, puis les ponts Docker/VM),
  car `127.0.0.1` désigne le conteneur pour un Prowlarr dans Docker. L'ancien port
  réservé TCP 47818 répond encore pour les Prowlarr déjà réglés dessus.
- Sur le relais (Réglages › Serveur, en bas) : le relais sert la même API, avec sa
  propre clé, pour un Prowlarr qui doit marcher quand le PC est éteint. La page lit
  l'état par SSH (`veldra-relais torznab etat|cle|lan-oui|lan-non`, qui passe par l'API
  locale du relais) et propose trois voies, sans jamais ouvrir le relais à Internet :
  Prowlarr sur le serveur (`127.0.0.1:47811`), réseau local, Tailscale ou Docker
  (`http://<adresse du serveur>:47811/torznab`, adresses publiques refusées même avec
  la clé ; l'image Docker publie le port 47811), ou un tunnel SSH
  (`ssh -N -L 47821:127.0.0.1:47811 compte@serveur`, URL `http://127.0.0.1:47821/torznab`).

## Sources du catalogue

Réglables dans Réglages > Sources du catalogue, toutes lues en parallèle chaque jour,
chaque semaine (par défaut) ou chaque mois (`service/src/import`). Entre deux
lectures, le catalogue enregistré est gardé tel quel, redémarrage compris ; une
lecture ajoute les nouveautés sans rien effacer. Couper une source retire ses fiches.

- **Archive.org** (activée par défaut) : films, séries, concerts et livres du domaine
  public ou sous licence libre, avec le torrent officiel d'Archive.org (lien magnet +
  adresse du .torrent en `xs`, pour avoir les métadonnées tout de suite).
- **Autres utilisateurs de Veldra Mesh** : chaque service ouvre un serveur public en
  lecture seule (route `/v1/fiches?apres=N`) et annonce son port au rendez-vous du jour ;
  il récupère toutes les 10 minutes les fiches des autres, vérifie leur signature et les
  range avec l'origine « pair » (`service/src/peers.rs`). Ces échanges passent d'abord
  par Iroh (QUIC chiffré, hole punching, relais Veldra annoncés dans le DHT), ce qui
  atteint aussi les pairs derrière un CGNAT ; le HTTP en clair sur TCP 47812 reste
  seulement pour les anciennes versions. Détails : [IROH.md](IROH.md).
  Chaque clé de publication est tenue à un quota (`service/src/quotas.rs`) :
  sans preuve de travail, 2 000 fiches au total et 500 par jour ; avec un tampon
  (`crates/veldra-core/src/key_work.rs`, SHA-256 de la clé et d'un nonce commençant
  par au moins 20 bits à zéro), 10 000 fiches, doublées à chaque bit de plus
  (jusqu'à 30 bits), dont la moitié par jour. Chaque service calcule une fois le
  tampon de ses propres clés, à la mesure de ce qu'il publie, et le joint aux pages
  `/v1/fiches` (champ `cles`, ignoré par les versions d'avant).
- **Recherche chez les autres Veldra** (`service/src/recherche.rs`) : quand une
  recherche trouve moins de 20 fiches, l'interface demande au service de poser la
  question à 20 Veldra connectés au plus, pris au hasard (route publique
  `/v1/recherche?q=…&cat=…`). Chacun répond avec au plus 100 fiches signées, prises
  dans ce qu'il transmet déjà au relevé, depuis ses propres connexions de lecture.
  Les fiches reçues passent par le même contrôle que le relevé (signature, quota par
  clé, `peers::admit`) et entrent avec l'origine « pair ». Limites : côté serveur,
  10 recherches par minute et par demandeur (adresse IP, ou identifiant Iroh vérifié
  quand la demande arrive par le tunnel) et 120 en tout (réponse 429 au-delà) ;
  côté demandeur, une recherche distante à la fois, au plus une toutes les 3 s, et
  la même question pas reposée avant 2 minutes.
- **Santé partagée des torrents** (`service/src/sante.rs`, `catalogue/health.rs`) :
  toutes les 10 minutes, chaque service relève sur le DHT 60 torrents du catalogue
  (ceux qu'un pair dit morts d'abord, puis ceux à confirmer, les fiches cachées, et
  enfin ceux dont personne n'a de nouvelles depuis 24 h) et récupère les relevés des
  autres (route publique `/v1/sante?apres=N`, seulement les relevés faits par ce
  service, 5 000 au plus). Un torrent vu vivant par un pair n'est pas relevé ici.
  Une fiche est cachée du catalogue après deux relevés de ce PC sans aucune source,
  si personne ne l'a vue vivante depuis 12 h ; elle réapparaît dès qu'un relevé (de
  ce PC ou d'un pair) la voit vivante. Un pair qui dit « mort » ne cache rien : il
  fait seulement passer ce torrent en tête de nos relevés. Les fiches d'Archive.org
  et celles de l'utilisateur ne sont jamais cachées ; une fiche cachée reste
  ouvrable depuis un téléchargement. Les dossiers de .torrent profitent des mêmes
  relevés : un torrent vu vivant il y a moins d'une heure n'est pas relevé de
  nouveau à la relecture du dossier.
- **Mes sources** : collection Archive.org ou flux RSS/Atom de torrents ajoutés par
  l'utilisateur. Ces fiches restent sur le PC : elles ne sont jamais transmises.
- **Sources proposées** : une source cochée « Proposer aux autres » est servie, signée,
  sur la route publique `/v1/sources` et récupérée par les pairs avec les fiches
  (`service/src/proposals.rs`). Seules les adresses https d'un site public, sans clé
  personnelle (passkey…), peuvent sortir du PC (`crates/veldra-core/src/proposal.rs`).
  Chez les autres, elle s'affiche dans Sources et n'est ajoutée que d'un clic. La liste
  propose aussi des collections libres d'Archive.org choisies à la main, pour les
  catégories les moins fournies (`service/src/import/suggest.rs`).

Sous-catégories : genres des films et séries, styles de musique, types de livres, de
documents, de jeux et de logiciels, déduits des étiquettes des fiches
(`crates/veldra-core/src/genres.rs`).

Mes partages : fiches signées par la clé `share-key` du PC, avec le pseudo de
l'utilisateur. Les torrents de partage n'apparaissent pas dans Téléchargements, pour
qu'on ne puisse pas effacer les originaux par erreur.

Source « dossier de .torrent » (`service/src/import/folder.rs`) : les torrents
publics d'un dossier choisi apparaissent dans le catalogue de l'utilisateur
seulement s'ils ont encore des pairs sur le DHT (vérifiés par petits lots, retirés
quand ils n'en ont plus). Comme les autres sources personnelles, rien n'est transmis.

Détails techniques des fiches de partage (`service/src/mediainfo.rs`) : résolution,
codec, HDR, audio, langues, sous-titres, durée et débit lus par `ffprobe` s'il est
installé (en-tête du fichier vidéo seulement), complétés par le nom de la release
(source Blu-ray/WEB, Multi/VFF…) et le nombre de fichiers.

Un dossier qui a déjà son .torrent (`service/src/torrent/existing.rs`) : la fenêtre
d'ajout propose le .torrent du même nom trouvé dans le dossier, son parent,
Téléchargements ou le Bureau. Le moteur travaille sur une copie sans tracker
(`service/src/bencode.rs`), avec la même empreinte, vérifie seulement les pièces avec
leurs empreintes, puis publie la fiche. Un torrent marqué privé (tracker privé) est
refusé : lui retirer ce drapeau enfreindrait les règles de son tracker et exposerait
l'adresse IP de l'utilisateur sur le DHT. Il n'est ni proposé, ni accepté à la main ;
un partage public venu d'un tel torrent (anciennes versions) est retiré.

Partageurs masqués (`service/src/catalogue/masked.rs`) : « Masquer tout de… » sur une
fiche reçue d'un autre utilisateur masque sa **clé de publication** (pas son pseudo,
que n'importe qui peut reprendre). Ses fiches sont retirées du catalogue de ce PC, ne
sont donc plus retransmises aux autres, et `Catalogue::insert` refuse les suivantes.
Ses propres clés ne se masquent pas. La liste est dans Réglages › Catalogue ; ne plus
masquer laisse les fiches revenir aux relevés suivants.

Notes et avis (`crates/veldra-core/src/review.rs`, `service/src/catalogue/reviews.rs`,
`service/src/avis.rs`) : chacun peut donner 1 à 5 étoiles et un avis de 1000 caractères
au plus sur une fiche. L'avis est signé par la clé de partage de son auteur (préfixe
`veldra-avis:`, distinct des fiches et des compléments) et vise le **torrent**
(empreinte btih) quand la fiche en a un, sinon la fiche : il suit donc le même torrent
publié par plusieurs personnes, ou une fiche refaite. Un auteur n'a qu'un avis par
torrent ; le plus récent remplace l'ancien, et un retrait est un avis sans note, pour
qu'il se propage aussi. Les avis passent de pair en pair comme les compléments
(`GET /v1/avis?apres=<ligne>`, relevé après les fiches). Garde-fous sans serveur :
signature vérifiée, pas d'avis sur ses propres partages (vérifié sur ce PC seulement : les fiches importées, archive.org compris, sont signées par la clé de chacun), avis reçus seulement pour un
torrent ou une fiche du catalogue, date future refusée, 50 nouveaux avis par auteur et
par jour (3000 au total), 300 auteurs par torrent, et « Masquer » sur un avis masque
la clé de son auteur comme « Masquer tout de… » (fiches et avis). La moyenne s'affiche
sur les cartes du catalogue, le détail sur la fiche. Les avis reçus partent avec leur
fiche ; ceux écrits sur ce PC restent. API locale : `GET`, `POST {rating, text, pseudo}`
et `DELETE` sur `/v1/catalogue/fiche/{id}/avis`.

Demandes de partage (`service/src/wants.rs`) : un téléchargement sans personne pour
l'envoyer est annoncé sur le DHT à l'adresse SHA-1 de `veldra:demande:v1:<empreinte>`.
Chaque service consulte ces adresses pour ses propres partages et prévient son
utilisateur (« quelqu'un attend ce fichier ») ; le téléchargement reprend seul dès
qu'un partageur est en ligne.

Entraide entre Veldra (`service/src/partageurs.rs`) : un téléchargement sans aucun
pair depuis 2 minutes est demandé aux Veldra connectés (`GET /v1/partage?hash=&port=`
sur le serveur de fiches, par Iroh ou la voie HTTP), un torrent par minute et 15
minutes entre deux demandes pour le même. Un Veldra répond `{"port": …}` seulement
s'il fait tourner ce torrent (pas en pause, morceaux vérifiés, pas privé), sinon 404 ;
quotas de 60 demandes par heure et par demandeur, 1200 en tout. Le demandeur branche
l'adresse IP réelle du partageur (chemin direct Iroh validé, ou adresse HTTP) et ce
port sur le téléchargement (`TorrentStateLive::add_peer`, voir vendor/README.md) ;
un lien magnet encore sans métadonnées repart avec ce pair. Le partageur se connecte
aussi au demandeur, à l'adresse d'où vient la demande seulement, une fois par 10
minutes et par torrent.

### Fiche et NFO

La fiche s'affiche en « tableau de bord » : à gauche l'affiche et les actions,
au centre la présentation, les détails, le NFO et le salon, à droite la santé
du torrent (dernier relevé DHT, sources web `ws=` et trackers `tr=` du magnet),
le partageur et les avis. Un bloc sans donnée n'apparaît pas.

Un partage publie le `.nfo` trouvé dans son dossier (ou à côté du fichier
partagé), décodé en page de code 437 s'il n'est pas en UTF-8. Comme un détail
de fiche est limité à 1 000 caractères et qu'un champ nouveau casserait la
signature chez les anciennes versions, le texte est découpé en détails
`nfo.1`, `nfo.2`… (6 000 caractères au plus) et recollé par le service
(`service/src/nfo.rs`). Mes partages › Infos montre le NFO et les détails
techniques de chaque partage.

## Chat et messages privés

- **Chat** : un salon par langue (francophones ensemble, anglophones ensemble…).
  Tous les utilisateurs en ligne y lisent et écrivent, et peuvent répondre à un
  message. Chaque message est signé par l'identité Ed25519 de son auteur, puis
  scellé de service à service : sur le réseau, on ne voit que des octets chiffrés.
  Le salon n'est gardé qu'en mémoire (300 messages, 24 heures) ; en arrivant, le
  service relève les derniers messages auprès des autres.
- **Messages privés** : chiffrés de bout en bout. L'application scelle chaque
  message pour la clé du destinataire (X25519 tirée de son identité Ed25519,
  HKDF-SHA256, XChaCha20-Poly1305) et en garde un exemplaire scellé pour
  l'expéditeur. Les services transportent et rangent ces enveloppes sans pouvoir
  les lire (`crates/veldra-core/src/seal.rs`, `messaging.rs`).
- **Pièces jointes** : un fichier .torrent (500 Ko au plus) ou une image voyage
  dans le message, donc chiffré avec lui. L'image est redessinée et recompressée
  par l'application (WebP ou JPEG, 400 Ko au plus), ce qui efface ses
  métadonnées (lieu de la prise de vue…). La signature couvre l'empreinte
  SHA-256 du fichier : un service peut retirer les octets d'un vieux message
  (16 Mo de pièces jointes gardés par salon) sans casser la signature
  (`crates/veldra-core/src/attachment.rs`). Un .torrent reçu s'ajoute aux
  téléchargements d'un clic, par son lien magnet.
- **Acheminement** (`service/src/messaging`) : chaque service a une clé de nœud
  (`node-key`) et annonce, signée, la présence de ses utilisateurs. Un message
  pour quelqu'un d'éteint attend jusqu'à 30 jours ; un service derrière une box
  fermée vient lui-même relever son courrier. Routes publiques sur le port des
  fiches : `/v1/presence`, `/v1/courrier`, `/v1/attente`, `/v1/salon`,
  `/v1/salon-fiche`.
- **Contre le courrier en masse** : un message privé déposé chez un autre
  service porte une preuve de travail (24 bits, un de plus à chaque doublement
  du poids au-delà de 64 Kio, 27 au plus ; `crates/veldra-core/src/work.rs`).
  Le service de l'expéditeur la fait en arrière-plan juste après l'envoi :
  l'application n'attend pas. Le service qui reçoit la vérifie avant de compter
  la lettre dans les quotas par provenance et par destinataire ; sans elle,
  rien n'est gardé. Les messages entre comptes d'un même PC n'en ont pas besoin.
- **Salon d'une fiche** (`service/src/messaging/fiches.rs`, bloc « Discussion
  sur cette fiche ») : chaque fiche a sa petite discussion. Le salon est
  l'empreinte du torrent (sinon l'identifiant de la fiche), la même cible que
  les notes et avis : il suit le même torrent publié par plusieurs personnes.
  Ce sont des messages du chat, signés et scellés de service à service (donc
  portés par Iroh), mais en texte seul, et gardés sur le disque : 500 par
  salon, 180 jours, 50 000 en tout. Chaque message porte une preuve de travail
  de 20 bits, liée au message (son identifiant et sa signature) : elle reste
  vérifiable quand l'historique passe par un autre service, et un message de
  fiche glissé dans le chat ordinaire est refusé. Un message part tout de
  suite vers les services en ligne qui annoncent les salons de fiche (champ
  `fiches` des présences : les anciennes versions ne reçoivent rien) ; quand
  l'application ouvre un salon, le service relève son historique chez ses
  pairs (route `/v1/salon-fiche`, 200 messages, au plus toutes les 10 minutes
  par pair). Venus d'ailleurs, 300 messages par heure par provenance et 30 par
  auteur. « Masquer » (sur chaque message, ici et dans le chat de la langue)
  cache une personne et efface ses messages gardés ; la liste, pour la
  réafficher, est sous le salon de chaque fiche.

## Sécurité réseau

- Le service n'appelle que des adresses publiques : un pair annoncé par le DHT
  avec une adresse locale, privée ou réservée est ignoré
  (`veldra_core::network::is_public_ip`).
- Un flux RSS en https sur un nom de domaine public (le seul genre qu'on peut
  proposer aux autres) est lu par `service/src/safe_http.rs` : l'adresse est
  vérifiée après la résolution DNS et à chaque redirection.
- Les fiches reçues sont bornées champ par champ (étiquettes, détails,
  identifiants, licence, magnet) ; les paramètres Argon2 d'un profil sont
  plafonnés avant tout calcul.
- Les clés d'API ne sont jamais mises dans une adresse quand le service permet
  autrement (AcoustID et IGDB en POST) ; la clé v3 de TMDB, qui n'existe qu'en
  paramètre, est retirée des messages d'erreur.

## Fiabilité des téléchargements

Le moteur torrent (`service/src/torrent/`) est surveillé toutes les 5 secondes
par un superviseur (`supervisor.rs`) :

- **Pairs vus ≠ téléchargement vérifié.** Chaque téléchargement indique les
  pairs *vus* (DHT, trackers), les pairs *connectés*, ceux qui ont le fichier
  complet, et si des données *reçues et vérifiées* (empreinte SHA-1 de chaque
  morceau) arrivent vraiment. Les fiches de dossier de .torrent parlent de
  « pairs annoncés », jamais de pairs vérifiés.
- **Messages clairs.** Les problèmes ont un code stable (`diagnose.rs`) traduit
  par l'interface, avec l'action utile : aucun pair, pairs vus mais
  injoignables, port fermé, pairs connectés sans données, métadonnées
  introuvables, espace disque insuffisant, dossier inaccessible, torrent privé,
  fichier .torrent introuvable.
- **Place disque.** Chaque téléchargement doit pouvoir finir en laissant la
  réserve choisie libre (Réglages > Téléchargements, 2 Go par défaut) ; sinon
  il attend, sans échouer, et reprend tout seul quand la place revient.
- **File d'attente.** Au plus 4 téléchargements en même temps (réglable de 1 à
  20). Un téléchargement sans aucune donnée vérifiée depuis 15 minutes ne
  compte pas, pour ne pas bloquer les autres. 60 pairs au plus par torrent ;
  la limite de fichiers ouverts du service est relevée sous Linux.
- **Reprise après un arrêt brutal** (`recovery.rs`). Une liste des torrents
  illisible est mise de côté (`session.json.illisible`) et reconstruite à partir
  des `.torrent`, avec vérification complète des fichiers partiels ; les
  restes d'écritures interrompues sont effacés. Une erreur (disque débranché,
  réseau) est retentée de plus en plus espacée (30 s à 1 h).
- **Place du moteur.** Réglages > Téléchargements affiche la place prise par
  l'état du moteur et par les téléchargements en cours, à part du cache des
  fiches.
- **Programmes cachés dans un torrent.** Dès que la liste des fichiers est
  connue, le service repère les programmes et scripts (Windows : `.exe`,
  `.msi`, `.bat`, `.scr`, `.lnk`, `.ps1`… ; Linux : `.sh`, `.run`,
  `.AppImage`, `.deb`, `.rpm`… ; macOS : `.app`, `.dmg`, `.pkg`,
  `.command`… ; Android : `.apk`), ainsi que tout fichier que le torrent
  marque lui-même exécutable (attribut `x` du BEP 47). Si la fiche n'est ni
  « Logiciel » ni « Jeu » (ou s'il n'y a pas de fiche), une alerte rouge
  s'affiche dans Téléchargements et sur la fiche, et le téléchargement est mis
  en pause une seule fois (Réglages > Téléchargements, activé par défaut) :
  une reprise par l'utilisateur est respectée, même après un redémarrage.
  « Vérifier les fichiers » sur une fiche fait la même analyse avant de
  télécharger, en ne demandant aux pairs que la liste des fichiers. Voir
  `service/src/torrent/executables.rs`.
- **Sources web** (`webseed.rs`, BEP 19). Le moteur librqbit ignore la clé
  `url-list` d'un .torrent, alors que les torrents d'Archive.org comptent
  dessus : presque personne ne les partage en pair à pair. Quand un
  téléchargement a des sources web et que les pairs n'envoient rien (ou moins
  de 100 Kio/s) depuis une minute, le superviseur le met de côté dans le
  moteur, demande les morceaux manquants en HTTP (`Range`, 4 à la fois, en
  répartissant entre les sources), vérifie chaque morceau par son empreinte
  SHA-1 avant de l'écrire, puis rend le torrent au moteur, qui revérifie les
  fichiers, termine et partage. Un morceau dont l'empreinte ne correspond chez
  aucune source (fichier modifié sur le site après la création du torrent)
  n'est jamais écrit : il est signalé et attend un pair. Les adresses passent
  par `safe_http` (jamais le réseau local), la limite de débit est respectée et
  rien ne part quand le VPN est coupé. Après un redémarrage en plein milieu,
  les morceaux déjà écrits sont relus et gardés.

- **Planning de vitesse** (`torrent/planning.rs`, réglages dans
  `veldra-core/src/speed_schedule.rs`). Désactivé par défaut. Une grille de
  7 × 24 cases (lundi 0 h en premier, heure locale du PC) dit, pour chaque
  heure, si les limites habituelles s'appliquent ou un second jeu de limites
  (réception et envoi). Le service réévalue la limite au début de chaque
  minute et la change dans le moteur sans arrêter ni relancer les torrents.
  Une limite non nulle vaut au moins 16 Kio/s, la taille d'un bloc : en
  dessous, le moteur ne pourrait plus rien échanger. Sur un relais
  (`VELDRA_RELAIS=1`), le planning est ignoré : l'application n'y règle que
  la limite d'envoi, appliquée à toute heure.

`cargo test -p veldrad torrent::endurance` lance deux moteurs reliés en local :
arrêt brutal en plein téléchargement, liste tronquée et morceau abîmé sur le
disque (le fichier final doit être identique à l'original), puis file
d'attente et disque plein.

### Trackers ajoutés à la main

Onglet « Trackers » du détail d'un téléchargement, et bouton « Trackers » d'un partage
(Mes partages) : on y colle une ou plusieurs adresses d'annonce (http, https, udp avec
port), 30 au plus par torrent (`service/src/torrent/trackers.rs`).

- Toujours un geste de l'utilisateur, torrent par torrent : rien n'est ajouté tout seul.
- Ils restent sur ce PC, dans `trackers-perso.json` (lisible par le seul utilisateur) :
  le `.torrent` publié, la fiche, le lien magnet et l'empreinte ne changent pas, et ils
  ne sont jamais transmis aux autres Veldra (une adresse peut contenir une clé
  personnelle).
- Le moteur ne sait pas changer les trackers d'un torrent en route : il est retiré puis
  remis avec la même partie « info », le même dossier, les mêmes fichiers choisis et le
  même état de pause (reprise rapide, sans tout relire). Si la remise échoue, le
  torrent est remis tel qu'il était. Seuls les trackers ajoutés à la main peuvent être
  retirés.
- Torrents privés refusés, comme partout (#6).
- « Vérifier » demande à chaque tracker son état pour ce torrent (scrape BEP 48 en
  http/https, BEP 15 en udp, `service/src/torrent/scrape.rs`) : partageurs et
  téléchargeurs connus, ou l'erreur. Seulement sur clic, jamais en tâche de fond, par le
  VPN s'il est réglé, et rien s'il est coupé.

## Ports

Réglages > Réseau : redirection manuelle (par défaut) ou ouverture automatique par la
box (UPnP, renouvelée toutes les 20 minutes, à activer soi-même). Ports par défaut, modifiables : TCP 47813
(torrents), TCP 47812 (fiches et relais Iroh), UDP 47814 (DHT). Iroh utilise en plus
UDP 47812 (connexions directes) et UDP 47817 (découverte d'adresse du relais) : ouverts
par UPnP s'il est activé, sinon Iroh passe par le hole punching ou un relais. L'API
Torznab ouverte au réseau local (Réglages › Torznab) répond sur TCP 47811 (et l'ancien
47818), jamais ouvert par UPnP ; « Autoriser dans le pare-feu » ne l'ouvre qu'aux
réseaux locaux. Un
changement de port s'applique au redémarrage du service (bouton dans les réglages).

## Service d'arrière-plan

```sh
veldrad install     # démarrage automatique + lancement immédiat
veldrad start       # lancement immédiat seulement
veldrad disable     # retire le démarrage automatique, sans arrêter le service
veldrad status      # état du nœud (JSON)
veldrad uninstall   # retire le démarrage automatique et arrête le service
```

- **Linux** : service systemd de l'utilisateur (`~/.config/systemd/user/veldrad.service`),
  relancé 5 s après un arrêt, et démarré avec le PC grâce à `loginctl enable-linger`.
  Sans systemd : fichier `~/.config/autostart/veldrad.desktop`.
- **Windows** : entrée `Veldra` dans `HKCU\…\CurrentVersion\Run` (pas besoin d'être
  administrateur). Le client relance le service s'il ne répond plus.
- Le client lance `veldrad install` (ou `start` si le démarrage automatique est
  désactivé dans les réglages) s'il ne trouve pas le service ; `veldrad` doit être
  à côté de l'exécutable `veldra`.
- API locale : `127.0.0.1:47811`, jeton aléatoire dans `api-token` (dossier de données,
  lisible par le seul utilisateur). Aucune journalisation d'activité. Routes :
  `/v1/status`, `/v1/catalogue/…`, `/v1/torrents…`, `/v1/shares`, `/v1/settings`,
  `/v1/messagerie/…`.
- Réseau : UDP sortant vers le DHT (port local aléatoire) ; le client torrent a son
  propre nœud DHT et retombe sur IPv4 si IPv6 est désactivé. Rendez-vous du jour :
  SHA-1 de `veldra:rendez-vous:v1:AAAA-MM-JJ` (UTC).
  Cette adresse est publique par construction (calculable depuis le code) : n'importe
  qui peut l'interroger sur le DHT mainline et lister les IP:port des Veldra en ligne
  ce jour-là. La rotation quotidienne limite seulement le suivi d'une adresse fixe
  dans le temps (voir « Ce qu'un observateur peut voir » dans le README, issue #20).
  Les relais Iroh ont leur propre rendez-vous, `veldra:relais-iroh:v1:AAAA-MM-JJ`.
  Un **mot de réseau** facultatif (Réglages › Réseau, issue #33) déplace les deux :
  `…:v1:mot:<mot>:AAAA-MM-JJ`. Seuls les Veldra qui ont le même mot se trouvent ;
  ce PC ne s'annonce plus au rendez-vous public, ni comme pair ni comme relais, et
  ne rejoint donc plus le réseau public. Restent visibles : les voisins du réseau
  local, et les demandes de torrent annoncées au DHT (une par torrent).

## Installer

Les paquets sont dans les **Releases** du dépôt, compilés par GitHub
(`.github/workflows/paquets.yml`) à chaque étiquette `vX.Y.Z` :

| Système | Fichier | Mises à jour |
|---|---|---|
| Windows 10/11 64 bits | `Veldra-Mesh-…-Windows-installateur.exe` (sans droits admin, menu Démarrer) | proposées (GitHub, pair à pair en secours) |
| Windows 32 bits | `Veldra-Mesh-…-Windows-32bits-installateur.exe` | proposées (GitHub, pair à pair en secours) |
| Windows sur ARM (Snapdragon…) | `Veldra-Mesh-…-Windows-ARM64-installateur.exe` | proposées (GitHub, pair à pair en secours) |
| Windows portable (sans installation) | `Veldra-Mesh-…-Windows-portable.zip` (aussi `-32bits-portable`, `-ARM64-portable`) | proposées (GitHub, pair à pair en secours) |
| Linux portable | `veldra-mesh-…-linux-x86_64-portable.tar.gz`, puis `./veldra` | proposées (GitHub, pair à pair en secours) |
| Linux, toutes distributions | `veldra-mesh-…-linux-x86_64.tar.gz`, puis `./installer.sh` (menu des applications) | proposées (GitHub, pair à pair en secours) |
| macOS Apple Silicon | `Veldra-Mesh-…-macOS-AppleSilicon.dmg`, glisser dans Applications | proposées (GitHub, pair à pair en secours) |
| macOS Intel | `Veldra-Mesh-…-macOS-Intel.dmg`, glisser dans Applications | proposées (GitHub, pair à pair en secours) |
| Debian, Ubuntu, Mint | `sudo apt install ./veldra-mesh_…_amd64.deb` | nouvelle Release |
| Fedora, openSUSE | `sudo dnf install ./veldra-mesh-….x86_64.rpm` | nouvelle Release |
| Linux, sans installation | `Veldra-Mesh-…-x86_64.AppImage` | nouvelle Release |

Linux demande WebKitGTK 4.1 (`libwebkit2gtk-4.1-0` sous Debian/Ubuntu,
`webkit2gtk4.1` sous Fedora). `~/.local/share/veldra-mesh/desinstaller.sh`
retire l'installation pour l'utilisateur ; les données restent.

Version portable : un fichier `portable` à côté de l'exécutable range toutes
les données dans le dossier `donnees` à côté (voir `crates/veldra-core/src/paths.rs`),
et le démarrage avec le PC est désactivé par défaut.

L'installateur Windows vérifie le processeur et indique la bonne version
si ce n'est pas la sienne (sans cela, Windows affichait « Cette application
ne peut pas s'exécuter sur votre PC » au lancement).

Mises à jour : chaque version est compilée sur GitHub de façon reproductible,
puis sa fiche de version est signée sur GitHub après validation manuelle du
créateur. Aucun PC ne publie. Les utilisateurs la reçoivent de GitHub (ou des
autres Veldra si GitHub ne répond pas, avec la même signature exigée) et
l'installent quand ils cliquent sur « Installer ». Détails, et comment
vérifier soi-même un binaire : [docs/MISES-A-JOUR.md](MISES-A-JOUR.md).

## Compiler et lancer

Prérequis : Rust stable (1.80 ou plus).

- **Windows** : WebView2 (déjà présent sur Windows 10/11) et les outils de build C++ de Visual Studio.
- **Linux (Debian/Ubuntu)** : `sudo apt install libwebkit2gtk-4.1-dev libssl-dev librsvg2-dev build-essential`

```sh
cargo test --workspace      # tests du cœur
cargo build --workspace     # construit veldra et veldrad côte à côte
./target/debug/veldra       # lance l'application (elle démarre le service)
```

Pour un installeur : `cargo install tauri-cli --version "^2"` puis `cargo tauri build`
dans `app/src-tauri`.

### Aperçu de l'interface dans un navigateur

`app/ui` s'ouvre aussi dans un navigateur, avec un faux service en mémoire
(`app/ui/js/preview.js`) qui ne chiffre ni ne garde rien :

```sh
cd app/ui && python3 -m http.server 8765   # puis http://localhost:8765
```

Ajouter `?langue=en-GB&continent=europe` à l'adresse simule une langue déjà choisie.

## Règles du dépôt (open source)

- Aucun secret, aucune adresse IP, aucun compte personnel dans le code ni dans l'historique.
- Les clés des utilisateurs restent sur leur PC ; la clé de signature des mises à jour
  ne sera jamais dans ce dépôt (seule sa clé publique y sera).
- Pas de CSS ni de JavaScript en ligne : tout est dans `app/ui/css` et `app/ui/js`,
  et la politique de sécurité du contenu (CSP) de la fenêtre l'interdit de toute façon.

## Licence

Veldra Mesh est un logiciel libre sous licence GNU GPL version 3 (voir [LICENSE](../LICENSE)).
