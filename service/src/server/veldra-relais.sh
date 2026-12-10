#!/bin/sh
# Veldra Mesh relay: installation and control on a Debian/Ubuntu server.
#
# This script is sent by the Veldra Mesh application (Settings › Server)
# over SSH; there is no web interface. Once installed, it becomes the
# "veldra-relais" command that the application then calls by itself.
#
#   veldra-relais installer <binaire>   installs (or updates) veldrad and the service
#   veldra-relais etat                  relay state (JSON)
#   veldra-relais config                reads the settings (JSON) from standard input
#   veldra-relais journal [lignes]      end of the log
#   veldra-relais torznab [action]      relay Torznab: etat, cle, lan-oui, lan-non
#   veldra-relais demarrer|arreter|redemarrer|seance
#   veldra-relais maj verifier|installer|precedente
#   veldra-relais cle-export | cle-import   (server key, JSON on input/output)
#   veldra-relais compte   (web page account, JSON on input)
#   veldra-relais page-web (turns the web page on/off, JSON on input)
#   veldra-relais desinstaller [--donnees]
#
# As root: system user "veldra-relais", system service.
# Otherwise: everything stays in the user's account (user systemd
# service, kept running after logout by "linger").
set -eu

UNIT=veldra-relais
if [ "$(id -u)" = 0 ]; then
    MODE=systeme
    RUSER=veldra-relais
    DIR=/opt/veldra-relais
    RHOME=/var/lib/veldra-relais
    BIN=/usr/local/bin/veldra-relais
    UNIT_FILE=/etc/systemd/system/$UNIT.service
    # Log in a root-owned folder: the relay account cannot slip
    # a symbolic link in there (systemd and this script open it as root).
    LOG_DIR=/var/log/veldra-relais
else
    MODE=utilisateur
    RUSER=$(id -un)
    DIR=$HOME/.local/share/veldra-relais
    RHOME=$HOME
    BIN=$HOME/.local/bin/veldra-relais
    UNIT_FILE=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/$UNIT.service
    export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
    LOG_DIR=$DIR
fi
LOG=$LOG_DIR/relais.log
LOG_MAX=5000000

etape() { printf 'ETAPE %s\n' "$*"; }
echec() { printf 'ERREUR %s\n' "$*" >&2; exit 1; }

ctl() {
    if [ "$MODE" = systeme ]; then systemctl "$@"; else systemctl --user "$@"; fi
}

# veldrad launched under the relay account (same files as the service).
veldrad() {
    if [ "$MODE" = systeme ]; then
        runuser -u "$RUSER" -- env HOME="$RHOME" VELDRA_RELAIS=1 "$DIR/veldrad" "$@"
    else
        VELDRA_RELAIS=1 "$DIR/veldrad" "$@"
    fi
}

raccourcir_journal() {
    [ -f "$LOG" ] && [ ! -L "$LOG" ] || return 0
    if [ "$(wc -c < "$LOG")" -gt "$LOG_MAX" ]; then
        garde=$(tail -c 1000000 "$LOG") && printf '%s\n' "$garde" > "$LOG"
    fi
}

