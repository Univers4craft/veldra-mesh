#!/usr/bin/env bash
# Linux side of the test chain, in WSL (Ubuntu 24.04) on the Windows test
# machine. Called by .forgejo/workflows/chain.yml from the Windows runner, so
# that the whole chain runs on one runner, one stage at a time:
#   wsl -d Ubuntu-24.04 -u root -- bash <code>/tools/chain/wsl.sh <step> <code>
#
# Steps:
#   setup     installs what the stages need (Docker, jq, Node.js, Chromium's libraries)
#   fetch     fetches the commit to test into /home/ci/chain/code (needs
#             CHAIN_URL, CHAIN_REF and JETON in the environment)
#   build     builds veldrad, veldra-e2e (release) and the app (debug) as the
#             "ci" account, then the test catalogues (3,000 and 100,000 listings)
#   mesh | ui | load | prowlarr | linux   one stage (see tools/chain/README.md)
set -euo pipefail

STEP="${1:?step}"
HOME_CI=/home/ci
# CHAIN_ROOT: another folder for the visual test (.forgejo/workflows/visual.yml),
# so it never mixes its code and binaries with a chain run in progress.
ROOT="${CHAIN_ROOT:-$HOME_CI/chain}"
CODE="$ROOT/code"
BIN="$ROOT/bin"
NODE_VERSION=v22.22.0

as_ci() { su - ci -c "$1"; }

case "$STEP" in
setup)
    export DEBIAN_FRONTEND=noninteractive
    need=()
    command -v docker >/dev/null || need+=(docker.io)
    command -v jq >/dev/null || need+=(jq)
    command -v iptables >/dev/null || need+=(iptables)
    if [ "${#need[@]}" -gt 0 ]; then
        apt-get update -qq
        apt-get install -y -qq "${need[@]}"
    fi
    systemctl enable --now docker >/dev/null 2>&1 || service docker start
    docker info --format 'Docker {{.ServerVersion}}'
    if ! node --version 2>/dev/null | grep -q '^v2[2-9]'; then
        curl -fsSL "https://nodejs.org/dist/$NODE_VERSION/node-$NODE_VERSION-linux-x64.tar.xz" \
            | tar -xJ -C /opt
        ln -sfn "/opt/node-$NODE_VERSION-linux-x64" /opt/node
        for b in node npm npx; do ln -sfn "/opt/node/bin/$b" "/usr/local/bin/$b"; done
    fi
    echo "Node.js $(node --version)"
    # Chromium's system libraries (Playwright downloads Chromium itself).
    if [ ! -e "$ROOT/.chromium-deps" ]; then
        mkdir -p "$ROOT"
        (cd /tmp && npx -y playwright@1.63.0 install-deps chromium >/dev/null)
        touch "$ROOT/.chromium-deps"
    fi
    ;;
fetch)
    # The stages run as root and leave root-owned files in the code folder
    # (node_modules, screenshots): cleared here as root, not as ci.
    rm -rf "$CODE"
    install -d -o ci -g ci "$ROOT"
    chown -R ci:ci "$ROOT"
    as_ci "set -eu
        git init -q '$CODE' && cd '$CODE'
        git -c http.extraHeader='Authorization: token $JETON' fetch -q --depth=1 '$CHAIN_URL' '$CHAIN_REF'
        git checkout -q --force FETCH_HEAD
        echo \"Commit tested: \$(git rev-parse HEAD)\""
    ;;
build)
    as_ci "set -eu
        cd '$CODE'
        export CARGO_TARGET_DIR=$HOME_CI/target-veldra CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0
        [ -x /usr/local/bin/sccache ] && export RUSTC_WRAPPER=/usr/local/bin/sccache SCCACHE_CACHE_SIZE=8G
        cargo build --release --locked -p veldrad -p veldra-e2e
        rm -rf '$BIN' && mkdir -p '$BIN'
        cp \$CARGO_TARGET_DIR/release/veldrad \$CARGO_TARGET_DIR/release/veldra-e2e '$BIN/'
        # CHAIN_LIGHT=1 (visual test): no app, no 100,000-listing catalogue.
        sizes='3000'
        if [ '${CHAIN_LIGHT:-0}' != 1 ]; then
            cargo build --locked -p veldra
            cp \$CARGO_TARGET_DIR/debug/veldra '$BIN/'
            sizes='3000 100000'
        fi
        for n in \$sizes; do
            rm -rf '$ROOT'/catalogue-\$n
            VELDRA_LOAD_DB='$ROOT'/catalogue-\$n/catalogue.sqlite3 VELDRA_LOAD_COUNT=\$n \
                cargo test --release --locked -p veldrad fill_catalogue_for_load_check -- --ignored --nocapture \
                | grep 'load:' | tail -n 1
        done"
    ;;
mesh) bash "$CODE/tools/chain/mesh.sh" "$BIN" ;;
ui) UI_OUT="$ROOT/ui-results" bash "$CODE/tools/chain/ui.sh" "$BIN" "$ROOT/catalogue-3000/catalogue.sqlite3" ;;
load) bash "$CODE/tools/chain/load.sh" "$BIN" "$ROOT/catalogue-100000/catalogue.sqlite3" ;;
prowlarr) bash "$CODE/tools/chain/prowlarr.sh" "$BIN" "$ROOT/catalogue-3000/catalogue.sqlite3" ;;
linux) bash "$CODE/tools/chain/linux.sh" "$BIN" ;;
*) echo "unknown step: $STEP" >&2; exit 2 ;;
esac
