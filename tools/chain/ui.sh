#!/usr/bin/env bash
# Interface check (stage 4 of the test chain, see tools/chain/README.md).
#
# One veldrad on the chain's private network, with a small catalogue (built
# by fill_catalogue_for_load_check) and its web page on: the same interface
# as the app. Playwright (tools/chain/ui/ui.spec.cjs) signs in, searches,
# opens a listing and switches the interface to English, comparing each step
# with the reference screenshots of tools/chain/ui/baselines/.
#
# Usage: tools/chain/ui.sh <folder with veldrad and veldra-e2e> <catalogue.sqlite3>
# Needs Node.js 20+; Playwright and its Chromium are installed on first use.
# UI_UPDATE=1 remakes the reference screenshots. Results (screenshots of a
# failure): $UI_OUT, default /tmp/veldra-chain-ui.
BIN="${1:?folder with the veldrad and veldra-e2e binaries}"
DB="${2:?catalogue file built by fill_catalogue_for_load_check}"
# shellcheck source=tools/chain/lib.sh
. "$(dirname "$0")/lib.sh"
UI_DIR="$CHAIN_DIR/ui"
export UI_OUT="${UI_OUT:-/tmp/veldra-chain-ui}"

# Playwright first: no node is started if it cannot run.
(cd "$UI_DIR" && npm install --no-audit --no-fund --silent && npx playwright install chromium >/dev/null)

lab_up
for f in "$DB" "$DB-wal" "$DB-shm"; do
    [ -e "$f" ] && cp "$f" "$(node_data 1)/catalogue.sqlite3${f#"$DB"}"
done
start_node 1 -e VELDRA_PAGE_WEB=47821
e2e 1 wait-ready 180
export UI_PASSWORD="ui-$RANDOM-$RANDOM"
# The account the app would send to its server.
e2e 1 web-account testeur "$UI_PASSWORD"
export UI_URL="http://$(node_ip 1):47821"
log "Web page: $UI_URL"

rm -rf "$UI_OUT"
if (cd "$UI_DIR" && npx playwright test); then
    ok "interface: sign in, search, listing, language"
else
    fail "interface (screenshots in $UI_OUT)"
fi
finish "Interface"
