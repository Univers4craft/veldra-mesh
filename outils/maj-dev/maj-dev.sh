#!/usr/bin/env bash
# Mise à jour automatique du PC de développement : récupère la dernière
# version publiée sur la branche suivie, la compile et la teste dans un
# dossier à part, puis seulement si tout passe, l'installe et relance le
# service et l'application. Une version qui échoue n'est jamais installée.
#
# Ce script n'installe que sur CE PC. Il ne publie rien : les mises à jour
# des autres utilisateurs sont compilées et signées sur GitHub, après
# validation du créateur (voir docs/MISES-A-JOUR.md). L'ancien envoi
# automatique du paquet Windows (paquet-windows.sh) est supprimé, et le
# dossier maj/a-publier qu'il remplissait est vidé.
#
# Réglages (variables d'environnement, voir veldra-maj-dev.service) :
#   VELDRA_CODE    dossier du code (clone git)
#   VELDRA_REMOTE  nom du dépôt distant (défaut : origin)
#   VELDRA_BRANCH  branche suivie (défaut : main)
#   VELDRA_QUAND   ferme (défaut) : seulement quand l'application est
#                  fermée ; nuit : entre 3 h et 6 h ; toujours : tout de suite
set -euo pipefail

# Compilation en arrière-plan : priorité basse (processeur et disque) et
# deux tâches à la fois, pour que le PC et le service restent fluides.
renice -n 19 $$ >/dev/null 2>&1 || true
ionice -c 3 -p $$ >/dev/null 2>&1 || true
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"

CODE="${VELDRA_CODE:?VELDRA_CODE manquant}"
REMOTE="${VELDRA_REMOTE:-origin}"
BRANCH="${VELDRA_BRANCH:-main}"
LOG_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/veldra-maj-dev"
mkdir -p "$LOG_DIR"
exec 9>"$LOG_DIR/verrou"
flock -n 9 || exit 0   # une mise à jour tourne déjà

# Vrai si la fenêtre de Veldra Mesh est ouverte. L'icône de la barre
# (`veldra --barre`) tourne en permanence : elle ne compte pas, et repart
# seule sur la nouvelle version une fois celle-ci installée.
fenetre_ouverte() {
    local pid
    for pid in $(pgrep -x veldra 2>/dev/null); do
        tr '\0' '\n' <"/proc/$pid/cmdline" 2>/dev/null | grep -qx -- '--barre' || return 0
    done
    return 1
}

# Une installation redémarre le service : pas pendant qu'on s'en sert.
case "${VELDRA_QUAND:-ferme}" in
    toujours) ;;
    nuit) hour=$((10#$(date +%H))); { [ "$hour" -ge 3 ] && [ "$hour" -lt 6 ]; } || exit 0 ;;
    *) fenetre_ouverte && exit 0 ;;
esac

# Installe la version déjà compilée en release (menu des applications) ; le
# service redémarre sur la nouvelle version.
installer() {
    rm -f "$LOG_DIR/a-installer"
    "$CODE/outils/linux/installer.sh" "$CODE/target/release" >>"$1" 2>&1 || systemctl --user restart veldrad
}

# La fenêtre a pu s'ouvrir pendant la compilation : on revérifie juste
# avant d'installer, et sinon on garde l'installation pour un prochain passage.
reporter_si_ouverte() {
    if [ "${VELDRA_QUAND:-ferme}" = ferme ] && fenetre_ouverte; then
        echo "$1" >"$LOG_DIR/a-installer"
        echo "$(date -Is) : fenêtre ouverte, installation reportée" | tee -a "$2"
        exit 0
    fi
}

cd "$CODE"
rm -rf "${XDG_DATA_HOME:-$HOME/.local/share}/org.veldra.app/maj/a-publier"
git fetch --quiet "$REMOTE" "$BRANCH"
NEW="$(git rev-parse FETCH_HEAD)"
OLD="$(git rev-parse HEAD)"
# Version compilée mais pas installée (fenêtre ouverte à ce moment-là).
if [ "$NEW" = "$OLD" ] && [ "$(cat "$LOG_DIR/a-installer" 2>/dev/null)" = "$OLD" ]; then
    case "${VELDRA_QUAND:-ferme}" in
        nuit) hour=$((10#$(date +%H))); { [ "$hour" -ge 3 ] && [ "$hour" -lt 6 ]; } || exit 0 ;;
        toujours) ;;
        *) fenetre_ouverte && exit 0 ;;
    esac
    installer "$LOG_DIR/${OLD:0:7}.log"
    echo "$(date -Is) : installée (reportée)" | tee -a "$LOG_DIR/${OLD:0:7}.log"
    exit 0
fi
[ "$NEW" = "$OLD" ] && exit 0
[ "$(cat "$LOG_DIR/refusee" 2>/dev/null)" = "$NEW" ] && exit 0

LOG="$LOG_DIR/${NEW:0:7}.log"
echo "$(date -Is) : $OLD → $NEW" | tee "$LOG"

# Essai dans un arbre de travail et un dossier de compilation séparés : ni le
# code ni les binaires installés ne sont touchés.
TRY="$LOG_DIR/essai"
git worktree remove --force "$TRY" 2>/dev/null || true
git worktree add --quiet --detach "$TRY" "$NEW"
if ! ( cd "$TRY" \
        && CARGO_TARGET_DIR="$LOG_DIR/target" cargo build --quiet \
        && CARGO_TARGET_DIR="$LOG_DIR/target" cargo test --quiet --workspace \
        && node app/ui/tests/i18n-check.mjs ) >>"$LOG" 2>&1; then
    echo "$NEW" >"$LOG_DIR/refusee"
    echo "$(date -Is) : version refusée (voir $LOG)" | tee -a "$LOG"
    git worktree remove --force "$TRY" || true
    exit 1
fi
git worktree remove --force "$TRY"

# Installation : sauvegarde, version, binaires, redémarrage.
git branch --force "avant-${NEW:0:7}" "$OLD"
git checkout --quiet -B "$BRANCH" "$NEW"
cargo build --quiet >>"$LOG" 2>&1
# Version installée (menu des applications) : compilée en release, puis
# installée pour l'utilisateur ; le service redémarre sur la nouvelle version.
if cargo build --quiet --release >>"$LOG" 2>&1; then
    reporter_si_ouverte "$NEW" "$LOG"
    installer "$LOG"
else
    systemctl --user restart veldrad
fi
# L'application ouverte n'est pas coupée : elle voit la nouvelle version
# installée et demande elle-même si elle peut redémarrer.
echo "$(date -Is) : installée" | tee -a "$LOG"

# Ce script se met lui-même à jour avec la version installée.
install -m755 "$CODE/outils/maj-dev/maj-dev.sh" "$HOME/.local/bin/veldra-maj-dev" 2>/dev/null || true
