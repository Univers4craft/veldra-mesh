# Iroh : la couche sociale de Veldra Mesh

Présences, chat, messages privés, fiches, compléments, sources proposées, boutique,
lettres au créateur et mises à jour de pair à pair passent par [Iroh](https://www.iroh.computer/)
(QUIC chiffré, hole punching, relais). Le BitTorrent ne change pas.

## Principe

- Chaque service a une clé Iroh (`iroh-key` dans le dossier de données, jamais transmise).
- Le protocole reste le HTTP du serveur de fiches, transporté dans des flux QUIC
  (ALPN `veldra/http/1`). Chaque pair joint par Iroh reçoit un alias local
  `127.0.0.1:port` dans la liste des pairs : le reste du service l'appelle comme
  n'importe quel pair. Côté réception, le flux est passé au serveur de fiches local,
  avec l'identifiant Iroh (prouvé par la poignée de main) comme provenance.
- Signatures Ed25519 des fiches et présences, scellement des messages (`seal.rs`) :
  inchangés. Iroh chiffre en plus tout le transport.

## Relais, sans aucun serveur de n0

- Les relais par défaut de n0 sont coupés. Tout Veldra joignable depuis Internet (port
  ouvert, IP publique, VPS, relais headless `VELDRA_RELAIS=1`) fait tourner un relais
  Iroh sur son port de fiches (TCP 47812, chemin `/relay`) et s'annonce chaque jour au
  rendez-vous des relais du DHT mainline (`veldra:relais-iroh:v1:<date UTC>`).
- La découverte d'adresse (QAD) du relais écoute en UDP sur le port de fiches + 5 (47817).
- Un PC derrière un CGNAT trouve les relais dans le DHT et auprès des autres pairs, s'y
  inscrit, et les autres le joignent par là. Iroh tente ensuite le hole punching.
- Si un relais tombe (par exemple un VPS), les autres prennent le relais : rien ne
  dépend d'une machine précise.
- Derrière un VPN (Réglages › VPN), Iroh ne passe que par la carte du VPN et n'utilise
  pas de relais (leurs connexions ne passeraient pas par le VPN).

## Annuaire de proche en proche

`GET /v1/iroh` donne la carte du service (identifiant, relais, adresses), les pairs Iroh
joints dans les 30 dernières minutes et les relais connus. Une carte reçue n'est redonnée
aux autres qu'après une connexion réussie. `POST /v1/iroh` (seulement par Iroh) permet à
un pair de donner sa carte à jour.

## Anciennes versions

Le HTTP du port 47812 reste ouvert pour les versions sans Iroh : elles voient toujours
les nouvelles, et les nouvelles les voient. Entre deux versions récentes, Iroh passe
d'abord : l'adresse HTTP d'un pair joint par Iroh est retirée de la liste des pairs. Le
HTTP sera retiré dans une version suivante, quand les anciennes auront disparu.

## Maillage

Un Veldra joint seulement par un relais (box fermée, CGNAT) apparaît comme un anneau.
Réglages › Réseau affiche le nombre de liaisons Iroh et si ce PC sert de relais.

## Tests réseau

`VELDRA_DHT_AMORCE=ip:port,...` remplace le DHT mondial par un DHT privé (laboratoire),
`VELDRA_IROH_DEBUG=1` détaille les connexions dans le journal.