# Opens the ports in ufw if it is active (root only).
ouvrir_ports() {
    [ "$MODE" = systeme ] || return 0
    command -v ufw > /dev/null 2>&1 || return 0
    ufw status 2> /dev/null | grep -q "Status: active" || return 0
    set -- $1
    [ $# -eq 3 ] || return 0
    ufw allow "$1/tcp" > /dev/null && ufw allow "$2/tcp" > /dev/null && ufw allow "$3/udp" > /dev/null \
        && etape "Ports $1/tcp, $2/tcp et $3/udp ouverts dans ufw"
    # Iroh: direct connections (UDP of the listings port) and relay
    # address discovery (listings port + 5).
    ufw allow "$1/udp" > /dev/null && ufw allow "$(($1 + 5))/udp" > /dev/null \
        && etape "Ports Iroh $1/udp et $(($1 + 5))/udp ouverts dans ufw"
}

# Server web page (port $1, access $2), if ufw is active (root
# only): "public" opens the port (HTTPS); "reseau" opens it
# only to local networks and Tailscale; "tunnel" or off removes these
# rules. In "reseau", the service refuses non-local addresses
# anyway; in "tunnel", it only listens on 127.0.0.1.
pare_feu_page_web() {
    [ "$MODE" = systeme ] || return 0
    command -v ufw > /dev/null 2>&1 || return 0
    ufw status 2> /dev/null | grep -q "Status: active" || return 0
    [ -n "${1:-}" ] || return 0
    for reseau in 10.0.0.0/8 172.16.0.0/12 192.168.0.0/16 100.64.0.0/10; do
        if [ "${2:-}" = reseau ]; then
            ufw allow from "$reseau" to any port "$1" proto tcp > /dev/null || true
        else
            ufw delete allow from "$reseau" to any port "$1" proto tcp > /dev/null 2>&1 || true
        fi
    done
    case "${2:-}" in
        public)
            ufw allow "$1/tcp" > /dev/null || true
            etape "Page web : port $1/tcp ouvert dans ufw (HTTPS)"
            ;;
        reseau)
            ufw delete allow "$1/tcp" > /dev/null 2>&1 || true
            etape "Page web : port $1/tcp ouvert dans ufw aux réseaux locaux et à Tailscale seulement"
            ;;
        *) ufw delete allow "$1/tcp" > /dev/null 2>&1 || true ;;
    esac
}

# Keeps the user service on after the SSH logout. The
# password, if given, arrives on standard input (never as an argument).
garder_allume() {
    [ "$MODE" = utilisateur ] || return 0
    command -v loginctl > /dev/null 2>&1 || { etape "AVERTISSEMENT loginctl absent"; return 0; }
    if loginctl show-user "$RUSER" -p Linger 2> /dev/null | grep -q yes; then return 0; fi
    loginctl enable-linger "$RUSER" 2> /dev/null && return 0
    if command -v sudo > /dev/null 2>&1; then
        sudo -n loginctl enable-linger "$RUSER" 2> /dev/null && return 0
        if [ "${RELAIS_MDP_STDIN:-0}" = 1 ] && IFS= read -r mdp; then
            printf '%s\n' "$mdp" | sudo -S -p '' loginctl enable-linger "$RUSER" 2> /dev/null && return 0
        fi
    fi
    etape "AVERTISSEMENT linger"
}

ecrire_service() {
    mkdir -p "$(dirname "$UNIT_FILE")"
    if [ "$MODE" = systeme ]; then
        cible=multi-user.target
        compte="User=$RUSER
Environment=HOME=$RHOME"
    else
        cible=default.target
        compte=""
    fi
    cat > "$UNIT_FILE" <<UNIT
[Unit]
Description=Relais Veldra Mesh
After=network-online.target
Wants=network-online.target

[Service]
$compte
Environment=VELDRA_RELAIS=1
ExecStart=$DIR/veldrad run
Restart=always
RestartSec=5
Nice=5
StandardOutput=append:$LOG
StandardError=append:$LOG

[Install]
WantedBy=$cible
UNIT
}

verifier_binaire() {
    [ -f "$1" ] || echec "fichier envoyé introuvable"
    chmod 755 "$1"
    sortie=$("$1" build-id 2>&1) || echec "ce serveur ne peut pas lancer veldrad : $sortie"
    etape "Version $sortie vérifiée sur ce serveur"
}

