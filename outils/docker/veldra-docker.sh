#!/bin/sh
# Lanceur du conteneur Veldra Mesh (image Docker, voir docs/DOCKER.md).
#
# Lancé en root (cas habituel) : donne le volume /donnees au compte
# PUID:PGID (et /telechargements s'il est vide ; un dossier déjà rempli du
# NAS n'est jamais modifié), puis se relance sous ce compte.
# Lancé directement sous un autre compte (« user: » de Docker) : tel quel.
#
# Sous le compte du service : journal dans $VELDRA_JOURNAL (lu par
# l'application, recopié vers « docker logs »), et relance du service quand
# il le demande (code 75 : réglages appliqués, redémarrage depuis l'appli).
set -eu

PUID="${PUID:-1000}"
PGID="${PGID:-1000}"
DONNEES="${XDG_DATA_HOME:-/donnees}"
TELECHARGEMENTS="${VELDRA_TELECHARGEMENTS:-/telechargements}"
JOURNAL="${VELDRA_JOURNAL:-$DONNEES/journal.log}"

nombre() {
    case "$1" in
        '' | *[!0-9]*) echo "veldra-docker : $2 doit être un nombre (reçu : « $1 »)" >&2; exit 2 ;;
    esac
}

if [ "${1:-}" != "--service" ] && [ "$(id -u)" = 0 ]; then
    nombre "$PUID" PUID
    nombre "$PGID" PGID
    if [ "$PUID" = 0 ] || [ "$PGID" = 0 ]; then
        echo "veldra-docker : PUID et PGID ne peuvent pas valoir 0 (root)." >&2
        exit 2
    fi
    mkdir -p "$DONNEES" "$TELECHARGEMENTS"
    if [ "$(stat -c %u:%g "$DONNEES")" != "$PUID:$PGID" ]; then
        chown -R "$PUID:$PGID" "$DONNEES" 2>/dev/null \
            || echo "veldra-docker : impossible de donner $DONNEES à $PUID:$PGID (droits du volume ?)" >&2
    fi
    # Identité et clés du service : lisibles par son compte seul.
    chmod 700 "$DONNEES" 2>/dev/null || true
    if [ -z "$(ls -A "$TELECHARGEMENTS")" ]; then
        chown "$PUID:$PGID" "$TELECHARGEMENTS" 2>/dev/null || true
    fi
    exec setpriv --reuid="$PUID" --regid="$PGID" --clear-groups \
        --inh-caps=-all --bounding-set=-all --no-new-privs \
        env HOME="$DONNEES" "$0" --service
fi

umask "${UMASK:-022}"
mkdir -p "$DONNEES" "$TELECHARGEMENTS"
if [ ! -w "$TELECHARGEMENTS" ]; then
    echo "veldra-docker : $TELECHARGEMENTS n'est pas modifiable par le compte $(id -u):$(id -g) : réglez PUID/PGID sur le propriétaire du dossier du NAS." >&2
fi
# Journal gardé petit : l'ancien est mis de côté au-delà de 5 Mo.
if [ -f "$JOURNAL" ] && [ "$(stat -c %s "$JOURNAL")" -gt 5242880 ]; then
    mv -f "$JOURNAL" "$JOURNAL.1"
fi
touch "$JOURNAL"
# « docker logs » montre le même journal.
tail -n 0 -F "$JOURNAL" 2>/dev/null &

while :; do
    code=0
    /usr/local/bin/veldrad run >>"$JOURNAL" 2>&1 || code=$?
    if [ "$code" -ne 75 ]; then
        echo "veldra-docker : le service s'est arrêté (code $code)." >>"$JOURNAL"
        sleep 1
        exit "$code"
    fi
    echo "veldra-docker : redémarrage du service…" >>"$JOURNAL"
    sleep 1
done
