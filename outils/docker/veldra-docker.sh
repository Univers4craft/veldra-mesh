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

# Mises à jour du serveur (indépendantes de l'application) : le service
# installe les versions signées dans $VELDRA_INSTALL_DIR (sur le volume
# /donnees, il garde donc sa version d'un redémarrage du conteneur à
# l'autre). On lance celle-ci si elle est au moins aussi récente que celle de
# l'image ; sinon (image mise à jour par « docker compose pull »), celle de
# l'image. Une version qui s'arrête en erreur trois fois de suite dans la
# minute est mise de côté (.refusee) : retour à la version précédente.
IMAGE_BIN=/usr/local/bin/veldrad
MAJ_BIN="${VELDRA_INSTALL_DIR:-$DONNEES/bin}/veldrad"
echecs=0

choisir() {
    if [ -x "$MAJ_BIN" ]; then
        maj=$("$MAJ_BIN" build-id 2>/dev/null || echo 0)
        image=$("$IMAGE_BIN" build-id 2>/dev/null || echo 0)
        case "$maj" in '' | *[!0-9]*) maj=0 ;; esac
        case "$image" in '' | *[!0-9]*) image=0 ;; esac
        if [ "$maj" -ge "$image" ] && [ "$maj" -gt 0 ]; then
            echo "$MAJ_BIN"
            return
        fi
    fi
    echo "$IMAGE_BIN"
}

while :; do
    bin=$(choisir)
    debut=$(date +%s)
    code=0
    "$bin" run >>"$JOURNAL" 2>&1 || code=$?
    if [ "$code" -eq 75 ]; then
        echecs=0
        echo "veldra-docker : redémarrage du service…" >>"$JOURNAL"
        sleep 1
        continue
    fi
    if [ "$bin" = "$MAJ_BIN" ] && [ $(( $(date +%s) - debut )) -lt 60 ] && [ "$code" -ne 0 ]; then
        echecs=$((echecs + 1))
        if [ "$echecs" -ge 3 ]; then
            echo "veldra-docker : la version installée par mise à jour ne démarre pas (code $code) : retour à la version précédente." >>"$JOURNAL"
            if [ -x "$MAJ_BIN.precedent" ]; then
                mv -f "$MAJ_BIN" "$MAJ_BIN.refusee"
                mv -f "$MAJ_BIN.precedent" "$MAJ_BIN"
            else
                mv -f "$MAJ_BIN" "$MAJ_BIN.refusee"
            fi
            echecs=0
        fi
        sleep 2
        continue
    fi
    echo "veldra-docker : le service s'est arrêté (code $code)." >>"$JOURNAL"
    sleep 1
    exit "$code"
done
