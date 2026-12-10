# Shared helpers of the Linux stages of the test chain (mesh, interface,
# load): veldrad nodes in Docker containers on a private network cut off from
# the Internet. Sourced by tools/chain/*.sh, never run alone.
#
# Nothing a node publishes can reach the real mesh: the network has no NAT,
# and an iptables DOCKER-USER rule drops every packet that leaves it (only
# local broadcasts, used by local network discovery, are let through).
#
# Expects BIN (folder with veldrad and veldra-e2e). Optional: BASE (base
# image), KEEP=1 (leave the containers for inspection).

set -euo pipefail

CHAIN_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$CHAIN_DIR/../.." && pwd)"
BASE="${BASE:-debian:trixie-slim}"
NET=veldra-e2e
SUBNET=172.30.77.0/24
IMAGE=veldra-mesh-e2e
WORK="$(mktemp -d /tmp/veldra-chain.XXXXXX)"
SUDO=""
[ "$(id -u)" = 0 ] || SUDO="sudo -n"
FAILED=0
NODES_STARTED=()
# Other containers started on the network (removed at the end).
EXTRA_CONTAINERS=()

log() { printf '%s  %s\n' "$(date +%H:%M:%S)" "$*"; }
ok() { log "OK      $*"; }
fail() { log "FAILED  $*"; FAILED=1; }

# Runs the test client in node $1 (as the service's account).
e2e() { local n="$1"; shift; docker exec -u 1000 "node$n" veldra-e2e "$@"; }

# Repeats "$@" every 5 s until it succeeds, for at most $1 seconds.
wait_for() {
    local secs="$1"; shift
    local end=$((SECONDS + secs))
    until "$@" >/dev/null 2>&1; do
        [ "$SECONDS" -lt "$end" ] || return 1
        sleep 5
    done
}

lab_down() {
    if [ "${KEEP:-}" != 1 ]; then
        for n in "${NODES_STARTED[@]}"; do docker rm -f "node$n" >/dev/null 2>&1 || true; done
        for c in "${EXTRA_CONTAINERS[@]}"; do docker rm -f "$c" >/dev/null 2>&1 || true; done
        docker network rm "$NET" >/dev/null 2>&1 || true
    fi
    $SUDO iptables -D DOCKER-USER -s "$SUBNET" -d 255.255.255.255 -j ACCEPT 2>/dev/null || true
    $SUDO iptables -D DOCKER-USER -s "$SUBNET" ! -d "$SUBNET" -j DROP 2>/dev/null || true
    rm -rf "$WORK" 2>/dev/null || $SUDO rm -rf "$WORK" || true
}

# Test image (binaries given + the real Docker launcher) and private network.
lab_up() {
    trap lab_down EXIT
    log "Image from $BIN"
    mkdir -p "$WORK/image"
    cp "$BIN/veldrad" "$BIN/veldra-e2e" "$WORK/image/"
    cp "$REPO/outils/docker/veldra-docker.sh" "$CHAIN_DIR/image/Dockerfile" "$WORK/image/"
    cp /etc/ssl/certs/ca-certificates.crt "$WORK/image/"
    docker build -q --build-arg BASE="$BASE" -t "$IMAGE" "$WORK/image" >/dev/null
    docker ps -aq --filter name='^node[0-9]+$' | xargs -r docker rm -f >/dev/null
    docker network rm "$NET" >/dev/null 2>&1 || true
    docker network create --subnet "$SUBNET" \
        -o com.docker.network.bridge.enable_ip_masquerade=false "$NET" >/dev/null
    $SUDO iptables -I DOCKER-USER -s "$SUBNET" ! -d "$SUBNET" -j DROP
    $SUDO iptables -I DOCKER-USER -s "$SUBNET" -d 255.255.255.255 -j ACCEPT
}

# Data folder of node $1 on this machine (/donnees/org.veldra.app in the
# container, see veldra_core::paths): files can be put there before the node
# starts (catalogue…).
node_data() { mkdir -p "$WORK/n$1/donnees/org.veldra.app"; echo "$WORK/n$1/donnees/org.veldra.app"; }
node_shares() { mkdir -p "$WORK/n$1/partages"; echo "$WORK/n$1/partages"; }

# Starts node $1; extra arguments go to "docker run" (before the image).
start_node() {
    local n="$1"; shift
    local data shares
    node_data "$n" >/dev/null
    data="$WORK/n$n/donnees"; shares="$(node_shares "$n")"
    chown -R 1000:1000 "$data" "$shares" 2>/dev/null || $SUDO chown -R 1000:1000 "$data" "$shares"
    docker run -d --init --name "node$n" --hostname "node$n" --network "$NET" \
        -v "$data:/donnees" -v "$shares:/partages" "$@" "$IMAGE" >/dev/null
    NODES_STARTED+=("$n")
}

container_ip() { docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$1"; }
node_ip() { container_ip "node$1"; }

dump_logs() {
    for n in "${NODES_STARTED[@]}"; do
        log "--- journal of node$n (end)"
        docker exec "node$n" tail -n 40 /donnees/journal.log 2>/dev/null || docker logs --tail 40 "node$n" 2>&1 || true
    done
}

# Final verdict of a stage ($1 = its name).
finish() {
    if [ "$FAILED" = 0 ]; then
        log "$1: all green."
    else
        dump_logs
        log "$1: FAILED."
        exit 1
    fi
}
