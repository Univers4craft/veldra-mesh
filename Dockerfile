# syntax=docker/dockerfile:1
# Image Docker de Veldra Mesh : le service veldrad seul, sans fenêtre, pour un
# NAS (Synology, QNAP…) ou un serveur maison. Il partage et relaie 24 h/24 ;
# l'application de bureau s'y connecte dans Réglages › Serveur › « Conteneur
# Docker ». Mode d'emploi : docs/DOCKER.md.
#
#   docker build -t veldra-mesh .
#
# Comme les paquets (.github/workflows/paquets.yml) : compilateur fixé,
# Cargo.lock imposé (--locked), chemins neutres (/veldra, /cargo).

ARG RUST_VERSION=1.97.0
ARG DEBIAN=trixie

FROM rust:${RUST_VERSION}-slim-${DEBIAN} AS compilation
WORKDIR /veldra
ENV CARGO_HOME=/cargo \
    CARGO_INCREMENTAL=0 \
    CARGO_TERM_COLOR=never
COPY . .
# Le dossier .git n'est pas envoyé (.dockerignore) : date et identifiant du
# commit sont donnés ici (numéro de version, voir crates/veldra-core/build.rs).
ARG VELDRA_VERSION=""
ARG VELDRA_SERVEUR_VERSION=""
ARG VELDRA_SOURCE_BUILD=""
ARG VELDRA_SOURCE_COMMIT=""
RUN --mount=type=cache,target=/cargo/registry \
    --mount=type=cache,target=/cargo/git \
    --mount=type=cache,target=/veldra/target \
    VELDRA_VERSION="$VELDRA_VERSION" \
    VELDRA_SERVEUR_VERSION="$VELDRA_SERVEUR_VERSION" \
    VELDRA_SOURCE_BUILD="$VELDRA_SOURCE_BUILD" \
    VELDRA_SOURCE_COMMIT="$VELDRA_SOURCE_COMMIT" \
    cargo build --release --locked -p veldrad \
    && cp target/release/veldrad /usr/local/bin/veldrad \
    && /usr/local/bin/veldrad build-id

FROM debian:${DEBIAN}-slim
# tini : signaux transmis au service (arrêt propre avec « docker stop »).
# setpriv (util-linux, déjà présent) : passage au compte PUID:PGID.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates tini \
    && rm -rf /var/lib/apt/lists/*
COPY --from=compilation /usr/local/bin/veldrad /usr/local/bin/veldrad
COPY outils/docker/veldra-docker.sh /usr/local/bin/veldra-docker

# Relais sans fenêtre (VELDRA_RELAIS), piloté par l'application en connexion
# directe (port 47820, réseau local seulement, jeton obligatoire).
# Mises à jour : le serveur a ses propres versions (étiquettes serveur-vX.Y.Z),
# signées comme celles de l'application ; il les installe tout seul dans
# /donnees/bin (VELDRA_INSTALL_DIR), sans changer d'image. Le lanceur prend
# la plus récente des deux (voir outils/docker/veldra-docker.sh).
ENV VELDRA_RELAIS=1 \
    VELDRA_INSTALL_DIR=/donnees/bin \
    MALLOC_ARENA_MAX=2 \
    VELDRA_CONNEXION_DIRECTE=47820 \
    VELDRA_PAGE_WEB=47821 \
    XDG_DATA_HOME=/donnees \
    HOME=/donnees \
    VELDRA_TELECHARGEMENTS=/telechargements \
    VELDRA_PARTAGES=/partages \
    VELDRA_JOURNAL=/donnees/journal.log \
    PUID=1000 \
    PGID=1000 \
    UMASK=022

# /donnees : identité, catalogue, réglages, jeton (à sauvegarder).
# /telechargements : ce que le service télécharge.
# /partages/<Nom> : dossiers du NAS à partager (lecture seule conseillée).
VOLUME ["/donnees", "/telechargements"]

# 47812/tcp fiches et relais Iroh · 47812/udp Iroh · 47813/tcp torrents
# 47814/udp DHT · 47817/udp découverte d'adresse Iroh
# 47811/tcp recherche Torznab pour Prowlarr (réseau local seulement, clé
# obligatoire ; le reste de l'API ne répond qu'au conteneur lui-même)
# 47820/tcp connexion directe de l'application (réseau local seulement :
# ne jamais l'ouvrir dans la box) · 47821/tcp page web du serveur (même
# interface et même compte que l'application, réseau local seulement).
EXPOSE 47811/tcp 47812/tcp 47812/udp 47813/tcp 47814/udp 47817/udp 47820/tcp 47821/tcp

HEALTHCHECK --interval=60s --timeout=15s --start-period=3m --retries=3 \
    CMD ["sh", "-c", "veldrad status > /dev/null || exit 1"]

LABEL org.opencontainers.image.title="Veldra Mesh" \
      org.opencontainers.image.description="Service Veldra Mesh (pair à pair) pour NAS et serveur maison" \
      org.opencontainers.image.source="https://github.com/veldra-opensource/veldra-mesh" \
      org.opencontainers.image.licenses="GPL-3.0"

ENTRYPOINT ["tini", "-g", "--", "/usr/local/bin/veldra-docker"]