installer() {
    binaire=$1
    command -v systemctl > /dev/null 2>&1 || echec "systemd est requis (Debian, Ubuntu…)"
    etape "Installation en mode $MODE"
    verifier_binaire "$binaire"
    if [ "$MODE" = systeme ]; then
        if ! id "$RUSER" > /dev/null 2>&1; then
            useradd --system --home-dir "$RHOME" --create-home --shell /usr/sbin/nologin "$RUSER"
            etape "Compte système $RUSER créé"
        fi
        mkdir -p "$RHOME"
        chown "$RUSER:" "$RHOME"
    fi
    if ctl is-active --quiet "$UNIT" 2> /dev/null; then ctl stop "$UNIT" || true; fi
    mkdir -p "$DIR" "$(dirname "$BIN")"
    mv -f "$binaire" "$DIR/veldrad"
    cp "$0" "$BIN.tmp" && chmod 755 "$BIN.tmp" && mv -f "$BIN.tmp" "$BIN"
    [ "$0" = "$BIN" ] || rm -f "$0"
    if [ "$MODE" = systeme ]; then
        mkdir -p "$LOG_DIR"
        chown root:root "$LOG_DIR"
        chmod 755 "$LOG_DIR"
    fi
    touch "$LOG"
    # The relay updates itself over the network: its folder belongs to it.
    if [ "$MODE" = systeme ]; then chown -R "$RUSER:" "$DIR"; fi
    etape "Fichiers installés dans $DIR"
    ecrire_service
    garder_allume
    ctl daemon-reload
    ctl enable --now "$UNIT" > /dev/null 2>&1 || ctl enable --now "$UNIT"
    etape "Service $UNIT démarré"
    ouvrir_ports "$(veldrad relais-ports 2> /dev/null || true)"
    echo OK
}

desinstaller() {
    ctl disable --now "$UNIT" > /dev/null 2>&1 || true
    rm -f "$UNIT_FILE"
    ctl daemon-reload || true
    if [ "${1:-}" = --donnees ]; then
        if [ "$MODE" = systeme ]; then
            userdel -r "$RUSER" 2> /dev/null || rm -rf "$RHOME"
        else
            rm -rf "$HOME/.local/share/org.veldra.app"
        fi
        etape "Données du relais supprimées"
    fi
    rm -rf "$DIR"
    if [ "$MODE" = systeme ]; then rm -rf "$LOG_DIR"; fi
    rm -f "$BIN"
    etape "Relais désinstallé"
    echo OK
}

commande=${1:-etat}
[ $# -gt 0 ] && shift
case "$commande" in
    installer) [ $# -ge 1 ] || echec "binaire manquant"; installer "$1" ;;
    etat)
        raccourcir_journal
        actif=$(ctl is-active "$UNIT" 2> /dev/null || true)
        veldrad relais-etat "$MODE" "${actif:-inconnu}"
        ;;
    config)
        ports=$(veldrad relais-config)
        ctl restart "$UNIT"
        ouvrir_ports "$ports"
        echo OK
        ;;
    journal) tail -n "${1:-200}" "$LOG" 2> /dev/null || true ;;
    torznab)
        case "${1:-etat}" in
            etat | cle | lan-oui | lan-non) veldrad relais-torznab "${1:-etat}" ;;
            *) echec "action Torznab inconnue" ;;
        esac
        ;;
    seance) veldrad relais-seance ;;
    cle-export) veldrad relais-cle-export ;;
    compte) veldrad relais-compte ;;
    page-web)
        reponse=$(veldrad relais-page-web)
        pare_feu_page_web $reponse
        ctl restart "$UNIT"
        echo OK
        ;;
    cle-import)
        veldrad relais-cle-import
        ctl restart "$UNIT"
        ;;
    maj)
        case "${1:-}" in
            verifier | installer | precedente) veldrad relais-maj "$1" ;;
            *) echec "action de mise à jour inconnue" ;;
        esac
        ;;
    demarrer) ctl start "$UNIT"; echo OK ;;
    arreter) ctl stop "$UNIT"; echo OK ;;
    redemarrer) ctl restart "$UNIT"; echo OK ;;
    desinstaller) desinstaller "${1:-}" ;;
    *) echec "commande inconnue : $commande" ;;
esac
