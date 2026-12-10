#!/usr/bin/env bash
# Real Linux (stage 7 of the test chain, see tools/chain/README.md).
#
# On real Debian 13 and Ubuntu 24.04 systems (containers, one after the
# other), what a Linux user does:
#   1. installs the latest published .deb with apt (real dependencies);
#      neither the app nor the service misses a library (ldd);
#   2. starts the installed service: the API answers;
#   3. updates to the candidate (binaries replaced, as the automatic update
#      does): the candidate runs, on the same data (settings and API token
#      kept), and the candidate app finds all its libraries.
# Steps 2 and 3 run on the chain's private network (nothing published).
#
# Usage: tools/chain/linux.sh <folder with the candidate veldra, veldrad and veldra-e2e>
# DISTROS (default "debian:trixie ubuntu:24.04"), RELEASE (default: latest).
BIN="${1:?folder with the candidate veldra, veldrad and veldra-e2e}"
DISTROS="${DISTROS:-debian:trixie ubuntu:24.04}"
# shellcheck source=tools/chain/lib.sh
. "$(dirname "$0")/lib.sh"

[ -x "$BIN/veldra" ] || { log "missing: $BIN/veldra (the candidate app)"; exit 1; }
api="https://api.github.com/repos/veldra-opensource/veldra-mesh/releases"
if [ -n "${RELEASE:-}" ]; then api="$api/tags/$RELEASE"; else api="$api/latest"; fi
release="$(curl -fsSL -H 'User-Agent: veldra-chain' "$api")"
TAG="$(echo "$release" | jq -r .tag_name)"
DEB_URL="$(echo "$release" | jq -r '.assets[] | select(.name | endswith("_amd64.deb")) | .browser_download_url')"
[ -n "$DEB_URL" ] || { log "no .deb in release $TAG"; exit 1; }
lab_up
curl -fsSL -o "$WORK/veldra-mesh.deb" "$DEB_URL"
log "Published release: $TAG ($(basename "$DEB_URL"))"
COMMIT="$(git -c safe.directory="*" -C "$REPO" rev-parse --short=12 HEAD 2>/dev/null || true)"

check_distro() {
    local image="$1" c
    c="linux-$(echo "$image" | tr ':.' '--')"
    EXTRA_CONTAINERS+=("$c")
    docker rm -f "$c" >/dev/null 2>&1 || true
    docker run -d --name "$c" -v "$WORK:/chain:ro" "$image" sleep infinity >/dev/null
    log "--- $image"
    x() { docker exec "$c" sh -c "$1"; }
    xu() { docker exec -u tester -e HOME=/home/tester "$c" sh -c "$1"; }

    # 1. Install with apt (Internet: default network for this step only).
    if x 'export DEBIAN_FRONTEND=noninteractive; apt-get update -qq && apt-get install -y -qq /chain/veldra-mesh.deb' >"$WORK/apt-$c.log" 2>&1; then
        ok "$image: $TAG installed with apt"
    else
        tail -n 20 "$WORK/apt-$c.log"; fail "$image: apt cannot install $TAG"; return
    fi
    local app service
    app="$(x 'command -v veldra || dpkg -L veldra-mesh | grep -E "/bin/veldra$" | head -n1')"
    service="$(x 'command -v veldrad || dpkg -L veldra-mesh | grep -E "/bin/veldrad$" | head -n1')"
    if [ -z "$app" ] || [ -z "$service" ]; then
        fail "$image: veldra or veldrad not installed ($app / $service)"; return
    fi
    missing="$(x "ldd '$app' '$service' | grep 'not found' || true")"
    if [ -z "$missing" ]; then ok "$image: no missing library"; else fail "$image: missing libraries: $missing"; fi

    # 2. Start the installed service, cut off from the Internet from now on.
    docker network disconnect bridge "$c"
    docker network connect "$NET" "$c"
    x 'useradd -m tester'
    docker cp "$BIN/veldra-e2e" "$c:/usr/local/bin/veldra-e2e"
    xu "nohup '$service' run >/home/tester/veldrad.log 2>&1 &"
    if xu 'veldra-e2e wait-ready 180'; then
        ok "$image: the installed service answers ($(xu 'veldra-e2e api GET /v1/maj' | jq -r '"build \(.build), commit \(.commit)"'))"
    else
        fail "$image: the installed service does not start"; x 'tail -n 30 /home/tester/veldrad.log'; return
    fi
    settings="$(xu 'veldra-e2e api GET /v1/settings' | jq -c '.max_active_downloads = 7')"
    xu "veldra-e2e api PUT /v1/settings '$settings'" >/dev/null
    token="$(xu 'cat ~/.local/share/org.veldra.app/api-token')"
    xu 'veldra-e2e api POST /v1/arret {}' >/dev/null || true
    sleep 3

    # 3. Update to the candidate.
    docker cp "$BIN/veldrad" "$c:$service"
    docker cp "$BIN/veldra" "$c:$app"
    xu "nohup '$service' run >/home/tester/veldrad.log 2>&1 &"
    if xu 'veldra-e2e wait-ready 180'; then
        got="$(xu 'veldra-e2e api GET /v1/maj' | jq -r .commit)"
        if [ -z "$COMMIT" ] || [ "${COMMIT#"$got"}" != "$COMMIT" ] || [ "${got#"$COMMIT"}" != "$got" ]; then
            ok "$image: the candidate runs (commit $got)"
        else
            fail "$image: unexpected commit after the update: $got (expected $COMMIT)"
        fi
    else
        fail "$image: the candidate does not start"; x 'tail -n 30 /home/tester/veldrad.log'; return
    fi
    if [ "$(xu 'veldra-e2e api GET /v1/settings' | jq .max_active_downloads)" = 7 ]; then
        ok "$image: settings kept"
    else
        fail "$image: settings lost by the update"
    fi
    if [ "$(xu 'cat ~/.local/share/org.veldra.app/api-token')" = "$token" ]; then
        ok "$image: API token kept"
    else
        fail "$image: API token changed"
    fi
    missing="$(x "ldd '$app' | grep 'not found' || true")"
    if [ -z "$missing" ]; then ok "$image: candidate app, no missing library"; else fail "$image: candidate app misses: $missing"; fi
    docker rm -f "$c" >/dev/null
}

for d in $DISTROS; do check_distro "$d"; done
finish "Real Linux"
